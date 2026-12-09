use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::database::{media::MediaRecord, Database};
use crate::error::{AppError, AppResult};
use crate::filesystem;
use crate::media::{self, MediaCapabilities, ToolPaths};
use crate::state::AppState;

/// Peak envelope for the clip editor's waveform, read from the WAV that
/// transcription already extracted. Requires a transcription to have run.
#[tauri::command]
pub fn get_waveform(
    state: State<'_, AppState>,
    media_id: String,
    buckets: Option<usize>,
) -> AppResult<Vec<f32>> {
    let media = state.db.with_connection(|connection| {
        crate::database::media::require(connection, &media_id)
    })?;
    let directory = state.db.with_connection(|connection| {
        crate::database::projects::directory(connection, &media.project_id)
    })?;
    let audio = PathBuf::from(directory)
        .join("analysis")
        .join("audio")
        .join(format!("{media_id}.wav"));
    if !audio.is_file() {
        return Err(AppError::validation(
            "Run transcription first: the waveform is read from the extracted audio.",
        ));
    }
    crate::media::audio::waveform_peaks(&audio, buckets.unwrap_or(1200))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaItem {
    pub id: String,
    pub project_id: String,
    pub path: String,
    pub file_name: String,
    pub size_bytes: i64,
    pub duration_ms: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub container: Option<String>,
    pub thumbnail_path: Option<String>,
    /// Converted, player-safe copy (absolute path) when one exists.
    pub preview_path: Option<String>,
    pub preview_supported: bool,
    pub preview_note: Option<String>,
    pub file_exists: bool,
    pub created_at: String,
    pub updated_at: String,
}

fn preview_support(record: &MediaRecord) -> Option<String> {
    const VIDEO_CONTAINERS: &[&str] = &["mp4", "m4v", "mov", "webm"];
    const AUDIO_CONTAINERS: &[&str] = &[
        "mp4", "mov", "m4a", "mp3", "wav", "flac", "ogg", "opus", "webm",
    ];
    const VIDEO_CODECS: &[&str] = &["h264", "vp8", "vp9", "av1"];
    const AUDIO_CODECS: &[&str] = &[
        "aac",
        "mp3",
        "opus",
        "vorbis",
        "flac",
        "pcm_s16le",
        "pcm_s24le",
        "pcm_s32le",
        "pcm_f32le",
        "pcm_u8",
    ];

    let container = record.container.as_deref().unwrap_or_default();
    let has_video = record.video_codec.is_some() || record.width.is_some();

    if has_video {
        if !VIDEO_CONTAINERS.contains(&container) {
            return Some(format!(
                "The built-in player supports MP4, MOV and WebM. .{container} files need a preview transcode, which arrives in a later milestone."
            ));
        }
        if let Some(codec) = &record.video_codec {
            if !VIDEO_CODECS.contains(&codec.as_str()) {
                return Some(format!(
                    "This video uses {codec}, which the built-in player cannot decode. H.264, VP8, VP9 and AV1 are supported."
                ));
            }
        }
        if let Some(codec) = &record.audio_codec {
            if !AUDIO_CODECS.contains(&codec.as_str()) {
                return Some(format!(
                    "The audio track uses {codec}, which the built-in player cannot decode."
                ));
            }
        }
    } else {
        if !AUDIO_CONTAINERS.contains(&container) {
            return Some(format!(
                "The built-in player supports MP3, M4A, WAV, FLAC, OGG and Opus audio. .{container} files need a preview transcode."
            ));
        }
        if let Some(codec) = &record.audio_codec {
            if !AUDIO_CODECS.contains(&codec.as_str()) {
                return Some(format!(
                    "This audio uses {codec}, which the built-in player cannot decode."
                ));
            }
        }
    }

    None
}

fn to_item(project_directory: &Path, record: &MediaRecord) -> MediaItem {
    let thumbnail = record
        .thumbnail_path
        .as_ref()
        .map(|relative| project_directory.join(relative))
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned());
    let preview = record
        .preview_path
        .as_ref()
        .map(|relative| project_directory.join(relative))
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned());
    // An existing proxy makes the file playable, whatever its source codec.
    let preview_note = if preview.is_some() {
        None
    } else {
        preview_support(record)
    };

    MediaItem {
        id: record.id.clone(),
        project_id: record.project_id.clone(),
        path: record.path.clone(),
        file_name: record.file_name.clone(),
        size_bytes: record.size_bytes,
        duration_ms: record.duration_ms,
        width: record.width,
        height: record.height,
        fps: record.fps,
        video_codec: record.video_codec.clone(),
        audio_codec: record.audio_codec.clone(),
        container: record.container.clone(),
        thumbnail_path: thumbnail,
        preview_path: preview,
        preview_supported: preview_note.is_none(),
        preview_note,
        file_exists: Path::new(&record.path).is_file(),
        created_at: record.created_at.clone(),
        updated_at: record.updated_at.clone(),
    }
}

