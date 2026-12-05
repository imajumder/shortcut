use serde::Serialize;
use tauri::State;

use crate::capabilities;
use crate::error::AppResult;
use crate::process::PROTOCOL_VERSION;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub tauri_version: String,
    pub protocol_version: String,
    pub data_dir: String,
    pub projects_root: String,
    pub database_path: String,
    pub logs_dir: String,
    pub os_name: String,
    pub os_version: String,
    pub arch: String,
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppResult<AppInfo> {
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        tauri_version: tauri::VERSION.to_string(),
        protocol_version: PROTOCOL_VERSION.to_string(),
        data_dir: state.paths.as_string(&state.paths.data_dir),
        projects_root: state.paths.as_string(&state.paths.projects_root),
        database_path: state.paths.as_string(&state.paths.database_path),
        logs_dir: state.paths.as_string(&state.paths.logs_dir),
        os_name: capabilities::os_name(),
        os_version: capabilities::os_version(),
        arch: std::env::consts::ARCH.to_string(),
    })
}
