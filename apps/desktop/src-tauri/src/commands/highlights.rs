use tauri::State;

use crate::database::highlights::HighlightRecord;
use crate::error::AppResult;
use crate::state::AppState;

#[tauri::command]
pub fn list_highlights(
    state: State<'_, AppState>,
    media_id: String,
) -> AppResult<Vec<HighlightRecord>> {
    state.db.with_connection(|connection| {
        crate::database::highlights::list_by_media(connection, &media_id)
    })
}
