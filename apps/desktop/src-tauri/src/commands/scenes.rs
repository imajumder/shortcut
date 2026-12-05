use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::database::scenes::SceneRecord;
use crate::error::AppResult;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneItem {
    pub id: String,
    pub media_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub thumbnail_path: Option<String>,
}

/// Load detected scenes for a media file. Thumbnail paths are resolved from the
/// project directory and allow-listed for the asset protocol only when the file
/// exists.
#[tauri::command]
pub fn list_scenes(
    app: AppHandle,
    state: State<'_, AppState>,
    media_id: String,
) -> AppResult<Vec<SceneItem>> {
    let media = state
        .db
        .with_connection(|connection| crate::database::media::require(connection, &media_id))?;
    let project_directory = state.db.with_connection(|connection| {
        crate::database::projects::directory(connection, &media.project_id)
    })?;
    let project_directory = PathBuf::from(project_directory);

    let records: Vec<SceneRecord> = state.db.with_connection(|connection| {
        crate::database::scenes::list_by_media(connection, &media_id)
    })?;

    let scope = app.asset_protocol_scope();
    let items: Vec<SceneItem> = records
        .into_iter()
        .map(|record| {
            let thumbnail = record
                .thumbnail_path
                .map(|relative| project_directory.join(relative))
                .filter(|path| path.is_file())
                .map(|path| {
                    let display = path.to_string_lossy().into_owned();
                    if let Err(error) = scope.allow_file(&path) {
                        log::warn!("Could not authorise scene thumbnail {display}: {error}");
                    }
                    display
                });

            SceneItem {
                id: record.id,
                media_id: record.media_id,
                start_ms: record.start_ms,
                end_ms: record.end_ms,
                thumbnail_path: thumbnail,
            }
        })
        .collect();

    Ok(items)
}
