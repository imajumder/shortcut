use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::database::jobs::{
    self as job_store, JobRecord, STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_QUEUED,
    STATUS_RUNNING,
};
use crate::database::{transcripts, Database};
use crate::error::{AppError, AppResult};
use crate::media::audio;
use crate::media::ToolPaths;
use crate::paths::AppPaths;
use crate::process::BackendManager;
use crate::time::now_rfc3339;

/// Job types the engine can actually run today. New analysis stages must be
/// registered here and implemented in Python before the UI may offer them.
pub const MEDIA_FINGERPRINT: &str = "media_fingerprint";
pub const TRANSCRIBE: &str = "transcribe";
pub const DETECT_SCENES: &str = "detect_scenes";

const SUPPORTED_TYPES: &[&str] = &[MEDIA_FINGERPRINT, TRANSCRIBE, DETECT_SCENES];
/// Defensive bounds for engine-provided scene data.
const MAX_SCENES: usize = 10_000;
const START_TIMEOUT: Duration = Duration::from_secs(30);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(20);
const UPDATED_EVENT: &str = "job://updated";
/// The only Whisper model size wired for Milestone 4. The model manager (M9)
/// will make this a user choice with verified downloads.
const WHISPER_MODEL: &str = "tiny";

fn is_terminal(status: &str) -> bool {
    matches!(status, STATUS_COMPLETED | STATUS_FAILED | STATUS_CANCELLED)
}

