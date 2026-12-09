use serde_json::Value;
use std::sync::Arc;
use tauri::State;
use tauri_plugin_opener::OpenerExt;

use crate::capabilities::{self, SystemCapabilities};
use crate::error::{AppError, AppResult};
use crate::process::BackendStatus;
use crate::state::AppState;

/// The project's public repository. Fixed in Rust so the renderer cannot ask
/// the shell to open an arbitrary URL.
pub const PROJECT_REPOSITORY: &str = "https://github.com/imajumder/shortcut";

#[tauri::command]
pub fn open_project_repository(app: tauri::AppHandle) -> AppResult<()> {
    app.opener()
        .open_url(PROJECT_REPOSITORY, None::<&str>)
        .map_err(|error| AppError::internal(format!("Could not open the browser: {error}")))
}

/// Open a release link, but only one under our own repository.
#[tauri::command]
pub fn open_release_url(app: tauri::AppHandle, url: String) -> AppResult<()> {
    const ALLOWED: &str = "https://github.com/imajumder/shortcut";
    if !url.starts_with(ALLOWED) {
        return Err(AppError::validation(
            "Refusing to open a link outside the project repository.",
        ));
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| AppError::internal(format!("Could not open the browser: {error}")))
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub update_available: bool,
    pub url: String,
    pub notes: Option<String>,
}

/// Numeric version parts: "v0.2.10-beta" -> [0, 2, 10].
fn version_parts(value: &str) -> Vec<u64> {
    value
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+'])
        .map_while(|part| part.parse::<u64>().ok())
        .collect()
}

/// Ask GitHub for the latest published release. Only runs when the user asks.
#[tauri::command]
pub async fn check_for_updates() -> AppResult<UpdateInfo> {
    tauri::async_runtime::spawn_blocking(|| -> AppResult<UpdateInfo> {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(20)))
            .build()
            .new_agent();
        let mut response = agent
            .get("https://api.github.com/repos/imajumder/shortcut/releases/latest")
            .header("user-agent", "shortcut-desktop")
            .header("accept", "application/vnd.github+json")
            .call()
            .map_err(|error| {
                AppError::internal(format!("Could not reach GitHub: {error}"))
            })?;
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|error| AppError::internal(format!("Could not read the answer: {error}")))?;
        let value: serde_json::Value = serde_json::from_str(&text)?;

        let current = env!("CARGO_PKG_VERSION").to_string();
        let latest = value
            .get("tag_name")
            .and_then(|tag| tag.as_str())
            .unwrap_or("")
            .trim_start_matches(['v', 'V'])
            .to_string();
        let url = value
            .get("html_url")
            .and_then(|url| url.as_str())
            .unwrap_or("https://github.com/imajumder/shortcut/releases")
            .to_string();
        let notes = value
            .get("body")
            .and_then(|body| body.as_str())
            .map(|body| body.chars().take(800).collect::<String>());
        let update_available = !latest.is_empty()
            && version_parts(&latest) > version_parts(&current);

        Ok(UpdateInfo {
            current,
            latest,
            update_available,
            url,
            notes,
        })
    })
    .await
    .map_err(|error| AppError::internal(format!("Update check failed: {error}")))?
}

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
