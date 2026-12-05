use tauri::State;

use crate::database::transcripts::{self, TranscriptRecord};
use crate::error::AppResult;
use crate::jobs::TranscriptionStatus;
use crate::state::AppState;

#[tauri::command]
pub fn get_transcript(
    state: State<'_, AppState>,
    media_id: String,
) -> AppResult<Option<TranscriptRecord>> {
    state
        .db
        .with_connection(|connection| transcripts::get_by_media(connection, &media_id))
}

#[tauri::command]
pub fn get_transcription_status(state: State<'_, AppState>) -> TranscriptionStatus {
    state.jobs.transcription_status()
}