/// What the worker must do before the engine can start the job.
enum JobPlan {
    Direct {
        params: Value,
    },
    Transcribe {
        source: PathBuf,
        audio: PathBuf,
        model: PathBuf,
        duration_ms: Option<i64>,
    },
    DetectScenes {
        source: PathBuf,
        thumbnail_dir: PathBuf,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionStatus {
    pub available: bool,
    pub model_name: String,
    pub model_path: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptionResult {
    language: Option<String>,
    model_name: String,
    text: String,
    segments: Vec<TranscriptionSegment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptionSegment {
    start_ms: i64,
    end_ms: i64,
    text: String,
    confidence: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SceneResult {
    scenes: Vec<SceneItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SceneItem {
    start_ms: i64,
    end_ms: i64,
    thumbnail: Option<String>,
}

/// Fixed `scene-NNNN.jpg` names only; the engine cannot choose arbitrary paths.
fn valid_scene_thumbnail(name: &str) -> bool {
    let Some(digits) = name
        .strip_prefix("scene-")
        .and_then(|rest| rest.strip_suffix(".jpg"))
    else {
        return false;
    };
    digits.len() == 4 && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Bridges the Python job runner to SQLite and the UI. Every state change is
/// persisted first, then emitted, so the renderer can never show progress that
/// was not actually recorded.
pub struct JobManager {
    app: AppHandle,
    db: Database,
    backend: Arc<BackendManager>,
    paths: AppPaths,
    /// Jobs the user cancelled while their start request was still in flight.
    pending_cancel: Mutex<HashSet<String>>,
}

impl JobManager {
    pub fn new(
        app: AppHandle,
        db: Database,
        backend: Arc<BackendManager>,
        paths: AppPaths,
    ) -> Arc<Self> {
        Arc::new(Self {
            app,
            db,
            backend,
            paths,
            pending_cancel: Mutex::new(HashSet::new()),
        })
    }

    /// Install the engine event listener without creating an Arc cycle.
    pub fn install_hook(self: &Arc<Self>) {
        let weak: Weak<JobManager> = Arc::downgrade(self);
        self.backend
            .set_event_hook(Arc::new(move |event, job_id, data| {
                if let Some(manager) = weak.upgrade() {
                    manager.handle_engine_event(event, job_id, data);
                }
            }));
    }

    /// Mark jobs interrupted by the previous session as failed.
    pub fn recover_interrupted(&self) -> AppResult<usize> {
        let now = now_rfc3339();
        self.db
            .with_connection(|connection| job_store::recover_interrupted(connection, &now))
    }

    pub fn list_jobs(&self, project_id: &str) -> AppResult<Vec<JobRecord>> {
        self.db
            .with_connection(|connection| job_store::list_by_project(connection, project_id))
    }

    pub fn transcription_status(&self) -> TranscriptionStatus {
        let directory = self.whisper_model_dir();
        if directory.join("model.bin").is_file() {
            TranscriptionStatus {
                available: true,
                model_name: WHISPER_MODEL.to_string(),
                model_path: Some(directory.to_string_lossy().into_owned()),
                reason: None,
            }
        } else {
            TranscriptionStatus {
                available: false,
                model_name: WHISPER_MODEL.to_string(),
                model_path: None,
                reason: Some(
                    "No speech model is installed. Model downloads arrive with the model manager in a later update."
                        .to_string(),
                ),
            }
        }
    }

    fn whisper_model_dir(&self) -> PathBuf {
        self.paths.models_dir.join("whisper").join(WHISPER_MODEL)
    }

    pub fn start_job(
        self: &Arc<Self>,
        project_id: &str,
        media_id: &str,
        job_type: &str,
    ) -> AppResult<JobRecord> {
        if !SUPPORTED_TYPES.contains(&job_type) {
            return Err(AppError::validation(format!(
                "Unsupported job type: {job_type}"
            )));
        }

        let media = self
            .db
            .with_connection(|connection| crate::database::media::require(connection, media_id))?;
        if media.project_id != project_id {
            return Err(AppError::validation(
                "The media file does not belong to this project.",
            ));
        }

        let job_id = Uuid::new_v4().to_string();
        let plan = match job_type {
            MEDIA_FINGERPRINT => JobPlan::Direct {
                params: json!({ "path": media.path }),
            },
            TRANSCRIBE => {
                let model = self.whisper_model_dir();
                if !model.join("model.bin").is_file() {
                    return Err(AppError::not_found(
                        self.transcription_status()
                            .reason
                            .unwrap_or_else(|| "No speech model is installed.".to_string()),
                    ));
                }
                let project_directory = self.db.with_connection(|connection| {
                    crate::database::projects::directory(connection, project_id)
                })?;
                let audio = PathBuf::from(project_directory)
                    .join("analysis")
                    .join("audio")
                    .join(format!("{}.wav", media.id));
                JobPlan::Transcribe {
                    source: PathBuf::from(&media.path),
                    audio,
                    model,
                    duration_ms: media.duration_ms,
                }
            }
            DETECT_SCENES => {
                let project_directory = self.db.with_connection(|connection| {
                    crate::database::projects::directory(connection, project_id)
                })?;
                // Each run writes into its own folder so a cancelled or failed
                // run can never corrupt the thumbnails of the last good one.
                let thumbnail_dir = PathBuf::from(project_directory)
                    .join("analysis")
                    .join("scenes")
                    .join(&media.id)
                    .join(&job_id);
                JobPlan::DetectScenes {
                    source: PathBuf::from(&media.path),
                    thumbnail_dir,
                }
            }
            _ => unreachable!("supported job types are matched above"),
        };

        let now = now_rfc3339();
        let record = JobRecord {
            id: job_id,
            project_id: project_id.to_string(),
            media_id: Some(media.id.clone()),
            job_type: job_type.to_string(),
            status: STATUS_QUEUED.to_string(),
            progress: 0.0,
            current_stage: None,
            error_message: None,
            result_json: None,
            created_at: now.clone(),
            updated_at: now,
            started_at: None,
            finished_at: None,
        };

        self.db
            .with_connection(|connection| job_store::insert(connection, &record))?;
        self.emit_updated(&record);

        let manager = Arc::clone(self);
        let job_id = record.id.clone();
        let job_type = job_type.to_string();
        let spawn = std::thread::Builder::new()
            .name(format!(
                "clipforge-job-{}",
                &record.id[..8.min(record.id.len())]
            ))
            .spawn(move || manager.run_job(job_id, job_type, plan));

        if let Err(error) = spawn {
            let message = format!("Could not start the job worker: {error}");
            self.fail_job(&record.id, &message);
            return Err(AppError::internal(message));
        }

        Ok(record)
    }

    pub fn cancel_job(&self, job_id: &str) -> AppResult<JobRecord> {
        let record = self
            .db
            .with_connection(|connection| job_store::require(connection, job_id))?;
        if is_terminal(&record.status) {
            return Ok(record);
        }

        self.pending_cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(job_id.to_string());

        match record.status.as_str() {
            STATUS_QUEUED => {
                // The worker has not started it yet; the terminal row stops it
                // from being dispatched. A pending cancel is left for the
                // worker to consume if the start request is already in flight.
                let now = now_rfc3339();
                self.db.with_connection(|connection| {
                    job_store::finish(connection, job_id, STATUS_CANCELLED, None, None, &now)
                })?;
                self.emit_by_id(job_id);
            }
            STATUS_RUNNING => {
                match self
                    .backend
                    .request("job.cancel", json!({ "jobId": job_id }), CANCEL_TIMEOUT)
                {
                    Ok(value) if value.get("cancelled").and_then(Value::as_bool) == Some(true) => {
                        // The engine acknowledges by emitting job.cancelled.
                    }
                    Ok(_) => {
                        let now = now_rfc3339();
                        self.db.with_connection(|connection| {
                            job_store::finish(
                                connection,
                                job_id,
                                STATUS_CANCELLED,
                                None,
                                None,
                                &now,
                            )
                        })?;
                        self.clear_pending_cancel(job_id);
                        self.emit_by_id(job_id);
                    }
                    Err(error) => {
                        let now = now_rfc3339();
                        let message = format!(
                            "Cancelled locally because the AI engine was unreachable: {error}"
                        );
                        self.db.with_connection(|connection| {
                            job_store::finish(
                                connection,
                                job_id,
                                STATUS_CANCELLED,
                                None,
                                Some(&message),
                                &now,
                            )
                        })?;
                        self.clear_pending_cancel(job_id);
                        self.emit_by_id(job_id);
                    }
                }
            }
            _ => {}
        }

        self.db
            .with_connection(|connection| job_store::require(connection, job_id))
    }

    fn run_job(self: Arc<Self>, job_id: String, job_type: String, plan: JobPlan) {
        // A queued job may already be cancelled before this worker runs.
        let queued = self
            .db
            .with_connection(|connection| job_store::get(connection, &job_id))
            .ok()
            .flatten()
            .map(|record| record.status == STATUS_QUEUED)
            .unwrap_or(false);
        if !queued {
            self.clear_pending_cancel(&job_id);
            return;
        }

        let params = match plan {
            JobPlan::Direct { params } => params,
            JobPlan::DetectScenes {
                source,
                thumbnail_dir,
            } => json!({
                "path": source,
                "thumbnailDir": thumbnail_dir,
            }),
            JobPlan::Transcribe {
                source,
                audio,
                model,
                duration_ms,
            } => {
                let now = now_rfc3339();
                let staged = self
                    .db
                    .with_connection(|connection| {
                        job_store::set_stage(connection, &job_id, "extracting audio", &now)
                    })
                    .unwrap_or(false);
                if staged {
                    self.emit_by_id(&job_id);
                }

                let extraction = (|| -> AppResult<Value> {
                    let tools = ToolPaths::resolve(&self.app)?;
                    audio::extract_mono_wav(
                        &tools,
                        &source,
                        &audio,
                        audio::extraction_timeout(duration_ms),
                    )?;
                    Ok(json!({
                        "audioPath": audio,
                        "modelPath": model,
                        "language": null,
                    }))
                })();

                match extraction {
                    Ok(params) => params,
                    Err(error) => {
                        self.fail_job(&job_id, &error.to_string());
                        return;
                    }
                }
            }
        };

        let started = self.backend.request(
            "job.start",
            json!({
                "jobId": job_id,
                "jobType": job_type,
                "params": params,
            }),
            START_TIMEOUT,
        );

        if let Err(error) = started {
            self.fail_job(&job_id, &error.to_string());
            self.clear_pending_cancel(&job_id);
            return;
        }

        // The engine accepted the job. If a cancel arrived while the request
        // was in flight, do not leave it running. Note that `job.started` may
        // already have marked the row running, so a failed mark is not proof
        // the job is inactive.
        let now = now_rfc3339();
        let status = self
            .db
            .with_connection(|connection| job_store::get(connection, &job_id))
            .ok()
            .flatten()
            .map(|record| record.status);

        match status.as_deref() {
            Some(STATUS_QUEUED) => {
                let _ = self.db.with_connection(|connection| {
                    job_store::mark_running(connection, &job_id, &now)
                });
            }
            Some(STATUS_RUNNING) => {}
            _ => {
                let _ =
                    self.backend
                        .request("job.cancel", json!({ "jobId": job_id }), CANCEL_TIMEOUT);
                self.clear_pending_cancel(&job_id);
                return;
            }
        }
        self.emit_by_id(&job_id);

        if self.take_pending_cancel(&job_id) {
            let _ = self
                .backend
                .request("job.cancel", json!({ "jobId": job_id }), CANCEL_TIMEOUT);
        }
    }

    fn fail_job(&self, job_id: &str, message: &str) {
        let now = now_rfc3339();
        let _ = self.db.with_connection(|connection| {
            job_store::finish(connection, job_id, STATUS_FAILED, None, Some(message), &now)
        });
        self.emit_by_id(job_id);
    }

    fn handle_engine_event(&self, event: &str, job_id: Option<&str>, data: &Value) {
        let Some(job_id) = job_id else {
            return;
        };
        let now = now_rfc3339();

        if event == "job.completed" {
            self.handle_completed(job_id, data, &now);
        } else {
            let updated = self.db.with_connection(|connection| -> AppResult<()> {
                match event {
                    "job.started" => {
                        job_store::mark_running(connection, job_id, &now)?;
                    }
                    "job.progress" => {
                        let progress = data.get("progress").and_then(Value::as_f64).unwrap_or(0.0);
                        let stage = data.get("stage").and_then(Value::as_str);
                        job_store::update_progress(connection, job_id, progress, stage, &now)?;
                    }
                    "job.failed" => {
                        let message = data
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("The job failed.");
                        job_store::finish(
                            connection,
                            job_id,
                            STATUS_FAILED,
                            None,
                            Some(message),
                            &now,
                        )?;
                    }
                    "job.cancelled" => {
                        job_store::finish(connection, job_id, STATUS_CANCELLED, None, None, &now)?;
                    }
                    _ => {}
                }
                Ok(())
            });

            if let Err(error) = updated {
                log::warn!("Could not persist engine event {event} for job {job_id}: {error}");
            }
        }

        if is_terminal_event(event) {
            self.clear_pending_cancel(job_id);
            if matches!(event, "job.failed" | "job.cancelled") {
                if let Ok(Some(job)) = self
                    .db
                    .with_connection(|connection| job_store::get(connection, job_id))
                {
                    if job.job_type == DETECT_SCENES {
                        if let Some(media_id) = job.media_id.as_deref() {
                            self.remove_scene_run(&job.project_id, media_id, job_id);
                        }
                    }
                }
            }
        }
        self.emit_by_id(job_id);
    }

    /// Persist structured results (transcripts, scenes) before marking the job
    /// done. If saving fails the job is reported failed instead of completed.
    fn handle_completed(&self, job_id: &str, data: &Value, now: &str) {
        let result_json = data.get("result").map(Value::to_string);

        let job = match self
            .db
            .with_connection(|connection| job_store::require(connection, job_id))
        {
            Ok(job) => job,
            Err(error) => {
                log::warn!("Could not read completed job {job_id}: {error}");
                return;
            }
        };

        let outcome = self.db.with_connection(|connection| -> AppResult<()> {
            if job.job_type == TRANSCRIBE {
                let media_id = job.media_id.as_deref().ok_or_else(|| {
                    AppError::internal("The transcription job has no media file.")
                })?;
                let result = data.get("result").ok_or_else(|| {
                    AppError::internal("The engine returned no transcription result.")
                })?;
                let parsed: TranscriptionResult =
                    serde_json::from_value(result.clone()).map_err(|error| {
                        AppError::validation(format!(
                            "The engine returned an invalid transcript: {error}"
                        ))
                    })?;

                let segments = parsed
                    .segments
                    .iter()
                    .map(|segment| {
                        if segment.start_ms < 0 || segment.end_ms < segment.start_ms {
                            return Err(AppError::validation(
                                "The engine returned an invalid transcript segment.",
                            ));
                        }
                        let confidence = segment
                            .confidence
                            .filter(|value| (0.0..=1.0).contains(value));
                        Ok((
                            segment.start_ms,
                            segment.end_ms,
                            segment.text.clone(),
                            confidence,
                        ))
                    })
                    .collect::<AppResult<Vec<_>>>()?;

                let transcript_id = Uuid::new_v4().to_string();
                transcripts::replace_for_media(
                    connection,
                    &transcripts::NewTranscript {
                        id: &transcript_id,
                        project_id: &job.project_id,
                        media_id,
                        language: parsed.language.as_deref(),
                        model_name: &parsed.model_name,
                        text: &parsed.text,
                        segments: &segments,
                        now,
                    },
                )?;
            }

            if job.job_type == DETECT_SCENES {
                let media_id = job.media_id.as_deref().ok_or_else(|| {
                    AppError::internal("The scene-detection job has no media file.")
                })?;
                let result = data
                    .get("result")
                    .ok_or_else(|| AppError::internal("The engine returned no scene result."))?;
                let parsed: SceneResult =
                    serde_json::from_value(result.clone()).map_err(|error| {
                        AppError::validation(format!(
                            "The engine returned invalid scene data: {error}"
                        ))
                    })?;
                if parsed.scenes.len() > MAX_SCENES {
                    return Err(AppError::validation(
                        "The engine returned more scenes than ClipForge can store.",
                    ));
                }

                let project_directory =
                    crate::database::projects::directory(connection, &job.project_id)
                        .map(std::path::PathBuf::from)?;
                let run_directory = project_directory
                    .join("analysis")
                    .join("scenes")
                    .join(media_id)
                    .join(job_id);

                let mut validated = Vec::with_capacity(parsed.scenes.len());
                for scene in &parsed.scenes {
                    if scene.start_ms < 0 || scene.end_ms <= scene.start_ms {
                        return Err(AppError::validation(
                            "The engine returned an invalid scene range.",
                        ));
                    }
                    let thumbnail = match &scene.thumbnail {
                        Some(name) => {
                            if !valid_scene_thumbnail(name) {
                                return Err(AppError::validation(
                                    "The engine returned an invalid scene thumbnail name.",
                                ));
                            }
                            let file = run_directory.join(name);
                            if !file.is_file() {
                                return Err(AppError::validation(format!(
                                    "The scene thumbnail {name} is missing."
                                )));
                            }
                            Some(format!("analysis/scenes/{media_id}/{job_id}/{name}"))
                        }
                        None => None,
                    };
                    validated.push((scene.start_ms, scene.end_ms, thumbnail));
                }

                crate::database::scenes::replace_for_media(connection, media_id, &validated, now)?;
            }

            job_store::finish(
                connection,
                job_id,
                STATUS_COMPLETED,
                result_json.as_deref(),
                None,
                now,
            )?;
            Ok(())
        });

        match outcome {
            Ok(()) => {
                if job.job_type == DETECT_SCENES {
                    if let Some(media_id) = job.media_id.as_deref() {
                        self.prune_scene_runs(&job.project_id, media_id, job_id);
                    }
                }
            }
            Err(error) => {
                let message =
                    format!("The job finished but its result could not be saved: {error}");
                let _ = self.db.with_connection(|connection| {
                    job_store::finish(connection, job_id, STATUS_FAILED, None, Some(&message), now)
                });
                if job.job_type == DETECT_SCENES {
                    if let Some(media_id) = job.media_id.as_deref() {
                        self.remove_scene_run(&job.project_id, media_id, job_id);
                    }
                }
            }
        }
    }

    fn scene_run_base(&self, project_id: &str, media_id: &str) -> Option<std::path::PathBuf> {
        let directory = self
            .db
            .with_connection(|connection| {
                crate::database::projects::directory(connection, project_id)
            })
            .ok()?;
        Some(
            std::path::PathBuf::from(directory)
                .join("analysis")
                .join("scenes")
                .join(media_id),
        )
    }

    /// Delete every scene run folder except `keep_job` (the run just stored).
    fn prune_scene_runs(&self, project_id: &str, media_id: &str, keep_job: &str) {
        let Some(base) = self.scene_run_base(project_id, media_id) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&base) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || path.file_name().and_then(|name| name.to_str()) == Some(keep_job) {
                continue;
            }
            if !crate::filesystem::is_path_within(&base, &path) {
                log::warn!(
                    "Refusing to remove a scene folder outside the project: {}",
                    path.display()
                );
                continue;
            }
            if let Err(error) = std::fs::remove_dir_all(&path) {
                log::warn!(
                    "Could not remove the old scene folder {}: {error}",
                    path.display()
                );
            }
        }
    }

    /// Delete one run folder's partial thumbnails after a failure or cancel.
    /// Scenes stored by an earlier successful run keep their own folder.
    fn remove_scene_run(&self, project_id: &str, media_id: &str, job_id: &str) {
        let Some(base) = self.scene_run_base(project_id, media_id) else {
            return;
        };
        let path = base.join(job_id);
        if !path.is_dir() || !crate::filesystem::is_path_within(&base, &path) {
            return;
        }
        if let Err(error) = std::fs::remove_dir_all(&path) {
            log::warn!(
                "Could not remove the partial scene folder {}: {error}",
                path.display()
            );
        }
    }

    fn emit_by_id(&self, job_id: &str) {
        match self
            .db
            .with_connection(|connection| job_store::get(connection, job_id))
        {
            Ok(Some(record)) => self.emit_updated(&record),
            Ok(None) => log::warn!("Job {job_id} disappeared before it could be emitted."),
            Err(error) => log::warn!("Could not read job {job_id} for the UI: {error}"),
        }
    }

    fn emit_updated(&self, record: &JobRecord) {
        if let Err(error) = self.app.emit(UPDATED_EVENT, record) {
            log::warn!("Could not emit job update: {error}");
        }
    }

    fn take_pending_cancel(&self, job_id: &str) -> bool {
        self.pending_cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(job_id)
    }

    fn clear_pending_cancel(&self, job_id: &str) {
        self.pending_cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(job_id);
    }
}

fn is_terminal_event(event: &str) -> bool {
    matches!(event, "job.completed" | "job.failed" | "job.cancelled")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::jobs::STATUS_RUNNING;

    #[test]
    fn only_real_terminal_states_are_terminal() {
        assert!(is_terminal(STATUS_COMPLETED));
        assert!(is_terminal(STATUS_FAILED));
        assert!(is_terminal(STATUS_CANCELLED));
        assert!(!is_terminal(STATUS_RUNNING));
        assert!(!is_terminal(STATUS_QUEUED));
    }

    #[test]
    fn every_supported_type_is_exposed() {
        assert_eq!(
            SUPPORTED_TYPES,
            &[MEDIA_FINGERPRINT, TRANSCRIBE, DETECT_SCENES]
        );
    }

    #[test]
    fn accepts_only_fixed_scene_thumbnail_names() {
        assert!(valid_scene_thumbnail("scene-0000.jpg"));
        assert!(valid_scene_thumbnail("scene-0199.jpg"));
        assert!(!valid_scene_thumbnail("scene-1.jpg"));
        assert!(!valid_scene_thumbnail("scene-00001.jpg"));
        assert!(!valid_scene_thumbnail("scene-0000.png"));
        assert!(!valid_scene_thumbnail("../scene-0000.jpg"));
        assert!(!valid_scene_thumbnail(r"..\scene-0000.jpg"));
        assert!(!valid_scene_thumbnail("thumb.jpg"));
        assert!(!valid_scene_thumbnail("scene-abcd.jpg"));
    }
}