/// Grant the asset protocol read access to files we already verified. Only
/// paths stored in the database are passed here; renderer input is never used.
fn authorize_assets(app: &AppHandle, items: &[MediaItem]) {
    let scope = app.asset_protocol_scope();

    for item in items {
        if item.file_exists {
            if let Err(error) = scope.allow_file(&item.path) {
                log::warn!(
                    "Could not authorise media playback for {}: {error}",
                    item.path
                );
            }
        }
        if let Some(thumbnail) = &item.thumbnail_path {
            if let Err(error) = scope.allow_file(thumbnail) {
                log::warn!("Could not authorise thumbnail {thumbnail}: {error}");
            }
        }
        if let Some(preview) = &item.preview_path {
            if let Err(error) = scope.allow_file(preview) {
                log::warn!("Could not authorise preview {preview}: {error}");
            }
        }
    }
}

#[tauri::command]
pub fn list_media(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<Vec<MediaItem>> {
    let project_directory = state.db.with_connection(|connection| {
        crate::database::projects::directory(connection, &project_id)
    })?;
    let records = state
        .db
        .with_connection(|connection| crate::database::media::list(connection, &project_id))?;

    let project_directory = PathBuf::from(project_directory);
    let items: Vec<MediaItem> = records
        .iter()
        .map(|record| to_item(&project_directory, record))
        .collect();

    authorize_assets(&app, &items);
    Ok(items)
}

#[tauri::command]
pub async fn import_media(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    path: String,
) -> AppResult<MediaItem> {
    let database: Database = state.db.clone();
    let project_directory = database.with_connection(|connection| {
        crate::database::projects::directory(connection, &project_id)
    })?;
    let project_directory = PathBuf::from(project_directory);
    let timestamp = super::now_rfc3339();

    let worker_app = app.clone();
    let record = tauri::async_runtime::spawn_blocking(move || -> AppResult<MediaRecord> {
        let tools = ToolPaths::resolve(&worker_app)?;
        media::import::import(&database, &tools, &project_id, &path, &timestamp)
    })
    .await
    .map_err(|error| AppError::internal(format!("Media import task failed: {error}")))??;

    let item = to_item(&project_directory, &record);
    authorize_assets(&app, std::slice::from_ref(&item));

    // One-click flow: a new import can start the automatic pipeline. A failure
    // here must not lose the successful import, so it is only logged; the UI
    // can also start a run manually.
    if state.pipelines.should_auto_run() {
        if let Err(error) = state.pipelines.start(&record.project_id, &record.id) {
            log::warn!("Could not start the automatic pipeline for the import: {error}");
        }
    }

    Ok(item)
}

/// Build a playable proxy for a file the embedded player cannot decode (HEVC,
/// MKV, WMV...). Remuxes when the codecs are already player-safe, otherwise
/// re-encodes to H.264/AAC at 720p. The original is never modified.
#[tauri::command]
pub async fn create_preview(
    app: AppHandle,
    state: State<'_, AppState>,
    media_id: String,
) -> AppResult<MediaItem> {
    let database = state.db.clone();
    let record = database
        .with_connection(|connection| crate::database::media::require(connection, &media_id))?;
    let project_directory = PathBuf::from(database.with_connection(|connection| {
        crate::database::projects::directory(connection, &record.project_id)
    })?);

    let worker_app = app.clone();
    let worker_record = record.clone();
    let worker_directory = project_directory.clone();
    let relative = tauri::async_runtime::spawn_blocking(move || -> AppResult<String> {
        let tools = ToolPaths::resolve(&worker_app)?;
        let h264_available = media::capabilities(&worker_app).h264_mf;
        media::preview::create(&tools, &worker_record, &worker_directory, h264_available)
    })
    .await
    .map_err(|error| AppError::internal(format!("Preview task failed: {error}")))??;

    database.with_connection(|connection| {
        crate::database::media::set_preview_path(connection, &media_id, &relative)
    })?;

    let updated = database
        .with_connection(|connection| crate::database::media::require(connection, &media_id))?;
    let item = to_item(&project_directory, &updated);
    authorize_assets(&app, std::slice::from_ref(&item));
    Ok(item)
}

/// Remove a reference and its generated thumbnail. The source file is never
/// deleted or modified.
#[tauri::command]
pub fn remove_media(state: State<'_, AppState>, media_id: String) -> AppResult<()> {
    let record = state
        .db
        .with_connection(|connection| crate::database::media::require(connection, &media_id))?;
    let project_directory = state.db.with_connection(|connection| {
        crate::database::projects::directory(connection, &record.project_id)
    })?;
    let project_directory = PathBuf::from(project_directory);

    state
        .db
        .with_connection(|connection| crate::database::media::delete(connection, &media_id))?;

    let timestamp = super::now_rfc3339();
    if let Err(error) = state.db.with_connection(|connection| {
        crate::database::projects::touch_updated(connection, &record.project_id, &timestamp)
    }) {
        log::warn!("Could not update the project timestamp after removal: {error}");
    }
    media::touch_project_manifest(&project_directory, &timestamp);

    if let Some(relative) = &record.thumbnail_path {
        let thumbnail = project_directory.join(relative);
        if filesystem::is_path_within(&project_directory, &thumbnail) {
            match std::fs::remove_file(&thumbnail) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    log::warn!("Media was removed but its thumbnail could not be deleted: {error}");
                }
            }
        } else {
            log::warn!(
                "Refusing to delete a thumbnail outside the project folder: {}",
                thumbnail.display()
            );
        }
    }

    // The converted preview is a derived artifact too.
    if let Some(relative) = &record.preview_path {
        let preview = project_directory.join(relative);
        if filesystem::is_path_within(&project_directory, &preview) {
            match std::fs::remove_file(&preview) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => log::warn!("Could not delete the preview proxy: {error}"),
            }
        }
    }

    // Analysis artifacts derived from this media are safe to delete; the
    // source file never is.
    let scenes_dir = project_directory
        .join("analysis")
        .join("scenes")
        .join(&record.id);
    if scenes_dir.is_dir() && filesystem::is_path_within(&project_directory, &scenes_dir) {
        if let Err(error) = std::fs::remove_dir_all(&scenes_dir) {
            log::warn!("Could not remove scene previews: {error}");
        }
    }

    let audio_path = project_directory
        .join("analysis")
        .join("audio")
        .join(format!("{}.wav", record.id));
    if audio_path.is_file() && filesystem::is_path_within(&project_directory, &audio_path) {
        if let Err(error) = std::fs::remove_file(&audio_path) {
            log::warn!("Could not remove extracted audio: {error}");
        }
    }

    Ok(())
}

