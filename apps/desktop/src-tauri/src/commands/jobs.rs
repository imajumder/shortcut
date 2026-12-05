use std::sync::Arc;

use tauri::State;

use crate::database::jobs::JobRecord;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[tauri::command]
pub fn list_jobs(state: State<'_, AppState>, project_id: String) -> AppResult<Vec<JobRecord>> {
    state.jobs.list_jobs(&project_id)
}

#[tauri::command]
pub fn start_job(
    state: State<'_, AppState>,
    project_id: String,
    media_id: String,
    job_type: String,
) -> AppResult<JobRecord> {
    state.jobs.start_job(&project_id, &media_id, &job_type)
}

/// Cancellation can wait on the engine, so it runs off the UI thread.
#[tauri::command]
pub async fn cancel_job(state: State<'_, AppState>, job_id: String) -> AppResult<JobRecord> {
    let jobs = Arc::clone(&state.jobs);
    tauri::async_runtime::spawn_blocking(move || jobs.cancel_job(&job_id))
        .await
        .map_err(|error| AppError::internal(format!("Cancel task failed: {error}")))?
}
