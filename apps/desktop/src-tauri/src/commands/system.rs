use serde_json::Value;
use std::sync::Arc;
use tauri::State;

use crate::capabilities::{self, SystemCapabilities};
use crate::error::{AppError, AppResult};
use crate::process::BackendStatus;
use crate::state::AppState;

#[tauri::command]
pub fn get_system_capabilities() -> SystemCapabilities {
    capabilities::collect()
}

#[tauri::command]
pub fn get_backend_status(state: State<'_, AppState>) -> BackendStatus {
    state.backend.status()
}

#[tauri::command]
pub async fn ping_backend(state: State<'_, AppState>) -> AppResult<Value> {
    let backend = Arc::clone(&state.backend);
    tauri::async_runtime::spawn_blocking(move || backend.ping())
        .await
        .map_err(|error| AppError::internal(format!("AI engine health check failed: {error}")))?
}