/// Real FFmpeg/FFprobe capability report for the Settings screen.
#[tauri::command]
pub fn get_media_capabilities(app: AppHandle) -> MediaCapabilities {
    media::capabilities(&app)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        container: &str,
        video_codec: Option<&str>,
        audio_codec: Option<&str>,
        width: Option<i64>,
    ) -> MediaRecord {
        MediaRecord {
            id: "m1".to_string(),
            project_id: "p1".to_string(),
            path: "C:/Media/sample".to_string(),
            file_name: "sample".to_string(),
            size_bytes: 1,
            duration_ms: Some(1000),
            width,
            height: width.map(|_| 1080),
            fps: width.map(|_| 30.0),
            video_codec: video_codec.map(str::to_string),
            audio_codec: audio_codec.map(str::to_string),
            container: Some(container.to_string()),
            thumbnail_path: None,
            preview_path: None,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
        }
    }

    #[test]
    fn accepts_current_chromium_video_and_audio_codecs() {
        assert!(preview_support(&record("mp4", Some("h264"), Some("aac"), Some(1920))).is_none());
        assert!(preview_support(&record("webm", Some("vp9"), Some("opus"), Some(1280))).is_none());
        assert!(preview_support(&record("mp3", None, Some("mp3"), None)).is_none());
        assert!(preview_support(&record("mp4", None, Some("aac"), None)).is_none());
    }

    #[test]
    fn explains_unsupported_containers_and_codecs() {
        let matroska =
            preview_support(&record("mkv", Some("h264"), Some("aac"), Some(1920))).unwrap();
        assert!(matroska.contains(".mkv"));

        let mpeg4 = preview_support(&record("mp4", Some("mpeg4"), Some("aac"), Some(640))).unwrap();
        assert!(mpeg4.contains("mpeg4"));

        let audio = preview_support(&record("wma", None, Some("wmav2"), None)).unwrap();
        assert!(audio.contains(".wma"));
    }
}
