//! Automated processing pipeline.
//!
//! One run chains the real analysis stages (transcribe → scenes → highlights →
//! optional LLM re-rank), creates captioned draft clips and optionally renders
//! them. It is driven by terminal job/export events, never by polling or
//! timers, and every stage transition is persisted before the UI hears of it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::automation::AutomationSettings;
use crate::captions;
use crate::database::clips::{self, ClipFields};
use crate::database::exports::ExportRecord;
use crate::database::jobs::JobRecord;
use crate::database::pipelines::{
    self as store, PipelineRecord, STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED,
    STATUS_RUNNING,
};
use crate::database::{highlights, subtitles, transcripts, Database};
use crate::error::{AppError, AppResult};
use crate::jobs::JobManager;
use crate::render::ExportManager;
use crate::time::now_rfc3339;

pub const UPDATED_EVENT: &str = "pipeline://updated";
const WAIT_SLICE: Duration = Duration::from_millis(400);
/// How often the watchdog reads the persisted job row (25 × 400 ms = 10 s).
const WATCHDOG_TICKS: u32 = 25;
/// A stage whose persisted progress does not change for this long is treated
/// as hung. Ranking runs a small CPU model that reports progress per token, so
/// a quarter of a hour of silence means a dead process, not a slow one.
const RANKING_IDLE_LIMIT: Duration = Duration::from_secs(15 * 60);
/// Longer analysis (transcription, scene detection) is legitimately slow on
/// long media, so it only trips after an hour without any progress.
const ANALYSIS_IDLE_LIMIT: Duration = Duration::from_secs(60 * 60);

fn idle_limit_for(job_type: &str) -> Duration {
    if job_type == crate::jobs::RANK_HIGHLIGHTS {
        RANKING_IDLE_LIMIT
    } else {
        ANALYSIS_IDLE_LIMIT
    }
}

enum PipelineEvent {
    Job(JobRecord),
    Export(ExportRecord),
}

enum StageError {
    Cancelled,
    Failed(String),
}

