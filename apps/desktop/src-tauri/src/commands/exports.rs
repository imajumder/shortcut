use std::path::{Path, PathBuf};

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::database::exports::ExportRecord;
use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[tauri::command]
pub fn list_exports(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<Vec<ExportRecord>> {
    state.exports.list(&project_id)
}

#[tauri::command]
pub fn start_export(state: State<'_, AppState>, clip_id: String) -> AppResult<ExportRecord> {
    state.exports.start(&clip_id)
}

#[tauri::command]
pub fn cancel_export(state: State<'_, AppState>, export_id: String) -> AppResult<ExportRecord> {
    state.exports.cancel(&export_id)
}

/// Open the folder containing a finished export.
#[tauri::command]
pub fn reveal_export(
    app: AppHandle,
    state: State<'_, AppState>,
    export_id: String,
) -> AppResult<()> {
    let record = state
        .db
        .with_connection(|connection| crate::database::exports::require(connection, &export_id))?;
    let output = record
        .output_path
        .ok_or_else(|| AppError::not_found("This export has not produced a file yet."))?;
    let output = PathBuf::from(output);
    if !output.is_file() {
        return Err(AppError::not_found(format!(
            "The exported file is missing: {}",
            output.display()
        )));
    }
    let directory = output.parent().unwrap_or(Path::new("."));

    app.opener()
        .open_path(directory.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|error| AppError::internal(format!("Could not open the export folder: {error}")))
}
