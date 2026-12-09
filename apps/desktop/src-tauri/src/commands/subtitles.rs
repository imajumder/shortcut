use tauri::State;

use crate::captions::{self, MAX_SRT_BYTES};
use crate::database::subtitles::SubtitleRecord;
use crate::database::transcripts;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::time::now_rfc3339;

#[tauri::command]
pub fn get_clip_captions(
    state: State<'_, AppState>,
    clip_id: String,
) -> AppResult<Option<SubtitleRecord>> {
    state
        .db
        .with_connection(|connection| crate::database::subtitles::get_by_clip(connection, &clip_id))
}

/// Build SRT captions from the stored transcript, remapped onto the clip's
/// edited timeline. Requires a transcript; never invents text.
#[tauri::command]
pub fn generate_clip_captions(
    state: State<'_, AppState>,
    clip_id: String,
) -> AppResult<SubtitleRecord> {
    let clip = state
        .db
        .with_connection(|connection| crate::database::clips::require(connection, &clip_id))?;
    let media_id =
        clip.summary.media_id.clone().ok_or_else(|| {
            AppError::validation("This clip is not linked to a media file any more.")
        })?;

    let transcript = state
        .db
        .with_connection(|connection| transcripts::get_by_media(connection, &media_id))?
        .ok_or_else(|| AppError::validation("Transcribe this file before generating captions."))?;

    let clip_segments: Vec<(i64, i64)> = clip
        .segments
        .iter()
        .map(|segment| (segment.start_ms, segment.end_ms))
        .collect();
    let transcript_segments: Vec<(i64, i64, String)> = transcript
        .segments
        .iter()
        .map(|segment| (segment.start_ms, segment.end_ms, segment.text.clone()))
        .collect();

    let cues = captions::cues_for_clip(&clip_segments, &transcript_segments);
    if cues.is_empty() {
        return Err(AppError::validation(
            "No transcript text overlaps this clip's segments.",
        ));
    }

    let srt = captions::to_srt(&cues);
    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        crate::database::subtitles::replace_for_clip(connection, &clip_id, "srt", &srt, &now)
    })
}

/// Store edited SRT after validating it, so a broken file is rejected here
/// instead of failing the export.
#[tauri::command]
pub fn save_clip_captions(
    state: State<'_, AppState>,
    clip_id: String,
    content: String,
) -> AppResult<SubtitleRecord> {
    if content.len() > MAX_SRT_BYTES {
        return Err(AppError::validation("The caption file is too large."));
    }
    captions::parse_srt(&content)?;

    state
        .db
        .with_connection(|connection| crate::database::clips::require(connection, &clip_id))?;

    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        crate::database::subtitles::replace_for_clip(connection, &clip_id, "srt", &content, &now)
    })
}

#[tauri::command]
pub fn delete_clip_captions(state: State<'_, AppState>, clip_id: String) -> AppResult<bool> {
    state.db.with_connection(|connection| {
        crate::database::subtitles::delete_for_clip(connection, &clip_id)
    })
}

/// Choose how captions are burned in: plain SRT, or a word-level ASS style.
#[tauri::command]
pub fn set_clip_caption_style(
    state: State<'_, AppState>,
    clip_id: String,
    preset: String,
) -> AppResult<SubtitleRecord> {
    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        crate::database::subtitles::set_style(connection, &clip_id, &preset, &now)
    })
}
