use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::database::jobs::{
    self as job_store, JobRecord, STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_QUEUED,
    STATUS_RUNNING,
};
use crate::database::Database;
use crate::error::{AppError, AppResult};
use crate::process::BackendManager;
use crate::time::now_rfc3339;

/// Job types the engine can actually run today. New analysis stages must be
/// registered here and implemented in Python before the UI may offer them.
pub const MEDIA_FINGERPRINT: &str = "media_fingerprint";

const SUPPORTED_TYPES: &[&str] = &[MEDIA_FINGERPRINT];
const START_TIMEOUT: Duration = Duration::from_secs(30);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(20);
const UPDATED_EVENT: &str = "job://updated";

fn is_terminal(status: &str) -> bool {
    matches!(status, STATUS_COMPLETED | STATUS_FAILED | STATUS_CANCELLED)
}

/// Bridges the Python job runner to SQLite and the UI. Every state change is
/// persisted first, then emitted, so the renderer can never show progress that
/// was not actually recorded.
pub struct JobManager {
    app: AppHandle,
    db: Database,
    backend: Arc<BackendManager>,
    /// Jobs the user cancelled while their start request was still in flight.
    pending_cancel: Mutex<HashSet<String>>,
}

impl JobManager {
    pub fn new(app: AppHandle, db: Database, backend: Arc<BackendManager>) -> Arc<Self> {
        Arc::new(Self {
            app,
            db,
            backend,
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

        let now = now_rfc3339();
        let record = JobRecord {
            id: Uuid::new_v4().to_string(),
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
        let path = media.path;
        let spawn = std::thread::Builder::new()
            .name(format!(
                "clipforge-job-{}",
                &record.id[..8.min(record.id.len())]
            ))
            .spawn(move || manager.run_job(job_id, job_type, path));

        if let Err(error) = spawn {
            let now = now_rfc3339();
            let message = format!("Could not start the job worker: {error}");
            let _ = self.db.with_connection(|connection| {
                job_store::finish(
                    connection,
                    &record.id,
                    STATUS_FAILED,
                    None,
                    Some(&message),
                    &now,
                )
            });
            self.emit_by_id(&record.id);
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

    fn run_job(self: Arc<Self>, job_id: String, job_type: String, path: String) {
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

        let started = self.backend.request(
            "job.start",
            json!({
                "jobId": job_id,
                "jobType": job_type,
                "params": { "path": path },
            }),
            START_TIMEOUT,
        );

        if let Err(error) = started {
            let now = now_rfc3339();
            let message = error.to_string();
            let _ = self.db.with_connection(|connection| {
                job_store::finish(
                    connection,
                    &job_id,
                    STATUS_FAILED,
                    None,
                    Some(&message),
                    &now,
                )
            });
            self.clear_pending_cancel(&job_id);
            self.emit_by_id(&job_id);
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

    fn handle_engine_event(&self, event: &str, job_id: Option<&str>, data: &Value) {
        let Some(job_id) = job_id else {
            return;
        };
        let now = now_rfc3339();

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
                "job.completed" => {
                    let result = data.get("result").map(Value::to_string);
                    job_store::finish(
                        connection,
                        job_id,
                        STATUS_COMPLETED,
                        result.as_deref(),
                        None,
                        &now,
                    )?;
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
        if is_terminal_event(event) {
            self.clear_pending_cancel(job_id);
        }
        self.emit_by_id(job_id);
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
        assert_eq!(SUPPORTED_TYPES, &[MEDIA_FINGERPRINT]);
    }
}
