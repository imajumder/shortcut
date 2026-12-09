use tauri::State;

use crate::database::highlights::{self, FeedbackSummary, HighlightRecord};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::time::now_rfc3339;

#[tauri::command]
pub fn list_highlights(
    state: State<'_, AppState>,
    media_id: String,
) -> AppResult<Vec<HighlightRecord>> {
    state.db.with_connection(|connection| {
        crate::database::highlights::list_by_media(connection, &media_id)
    })
}

/// Thumbs up/down on a highlight. The verdict tunes the weights of the next
/// detection run for this project, and the summary is returned for the UI.
#[tauri::command]
pub fn set_highlight_feedback(
    state: State<'_, AppState>,
    highlight_id: String,
    verdict: String,
) -> AppResult<FeedbackSummary> {
    if verdict != "up" && verdict != "down" {
        return Err(AppError::validation(
            "The verdict must be 'up' or 'down'.",
        ));
    }

    let highlight = state
        .db
        .with_connection(|connection| highlights::get(connection, &highlight_id))?
        .ok_or_else(|| AppError::not_found("That highlight no longer exists."))?;

    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        highlights::record_feedback(
            connection,
            &highlight.project_id,
            &highlight_id,
            &verdict,
            &highlight.scores_json,
            &now,
        )
    })?;

    state.db.with_connection(|connection| {
        highlights::feedback_summary(connection, &highlight.project_id)
    })
}

#[tauri::command]
pub fn get_highlight_feedback(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<FeedbackSummary> {
    state.db.with_connection(|connection| {
        highlights::feedback_summary(connection, &project_id)
    })
}
