use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::database::{media::MediaRecord, Database};
use crate::error::{AppError, AppResult};
use crate::filesystem;

use super::probe;
use super::thumbnail;
use super::tools::ToolPaths;

/// Containers we are willing to probe. Playback support is checked separately
/// against the actual codecs, because a container alone does not guarantee that
/// the embedded Chromium player can decode it.
const ALLOWED_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "mts",
    "3gp", "3g2", "ogv", "f4v", "mxf", "vob", "asf", "rm", "rmvb", "mp3", "m4a", "m4b", "aac",
    "wav", "flac", "ogg", "oga", "opus", "wma", "mka", "aiff", "ac3", "eac3", "dts", "ape", "wv",
];

/// Resolve and validate a user-selected file. The path comes from a native
/// dialog, but it is still treated as untrusted input.
pub fn validate_source(raw: &Path) -> AppResult<PathBuf> {
    if !raw.is_absolute() {
        return Err(AppError::validation(
            "The selected media path must be absolute.",
        ));
    }

    let canonical = raw.canonicalize().map_err(|error| {
        AppError::validation(format!("The selected file could not be opened: {error}"))
    })?;

    if !canonical.is_file() {
        return Err(AppError::validation("The selected path is not a file."));
    }

    let extension = canonical
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    if !ALLOWED_EXTENSIONS.contains(&extension.as_str()) {
        return Err(AppError::validation(format!(
            "This file type is not supported. Choose a video or audio file (MP4, MOV, MKV, WebM, MP3, WAV, and similar).{}",
            if extension.is_empty() {
                String::new()
            } else {
                format!(" Received .{extension}.")
            }
        )));
    }

    Ok(filesystem::strip_verbatim_prefix(&canonical))
}

/// Import one file into a project. The source file is only read; it is never
/// copied, moved or modified.
pub fn import(
    db: &Database,
    tools: &ToolPaths,
    project_id: &str,
    raw_path: &str,
    now: &str,
) -> AppResult<MediaRecord> {
    let project_directory = db.with_connection(|connection| {
        crate::database::projects::directory(connection, project_id)
    })?;
    let project_directory = PathBuf::from(project_directory);

    let source = validate_source(Path::new(raw_path))?;
    let source_string = source.to_string_lossy().into_owned();

    if db
        .with_connection(|connection| {
            crate::database::media::find_by_path(connection, project_id, &source_string)
        })?
        .is_some()
    {
        return Err(AppError::conflict(
            "This file is already part of the project.",
        ));
    }

    let metadata = fs::metadata(&source)?;
    let probed = probe::probe_file(tools, &source)?;

    let file_name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| AppError::validation("The selected file has no name."))?;
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    let id = Uuid::new_v4().to_string();
    let relative_thumbnail = probed.has_video.then(|| {
        PathBuf::from("media")
            .join("thumbnails")
            .join(format!("{id}.jpg"))
    });

    if let Some(relative) = &relative_thumbnail {
        thumbnail::generate(
            tools,
            &source,
            &project_directory.join(relative),
            probed.duration_ms,
        )?;
    }

    let record = MediaRecord {
        id,
        project_id: project_id.to_string(),
        path: source_string,
        file_name,
        size_bytes: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
        duration_ms: probed.duration_ms,
        width: probed.width,
        height: probed.height,
        fps: probed.fps,
        video_codec: probed.video_codec,
        audio_codec: probed.audio_codec,
        container: Some(extension),
        thumbnail_path: relative_thumbnail.map(|path| path.to_string_lossy().replace('\\', "/")),
        preview_path: None,
        created_at: now.to_string(),
        updated_at: now.to_string(),
    };

    let insert =
        db.with_connection(|connection| crate::database::media::insert(connection, &record));
    if let Err(error) = insert {
        remove_thumbnail(&project_directory, &record);
        return Err(error);
    }

    if let Err(error) = db.with_connection(|connection| {
        crate::database::projects::touch_updated(connection, project_id, now)
    }) {
        log::warn!("Could not update the project timestamp after import: {error}");
    }
    super::touch_project_manifest(&project_directory, now);

    Ok(record)
}

fn remove_thumbnail(project_directory: &Path, record: &MediaRecord) {
    if let Some(relative) = &record.thumbnail_path {
        let path = project_directory.join(relative);
        if let Err(error) = fs::remove_file(&path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!(
                    "Could not remove orphaned thumbnail {}: {error}",
                    path.display()
                );
            }
        }
    }
}