/// Owns running pipelines and routes job/export completions to them.
pub struct PipelineManager {
    app: AppHandle,
    db: Database,
    jobs: Arc<JobManager>,
    exports: Arc<ExportManager>,
    listeners: Mutex<Vec<Sender<PipelineEvent>>>,
    cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl PipelineManager {
    pub fn new(
        app: AppHandle,
        db: Database,
        jobs: Arc<JobManager>,
        exports: Arc<ExportManager>,
    ) -> Arc<Self> {
        Arc::new(Self {
            app,
            db,
            jobs,
            exports,
            listeners: Mutex::new(Vec::new()),
            cancels: Mutex::new(HashMap::new()),
        })
    }

    /// Route terminal job/export records to running pipelines. Weak references
    /// keep the managers from owning each other.
    pub fn install_hooks(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.jobs.set_terminal_hook(Arc::new(move |job| {
            if let Some(manager) = weak.upgrade() {
                manager.publish(PipelineEvent::Job(job.clone()));
            }
        }));

        let weak = Arc::downgrade(self);
        self.exports.set_terminal_hook(Arc::new(move |export| {
            if let Some(manager) = weak.upgrade() {
                manager.publish(PipelineEvent::Export(export.clone()));
            }
        }));
    }

    pub fn recover_interrupted(&self) -> AppResult<usize> {
        let now = now_rfc3339();
        self.db
            .with_connection(|connection| store::recover_interrupted(connection, &now))
    }

    pub fn list(&self, project_id: &str) -> AppResult<Vec<PipelineRecord>> {
        self.db
            .with_connection(|connection| store::list_by_project(connection, project_id))
    }

    fn publish(&self, event: PipelineEvent) {
        let mut listeners = self
            .listeners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        listeners.retain(|sender| match &event {
            PipelineEvent::Job(record) => sender.send(PipelineEvent::Job(record.clone())).is_ok(),
            PipelineEvent::Export(record) => {
                sender.send(PipelineEvent::Export(record.clone())).is_ok()
            }
        });
    }

    fn subscribe(&self) -> Receiver<PipelineEvent> {
        let (sender, receiver) = mpsc::channel();
        self.listeners
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(sender);
        receiver
    }

    fn settings(&self) -> AutomationSettings {
        self.db
            .with_connection(AutomationSettings::load)
            .unwrap_or_default()
    }

    /// Whether a fresh import should start a run automatically.
    pub fn should_auto_run(&self) -> bool {
        self.settings().auto_run_on_import
    }

    /// Start a run. Settings are read now and recorded on the run, so changing
    /// them later does not alter an in-flight run.
    pub fn start(self: &Arc<Self>, project_id: &str, media_id: &str) -> AppResult<PipelineRecord> {
        let media = self
            .db
            .with_connection(|connection| crate::database::media::require(connection, media_id))?;
        if media.project_id != project_id {
            return Err(AppError::validation(
                "The media file does not belong to this project.",
            ));
        }
        let active = self
            .db
            .with_connection(|connection| store::has_active_for_media(connection, media_id))?;
        if active {
            return Err(AppError::conflict(
                "An automatic run is already processing this file.",
            ));
        }

        let settings = self.settings();
        settings.validate()?;
        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let record = PipelineRecord {
            id: id.clone(),
            project_id: project_id.to_string(),
            media_id: media_id.to_string(),
            status: STATUS_RUNNING.to_string(),
            stage: "preparing".to_string(),
            auto_export: settings.auto_export,
            draft_clips: settings.draft_clips,
            aspect_ratio: settings.aspect_ratio.clone(),
            crop_mode: settings.crop_mode.clone(),
            error_message: None,
            created_at: now.clone(),
            updated_at: now,
            finished_at: None,
            stages: vec!["preparing".to_string()],
        };

        self.db
            .with_connection(|connection| store::insert(connection, &record))?;
        self.cancels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id.clone(), Arc::new(AtomicBool::new(false)));
        self.emit(&record);

        let manager = Arc::clone(self);
        let run = record.clone();
        std::thread::Builder::new()
            .name(format!("clipforge-pipeline-{}", &id[..8]))
            .spawn(move || manager.drive(run, settings))
            .map_err(|error| {
                self.fail_immediately(&record, &format!("Could not start the pipeline: {error}"))
            })?;

        Ok(record)
    }

    /// Cancel a run. The current job or export is stopped by the worker; the
    /// row is closed immediately so the UI never waits on a stuck process.
    pub fn cancel(&self, pipeline_id: &str) -> AppResult<PipelineRecord> {
        let record = self
            .db
            .with_connection(|connection| store::require(connection, pipeline_id))?;
        if record.status != STATUS_RUNNING {
            return Ok(record);
        }

        if let Some(flag) = self
            .cancels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(pipeline_id)
        {
            flag.store(true, Ordering::SeqCst);
        }

        let now = now_rfc3339();
        self.db.with_connection(|connection| {
            store::finish(connection, pipeline_id, STATUS_CANCELLED, None, &now)
        })?;
        self.emit_by_id(pipeline_id);

        self.db
            .with_connection(|connection| store::require(connection, pipeline_id))
    }

