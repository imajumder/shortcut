use serde::Deserialize;
use tauri::State;

use crate::database::clips::{
    self, ClipDetail, ClipFields, ClipSummary, ASPECT_RATIOS, CROP_MODES,
};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::time::now_rfc3339;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateClipInput {
    pub project_id: String,
    pub media_id: String,
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub aspect_ratio: Option<String>,
    pub crop_mode: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentInput {
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateClipInput {
    pub name: String,
    pub title: String,
    pub description: String,
    pub aspect_ratio: String,
    pub crop_mode: String,
    pub segments: Vec<SegmentInput>,
}

/// Options the UI may offer. Kept in one place so the editor cannot invent a
/// format the renderer does not support.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipOptions {
    pub aspect_ratios: Vec<String>,
    pub crop_modes: Vec<String>,
    pub max_segments: usize,
}

#[tauri::command]
pub fn get_clip_options() -> ClipOptions {
    ClipOptions {
        aspect_ratios: ASPECT_RATIOS
            .iter()
            .map(|value| value.to_string())
            .collect(),
        crop_modes: CROP_MODES.iter().map(|value| value.to_string()).collect(),
        max_segments: clips::MAX_SEGMENTS,
    }
}

#[tauri::command]
pub fn create_clip(state: State<'_, AppState>, input: CreateClipInput) -> AppResult<ClipDetail> {
    let media = state.db.with_connection(|connection| {
        crate::database::media::require(connection, &input.media_id)
    })?;
    if media.project_id != input.project_id {
        return Err(AppError::validation(
            "The media file does not belong to this project.",
        ));
    }

    let fields = ClipFields {
        name: &input.name,
        title: input.title.as_deref().unwrap_or(""),
        description: input.description.as_deref().unwrap_or(""),
        aspect_ratio: input.aspect_ratio.as_deref().unwrap_or("9:16"),
        // Blur fill by default: it keeps the whole frame instead of cutting a
        // landscape recording down to a narrow vertical slice.
        crop_mode: input.crop_mode.as_deref().unwrap_or("blur"),
    };
    let now = now_rfc3339();

    let clip_id = state.db.with_connection(|connection| {
        clips::create(
            connection,
            &input.project_id,
            &input.media_id,
            &fields,
            &[(input.start_ms, input.end_ms)],
            &now,
        )
    })?;

    state.db.with_connection(|connection| {
        crate::database::projects::touch_updated(connection, &input.project_id, &now)
    })?;

    state
        .db
        .with_connection(|connection| clips::require(connection, &clip_id))
}

/// Track the subject across this clip's segments and store the plan. The
/// engine job reports real progress in the Processing panel; this command
/// blocks (on a worker thread) until it finishes, then saves the result.
#[tauri::command]
pub async fn plan_clip_reframe(
    state: State<'_, AppState>,
    clip_id: String,
) -> AppResult<ClipDetail> {
    let clip = state
        .db
        .with_connection(|connection| clips::require(connection, &clip_id))?;
    let media_id = clip.summary.media_id.clone().ok_or_else(|| {
        AppError::validation("This clip is not linked to a media file any more.")
    })?;
    let segments: Vec<serde_json::Value> = clip
        .segments
        .iter()
        .map(|segment| {
            serde_json::json!({ "startMs": segment.start_ms, "endMs": segment.end_ms })
        })
        .collect();

    let job = state.jobs.start_job_with(
        &clip.summary.project_id,
        &media_id,
        crate::jobs::PLAN_REFRAME,
        Some(serde_json::json!({ "segments": segments })),
    )?;

    let jobs = std::sync::Arc::clone(&state.jobs);
    let job_id = job.id.clone();
    let finished = tauri::async_runtime::spawn_blocking(move || {
        jobs.wait_for_terminal(&job_id, std::time::Duration::from_secs(900))
    })
    .await
    .map_err(|error| AppError::internal(format!("The reframe task failed: {error}")))??;

    if finished.status != crate::database::jobs::STATUS_COMPLETED {
        return Err(AppError::validation(
            finished
                .error_message
                .unwrap_or_else(|| "Subject tracking failed.".to_string()),
        ));
    }

    let result: serde_json::Value =
        serde_json::from_str(finished.result_json.as_deref().unwrap_or("{}"))
            .unwrap_or_else(|_| serde_json::json!({}));
    let plan = serde_json::json!({
        "smart": true,
        "segments": result.get("segments").cloned().unwrap_or_default(),
        "width": result.get("width").cloned().unwrap_or_default(),
        "height": result.get("height").cloned().unwrap_or_default(),
    });

    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        clips::set_crop_plan(connection, &clip_id, &plan.to_string(), &now)
    })?;
    state
        .db
        .with_connection(|connection| clips::require(connection, &clip_id))
}

#[tauri::command]
pub fn list_clips(state: State<'_, AppState>, project_id: String) -> AppResult<Vec<ClipSummary>> {
    state
        .db
        .with_connection(|connection| clips::list(connection, &project_id))
}

#[tauri::command]
pub fn get_clip(state: State<'_, AppState>, clip_id: String) -> AppResult<ClipDetail> {
    state
        .db
        .with_connection(|connection| clips::require(connection, &clip_id))
}

#[tauri::command]
pub fn update_clip(
    state: State<'_, AppState>,
    clip_id: String,
    input: UpdateClipInput,
) -> AppResult<ClipDetail> {
    let fields = ClipFields {
        name: &input.name,
        title: &input.title,
        description: &input.description,
        aspect_ratio: &input.aspect_ratio,
        crop_mode: &input.crop_mode,
    };
    let segments: Vec<(i64, i64)> = input
        .segments
        .iter()
        .map(|segment| (segment.start_ms, segment.end_ms))
        .collect();
    let now = now_rfc3339();

    let detail = state.db.with_connection(|connection| {
        clips::update(connection, &clip_id, &fields, &segments, &now)
    })?;

    if let Err(error) = state.db.with_connection(|connection| {
        crate::database::projects::touch_updated(connection, &detail.summary.project_id, &now)
    }) {
        log::warn!("Could not update the project timestamp after a clip edit: {error}");
    }

    Ok(detail)
}

#[tauri::command]
pub fn delete_clip(state: State<'_, AppState>, clip_id: String) -> AppResult<bool> {
    let project_id = state
        .db
        .with_connection(|connection| -> AppResult<Option<String>> {
            Ok(clips::get(connection, &clip_id)?.map(|detail| detail.summary.project_id))
        })?;

    let deleted = state
        .db
        .with_connection(|connection| clips::delete(connection, &clip_id))?;

    if deleted {
        if let Some(project_id) = project_id {
            let now = now_rfc3339();
            if let Err(error) = state.db.with_connection(|connection| {
                crate::database::projects::touch_updated(connection, &project_id, &now)
            }) {
                log::warn!("Could not update the project timestamp after a clip delete: {error}");
            }
        }
    }

    Ok(deleted)
}