/// Best-effort manifest timestamp refresh lives in `media::touch_project_manifest`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::{media, projects};
    use crate::filesystem;
    use std::ffi::OsString;
    use std::time::Duration;

    fn sample_video(tools: &ToolPaths, path: &Path) {
        let args: Vec<OsString> = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "testsrc=size=320x240:rate=25:duration=2".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=440:duration=2".into(),
            "-shortest".into(),
            "-c:v".into(),
            "mpeg4".into(),
            "-q:v".into(),
            "6".into(),
            "-c:a".into(),
            "aac".into(),
            "-y".into(),
            path.as_os_str().to_os_string(),
        ];
        let output =
            super::super::tools::run_captured(&tools.ffmpeg, &args, Duration::from_secs(60))
                .expect("ffmpeg");
        assert!(
            output.success,
            "sample generation failed: {}",
            output.stderr_text()
        );
    }

    fn setup() -> Option<(tempfile::TempDir, Database, ToolPaths, PathBuf)> {
        let tools = match ToolPaths::discover() {
            Ok(tools) => tools,
            Err(_) => {
                eprintln!("skipping media import test: FFmpeg is not installed");
                return None;
            }
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&temp.path().join("test.db")).expect("database");
        let project_dir = temp.path().join("project");
        filesystem::create_project_tree(&project_dir).expect("tree");
        filesystem::atomic_write(&project_dir.join("project.json"), b"{\"schemaVersion\":1}")
            .expect("manifest");

        database
            .with_connection(|connection| {
                projects::insert(
                    connection,
                    &projects::Project {
                        id: "p1".to_string(),
                        name: "Media Test".to_string(),
                        description: String::new(),
                        directory: project_dir.to_string_lossy().into_owned(),
                        created_at: "2026-01-01T00:00:00.000Z".to_string(),
                        updated_at: "2026-01-01T00:00:00.000Z".to_string(),
                        media_count: 0,
                        analysis_job_count: 0,
                        clip_count: 0,
                    },
                )
            })
            .expect("project");

        Some((temp, database, tools, project_dir))
    }

    #[test]
    fn imports_real_media_with_metadata_and_thumbnail() {
        let Some((_temp, database, tools, project_dir)) = setup() else {
            return;
        };

        let source = project_dir.join("sample.mp4");
        sample_video(&tools, &source);

        let record = import(
            &database,
            &tools,
            "p1",
            source.to_string_lossy().as_ref(),
            "2026-01-02T00:00:00.000Z",
        )
        .expect("import");

        assert_eq!(record.file_name, "sample.mp4");
        assert_eq!(record.container.as_deref(), Some("mp4"));
        assert_eq!(record.width, Some(320));
        assert_eq!(record.height, Some(240));
        assert_eq!(record.video_codec.as_deref(), Some("mpeg4"));
        assert_eq!(record.audio_codec.as_deref(), Some("aac"));
        assert!(record.duration_ms.unwrap_or_default() >= 1_500);
        assert!(record.size_bytes > 0);

        let relative = record.thumbnail_path.as_deref().expect("thumbnail");
        let thumbnail = project_dir.join(relative);
        assert!(thumbnail.is_file());
        let bytes = fs::read(&thumbnail).expect("thumbnail bytes");
        assert_eq!(&bytes[..2], &[0xFF, 0xD8], "thumbnail must be a JPEG");

        let listed = database
            .with_connection(|connection| media::list(connection, "p1"))
            .expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, record.id);

        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(project_dir.join("project.json")).unwrap()).unwrap();
        assert_eq!(manifest["updatedAt"], "2026-01-02T00:00:00.000Z");
    }

    #[test]
    fn rejects_duplicate_and_unsupported_files() {
        let Some((_temp, database, tools, project_dir)) = setup() else {
            return;
        };

        let source = project_dir.join("sample.mp4");
        sample_video(&tools, &source);
        import(
            &database,
            &tools,
            "p1",
            source.to_string_lossy().as_ref(),
            "2026-01-02T00:00:00.000Z",
        )
        .expect("first import");

        let duplicate = import(
            &database,
            &tools,
            "p1",
            source.to_string_lossy().as_ref(),
            "2026-01-02T00:00:00.000Z",
        )
        .expect_err("duplicate");
        assert!(matches!(duplicate, AppError::Conflict(_)));

        let text = project_dir.join("notes.txt");
        fs::write(&text, b"not media").unwrap();
        let unsupported = import(
            &database,
            &tools,
            "p1",
            text.to_string_lossy().as_ref(),
            "2026-01-02T00:00:00.000Z",
        )
        .expect_err("unsupported");
        assert!(matches!(unsupported, AppError::Validation(_)));
    }

    #[test]
    fn rejects_relative_and_missing_paths() {
        assert!(matches!(
            validate_source(Path::new("relative.mp4")),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            validate_source(Path::new("C:/definitely-missing-file-12345.mp4")),
            Err(AppError::Validation(_))
        ));
    }
}