    fn drive(self: Arc<Self>, run: PipelineRecord, settings: AutomationSettings) {
        let receiver = self.subscribe();
        let cancel = self
            .cancels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&run.id)
            .cloned()
            .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));

        let outcome = self.run_stages(&run, &settings, &receiver, &cancel);

        let now = now_rfc3339();
        match outcome {
            Ok(()) => {
                let _ = self.db.with_connection(|connection| {
                    store::finish(connection, &run.id, STATUS_COMPLETED, None, &now)
                });
            }
            Err(StageError::Cancelled) => {
                let _ = self.db.with_connection(|connection| {
                    store::finish(connection, &run.id, STATUS_CANCELLED, None, &now)
                });
            }
            Err(StageError::Failed(message)) => {
                let _ = self.db.with_connection(|connection| {
                    store::finish(connection, &run.id, STATUS_FAILED, Some(&message), &now)
                });
            }
        }

        self.cancels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&run.id);
        self.emit_by_id(&run.id);
    }

    fn run_stages(
        &self,
        run: &PipelineRecord,
        settings: &AutomationSettings,
        receiver: &Receiver<PipelineEvent>,
        cancel: &AtomicBool,
    ) -> Result<(), StageError> {
        self.stage(run, "transcribe")?;
        self.run_job(run, receiver, cancel, "transcribe")?;

        self.stage(run, "scenes")?;
        self.run_job(run, receiver, cancel, "detect_scenes")?;

        self.stage(run, "highlights")?;
        self.run_job(run, receiver, cancel, "detect_highlights")?;

        // Ranking needs text to reason about: a no-speech file (music, SFX)
        // has an empty transcript, so the stage is skipped instead of wasting
        // minutes on empty candidates.
        let has_speech = self
            .db
            .with_connection(|connection| {
                Ok::<bool, AppError>(
                    transcripts::get_by_media(connection, &run.media_id)?
                        .map(|transcript| !transcript.segments.is_empty())
                        .unwrap_or(false),
                )
            })
            .unwrap_or(false);
        // LLM ranking is best effort: a failure keeps the heuristic ranking.
        let llm = self.jobs.llm_status();
        if has_speech && llm.available && llm.ranking_enabled {
            self.stage(run, "ranking")?;
            if let Err(error) = self.run_job(run, receiver, cancel, "rank_highlights") {
                match error {
                    StageError::Cancelled => return Err(StageError::Cancelled),
                    StageError::Failed(message) => {
                        log::warn!("LLM ranking failed; keeping heuristic results: {message}");
                    }
                }
            }
        }

        self.stage(run, "creating clips")?;
        let clip_ids = self.create_clips(run, settings, cancel)?;

        if settings.auto_export && !clip_ids.is_empty() {
            self.stage(run, "exporting")?;
            for clip_id in clip_ids {
                if cancel.load(Ordering::SeqCst) {
                    return Err(StageError::Cancelled);
                }
                self.run_export(receiver, cancel, &clip_id)?;
            }
        }

        self.stage(run, "done")?;
        Ok(())
    }

    fn stage(&self, run: &PipelineRecord, stage: &str) -> Result<(), StageError> {
        let now = now_rfc3339();
        self.db
            .with_connection(|connection| store::set_stage(connection, &run.id, stage, &now))
            .map_err(|error| StageError::Failed(error.to_string()))?;
        self.emit_by_id(&run.id);
        Ok(())
    }

    fn run_job(
        &self,
        run: &PipelineRecord,
        receiver: &Receiver<PipelineEvent>,
        cancel: &AtomicBool,
        job_type: &str,
    ) -> Result<(), StageError> {
        if cancel.load(Ordering::SeqCst) {
            return Err(StageError::Cancelled);
        }

        let job = self
            .jobs
            .start_job(&run.project_id, &run.media_id, job_type)
            .map_err(|error| StageError::Failed(error.to_string()))?;

        // The engine persists progress before it is forwarded, so the job row
        // is a truthful liveness signal even though only terminal events reach
        // this channel.
        let idle_limit = idle_limit_for(job_type);
        let mut last_marker = String::new();
        let mut last_change = Instant::now();
        let mut ticks: u32 = 0;

        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = self.jobs.cancel_job(&job.id);
                return Err(StageError::Cancelled);
            }
            match receiver.recv_timeout(WAIT_SLICE) {
                Ok(PipelineEvent::Job(record)) if record.id == job.id => {
                    match record.status.as_str() {
                        "completed" => return Ok(()),
                        "cancelled" => return Err(StageError::Cancelled),
                        "failed" => {
                            return Err(StageError::Failed(
                                record
                                    .error_message
                                    .unwrap_or_else(|| "The job failed.".to_string()),
                            ))
                        }
                        _ => {}
                    }
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    ticks += 1;
                    if ticks % WATCHDOG_TICKS != 0 {
                        continue;
                    }
                    let marker = self
                        .db
                        .with_connection(|connection| {
                            crate::database::jobs::get(connection, &job.id)
                        })
                        .ok()
                        .flatten()
                        .map(|record| {
                            format!(
                                "{}|{}|{}",
                                record.status, record.progress, record.updated_at
                            )
                        });
                    match marker {
                        Some(marker) if marker != last_marker => {
                            last_marker = marker;
                            last_change = Instant::now();
                        }
                        Some(_) => {
                            if last_change.elapsed() >= idle_limit {
                                let _ = self.jobs.cancel_job(&job.id);
                                return Err(StageError::Failed(format!(
                                    "The {job_type} stage stopped responding (no progress for {} minutes) and was stopped.",
                                    idle_limit.as_secs() / 60
                                )));
                            }
                        }
                        None => {}
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(StageError::Failed(
                        "The pipeline event channel closed.".to_string(),
                    ))
                }
            }
        }
    }

    fn run_export(
        &self,
        receiver: &Receiver<PipelineEvent>,
        cancel: &AtomicBool,
        clip_id: &str,
    ) -> Result<(), StageError> {
        let export = self
            .exports
            .start(clip_id)
            .map_err(|error| StageError::Failed(error.to_string()))?;

        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = self.exports.cancel(&export.id);
                return Err(StageError::Cancelled);
            }
            match receiver.recv_timeout(WAIT_SLICE) {
                Ok(PipelineEvent::Export(record)) if record.id == export.id => {
                    return match record.status.as_str() {
                        "completed" => Ok(()),
                        "cancelled" => Err(StageError::Cancelled),
                        _ => Err(StageError::Failed(
                            record
                                .error_message
                                .unwrap_or_else(|| "The export failed.".to_string()),
                        )),
                    }
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(StageError::Failed(
                        "The pipeline event channel closed.".to_string(),
                    ))
                }
            }
        }
    }

    /// Turn the top N highlights into captioned draft clips.
    fn create_clips(
        &self,
        run: &PipelineRecord,
        settings: &AutomationSettings,
        cancel: &AtomicBool,
    ) -> Result<Vec<String>, StageError> {
        let now = now_rfc3339();
        let limit = settings.draft_clips.max(1) as usize;

        let candidates = self
            .db
            .with_connection(|connection| highlights::list_top(connection, &run.media_id, limit))
            .map_err(|error| StageError::Failed(error.to_string()))?;
        if candidates.is_empty() {
            // No speech and no scored candidate is not a failed run: draft
            // clips from the strongest visual moments instead.
            return self.create_fallback_clips(run, settings, cancel);
        }

        let transcript = self
            .db
            .with_connection(|connection| transcripts::get_by_media(connection, &run.media_id))
            .map_err(|error| StageError::Failed(error.to_string()))?;

        let mut clip_ids = Vec::new();
        for candidate in candidates {
            if cancel.load(Ordering::SeqCst) {
                return Err(StageError::Cancelled);
            }

            let raw_name = candidate
                .refined_title
                .clone()
                .unwrap_or_else(|| candidate.title.clone());
            let name: String = raw_name.chars().take(120).collect();
            let description = candidate
                .refined_summary
                .clone()
                .unwrap_or_else(|| candidate.summary.clone());
            let fields = ClipFields {
                name: &name,
                title: &name,
                description: &description,
                aspect_ratio: &settings.aspect_ratio,
                crop_mode: &settings.crop_mode,
            };

            let clip_id = self
                .db
                .with_connection(|connection| {
                    clips::create(
                        connection,
                        &run.project_id,
                        &run.media_id,
                        &fields,
                        &[(candidate.start_ms, candidate.end_ms)],
                        &now,
                    )
                })
                .map_err(|error| StageError::Failed(error.to_string()))?;

            if let Some(transcript) = &transcript {
                let source = [(candidate.start_ms, candidate.end_ms)];
                let segments: Vec<(i64, i64, String)> = transcript
                    .segments
                    .iter()
                    .map(|segment| (segment.start_ms, segment.end_ms, segment.text.clone()))
                    .collect();
                let cues = captions::cues_for_clip(&source, &segments);
                if !cues.is_empty() {
                    let srt = captions::to_srt(&cues);
                    self.db
                        .with_connection(|connection| {
                            subtitles::replace_for_clip(connection, &clip_id, "srt", &srt, &now)
                        })
                        .map_err(|error| StageError::Failed(error.to_string()))?;
                }
            }

            clip_ids.push(clip_id);
        }

        Ok(clip_ids)
    }

    /// Draft clips when no highlight candidate exists (typically a video with
    /// no speech). Uses the longest detected scenes, or evenly spaced windows
    /// over the duration when a file has no scenes, and respects the configured
    /// clip length limits.
    fn create_fallback_clips(
        &self,
        run: &PipelineRecord,
        settings: &AutomationSettings,
        cancel: &AtomicBool,
    ) -> Result<Vec<String>, StageError> {
        let now = now_rfc3339();
        let media = self
            .db
            .with_connection(|connection| crate::database::media::require(connection, &run.media_id))
            .map_err(|error| StageError::Failed(error.to_string()))?;
        let duration = media.duration_ms.unwrap_or(0);
        let min_ms = settings.min_clip_ms.max(1);
        let max_ms = settings.max_clip_ms.max(min_ms);

        let mut ranges: Vec<(i64, i64)> = self
            .db
            .with_connection(|connection| {
                crate::database::scenes::list_by_media(connection, &run.media_id)
            })
            .map_err(|error| StageError::Failed(error.to_string()))?
            .into_iter()
            .map(|scene| (scene.start_ms, scene.end_ms))
            .collect();

        if ranges.is_empty() && duration > 0 {
            let step = ((min_ms + max_ms) / 2).max(1);
            let mut cursor = 0;
            while cursor < duration {
                ranges.push((cursor, (cursor + step).min(duration)));
                cursor += step;
            }
        }

        // The most substantial moments first, then back into time order.
        ranges.sort_by_key(|(start, end)| std::cmp::Reverse(end - start));
        ranges.truncate(settings.draft_clips.clamp(1, 10) as usize);
        ranges.sort_by_key(|(start, _)| *start);
        if ranges.is_empty() {
            return Err(StageError::Failed(
                "This file has no moments to draft clips from.".to_string(),
            ));
        }

        let clock = |ms: i64| {
            let total = ms.max(0) / 1000;
            format!("{}:{:02}", total / 60, total % 60)
        };
        let mut clip_ids = Vec::new();
        for (index, (start, end)) in ranges.into_iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                return Err(StageError::Cancelled);
            }
            let name = format!("Moment {} · {}", index + 1, clock(start));
            let description = format!(
                "Draft from {} to {} (no speech detected; chosen from scenes and audio).",
                clock(start),
                clock(end)
            );
            let fields = ClipFields {
                name: &name,
                title: &name,
                description: &description,
                aspect_ratio: &settings.aspect_ratio,
                crop_mode: &settings.crop_mode,
            };
            let clip_id = self
                .db
                .with_connection(|connection| {
                    clips::create(
                        connection,
                        &run.project_id,
                        &run.media_id,
                        &fields,
                        &[(start, end)],
                        &now,
                    )
                })
                .map_err(|error| StageError::Failed(error.to_string()))?;
            clip_ids.push(clip_id);
        }

        Ok(clip_ids)
    }

    fn fail_immediately(&self, run: &PipelineRecord, message: &str) -> AppError {
        let now = now_rfc3339();
        let _ = self.db.with_connection(|connection| {
            store::finish(connection, &run.id, STATUS_FAILED, Some(message), &now)
        });
        self.emit_by_id(&run.id);
        AppError::internal(message.to_string())
    }

    fn emit_by_id(&self, pipeline_id: &str) {
        match self
            .db
            .with_connection(|connection| store::get(connection, pipeline_id))
        {
            Ok(Some(record)) => self.emit(&record),
            Ok(None) => {}
            Err(error) => log::warn!("Could not read pipeline {pipeline_id}: {error}"),
        }
    }

    fn emit(&self, record: &PipelineRecord) {
        if let Err(error) = self.app.emit(UPDATED_EVENT, record) {
            log::warn!("Could not emit pipeline update: {error}");
        }
    }
}
