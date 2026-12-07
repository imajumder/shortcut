use serde::Serialize;
use tauri::{Manager, State};

use crate::automation_center::{
    self, AutomationCenterSettings, WatchedFileRecord, YouTubeCredentials,
};
use crate::error::AppResult;
use crate::state::AppState;
use crate::time::now_rfc3339;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YouTubeStatus {
    pub configured: bool,
    /// The client id is not a secret and is shown back so the form is not empty.
    pub client_id: String,
    pub has_secret: bool,
    pub has_refresh_token: bool,
}

fn youtube_status(credentials: &YouTubeCredentials) -> YouTubeStatus {
    YouTubeStatus {
        configured: credentials.is_complete(),
        client_id: credentials.client_id.clone(),
        has_secret: !credentials.client_secret.trim().is_empty(),
        has_refresh_token: !credentials.refresh_token.trim().is_empty(),
    }
}

#[tauri::command]
pub fn get_automation_center_settings(
    state: State<'_, AppState>,
) -> AppResult<AutomationCenterSettings> {
    state.db.with_connection(AutomationCenterSettings::load)
}

#[tauri::command]
pub fn set_automation_center_settings(
    state: State<'_, AppState>,
    input: AutomationCenterSettings,
) -> AppResult<AutomationCenterSettings> {
    let now = now_rfc3339();
    state
        .db
        .with_connection(|connection| input.save(connection, &now))?;
    if let Some(tray) = state.app_handle.try_state::<crate::TrayHandle>() {
        let _ = tray
            .background
            .set_checked(input.background_enabled);
    }
    Ok(input)
}

#[tauri::command]
pub fn list_watched_files(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> AppResult<Vec<WatchedFileRecord>> {
    automation_center::list_watched(&state.db, limit.unwrap_or(30).clamp(1, 200))
}

/// Scan the watch folder right now, regardless of the schedule.
#[tauri::command]
pub fn scan_watch_folder_now(state: State<'_, AppState>) -> AppResult<usize> {
    state.automation.scan_now()
}

#[tauri::command]
pub fn get_youtube_status(state: State<'_, AppState>) -> AppResult<YouTubeStatus> {
    let credentials = state.db.with_connection(YouTubeCredentials::load)?;
    Ok(youtube_status(&credentials))
}

/// Save credentials. Blank fields keep what is already stored, so the user
/// never has to paste a secret again just to change the client id.
#[tauri::command]
pub fn save_youtube_credentials(
    state: State<'_, AppState>,
    client_id: String,
    client_secret: String,
    refresh_token: String,
) -> AppResult<YouTubeStatus> {
    let now = now_rfc3339();
    let saved = state.db.with_connection(|connection| {
        let mut credentials = YouTubeCredentials::load(connection)?;
        if !client_id.trim().is_empty() {
            credentials.client_id = client_id.trim().to_string();
        }
        if !client_secret.trim().is_empty() {
            credentials.client_secret = client_secret.trim().to_string();
        }
        if !refresh_token.trim().is_empty() {
            credentials.refresh_token = refresh_token.trim().to_string();
        }
        credentials.save(connection, &now)?;
        Ok(youtube_status(&credentials))
    })?;
    Ok(saved)
}

#[tauri::command]
pub fn clear_youtube_credentials(state: State<'_, AppState>) -> AppResult<YouTubeStatus> {
    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        YouTubeCredentials::default().save(connection, &now)
    })?;
    Ok(youtube_status(&YouTubeCredentials::default()))
}

/// Check the stored credentials against Google and return the channel name.
#[tauri::command]
pub async fn verify_youtube(state: State<'_, AppState>) -> AppResult<String> {
    let credentials = state.db.with_connection(YouTubeCredentials::load)?;
    tauri::async_runtime::spawn_blocking(move || {
        let token = automation_center::youtube_access_token(&credentials)?;
        automation_center::youtube_channel(&token)
    })
    .await
    .map_err(|error| {
        crate::error::AppError::internal(format!("YouTube check failed: {error}"))
    })?
}
