//! Playable preview proxy for media the embedded player cannot decode.
//!
//! The original file stays the only source for analysis and export. This module
//! produces a small Chromium-safe copy under `<project>/media/previews`:
//!
//! - **Remux** when the codecs are already player-safe (an MKV with H.264/AAC
//!   becomes an MP4 in seconds, no quality loss).
//! - **Transcode** otherwise (HEVC, WMV, MPEG-2, AC-3...) to H.264/AAC at 720p,
//!   or VP9/Opus when the machine has no H.264 encoder.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::database::media::MediaRecord;
use crate::error::{AppError, AppResult};

use super::tools::{run_captured, ToolPaths};

/// What the proxy will be.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewPlan {
    /// File extension of the proxy (`mp4`, `webm` or `m4a`).
    pub extension: &'static str,
    /// Copy the streams instead of re-encoding.
    pub remux: bool,
    pub has_audio: bool,
    pub has_video: bool,
}

const REMUX_VIDEO_MP4: &[&str] = &["h264"];
const REMUX_VIDEO_WEBM: &[&str] = &["vp8", "vp9", "av1"];
const REMUX_AUDIO_MP4: &[&str] = &["aac", "mp3"];
const REMUX_AUDIO_WEBM: &[&str] = &["opus", "vorbis"];

/// Decide how to build the proxy. Pure so it can be tested without FFmpeg.
pub fn plan(record: &MediaRecord, h264_available: bool) -> PreviewPlan {
    let video = record.video_codec.as_deref().unwrap_or_default();
    let audio = record.audio_codec.as_deref().unwrap_or_default();
    let has_audio = record.audio_codec.is_some();
    let has_video = record.video_codec.is_some() || record.width.is_some();

    if !has_video {
        // Audio only: AAC/MP3 can be copied into an M4A, anything else is
        // re-encoded to AAC.
        let remux = matches!(audio, "aac" | "mp3");
        return PreviewPlan {
            extension: "m4a",
            remux,
            has_audio,
            has_video: false,
        };
    }

    if REMUX_VIDEO_MP4.contains(&video) && (!has_audio || REMUX_AUDIO_MP4.contains(&audio)) {
        return PreviewPlan {
            extension: "mp4",
            remux: true,
            has_audio,
            has_video: true,
        };
    }
    if REMUX_VIDEO_WEBM.contains(&video) && (!has_audio || REMUX_AUDIO_WEBM.contains(&audio)) {
        return PreviewPlan {
            extension: "webm",
            remux: true,
            has_audio,
            has_video: true,
        };
    }

    // The codecs are not player-safe: re-encode.
    if h264_available {
        PreviewPlan {
            extension: "mp4",
            remux: false,
            has_audio,
            has_video: true,
        }
    } else {
        PreviewPlan {
            extension: "webm",
            remux: false,
            has_audio,
            has_video: true,
        }
    }
}

/// A hard bound for the proxy work, scaled by the source duration.
pub fn proxy_timeout(duration_ms: Option<i64>, remux: bool) -> Duration {
    if remux {
        return Duration::from_secs(120);
    }
    let seconds = duration_ms.unwrap_or(0).max(0) / 1000;
    Duration::from_secs((seconds.saturating_mul(2) + 300).min(2 * 60 * 60) as u64)
}

/// FFmpeg arguments for the proxy. `-an` keeps files without audio from gaining
/// a silent track.
pub fn build_args(source: &Path, output: &Path, plan: &PreviewPlan) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-i".into(),
        source.as_os_str().to_os_string(),
    ];

    if plan.remux {
        args.push("-c".into());
        args.push("copy".into());
    } else if plan.extension == "webm" {
        args.extend(
            ["-c:v", "libvpx-vp9", "-b:v", "2M", "-c:a", "libopus", "-b:a", "128k"]
                .map(OsString::from),
        );
    } else if plan.has_video {
        args.extend(
            [
                "-vf",
                "scale=-2:720",
                "-c:v",
                "h264_mf",
                "-b:v",
                "4M",
                "-c:a",
                "aac",
                "-b:a",
                "160k",
            ]
            .map(OsString::from),
        );
    } else {
        // Audio-only transcode.
        args.extend(["-c:a", "aac", "-b:a", "160k"].map(OsString::from));
    }

    if !plan.has_audio {
        args.push("-an".into());
    }
    if plan.extension == "mp4" || plan.extension == "m4a" {
        args.extend(["-movflags", "+faststart"].map(OsString::from));
    }

    args.push("-y".into());
    args.push(output.as_os_str().to_os_string());
    args
}

/// Build the proxy if it does not exist yet and return its path relative to
/// the project directory (forward slashes, like thumbnails).
pub fn create(
    tools: &ToolPaths,
    record: &MediaRecord,
    project_directory: &Path,
    h264_available: bool,
) -> AppResult<String> {
    let source = PathBuf::from(&record.path);
    if !source.is_file() {
        return Err(AppError::not_found(
            "The source media file is missing. Re-import it first.",
        ));
    }

    let plan = self::plan(record, h264_available);
    let directory = project_directory.join("media").join("previews");
    std::fs::create_dir_all(&directory)?;

    let file_name = format!("{}.{}", record.id, plan.extension);
    let output = directory.join(&file_name);
    let relative = format!("media/previews/{file_name}");
    if output.is_file() {
        return Ok(relative);
    }

    let temp = directory.join(format!(".{}.part.{}", record.id, plan.extension));
    let args = build_args(&source, &temp, &plan);
    let timeout = proxy_timeout(record.duration_ms, plan.remux);
    let result = (|| -> AppResult<()> {
        let captured = run_captured(&tools.ffmpeg, &args, timeout)?;
        if !captured.success {
            let detail: String = captured.stderr_text().chars().take(500).collect();
            return Err(AppError::internal(format!(
                "Could not build the preview: {detail}"
            )));
        }
        if std::fs::metadata(&temp).map(|meta| meta.len()).unwrap_or(0) == 0 {
            return Err(AppError::internal(
                "FFmpeg reported success but produced an empty preview.",
            ));
        }
        if output.exists() {
            std::fs::remove_file(&output)?;
        }
        std::fs::rename(&temp, &output)?;
        Ok(())
    })();

    if result.is_err() && temp.exists() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map(|()| relative)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        container: &str,
        video: Option<&str>,
        audio: Option<&str>,
        width: Option<i64>,
    ) -> MediaRecord {
        MediaRecord {
            id: "m1".to_string(),
            project_id: "p1".to_string(),
            path: "C:/Media/sample".to_string(),
            file_name: "sample".to_string(),
            size_bytes: 1,
            duration_ms: Some(10_000),
            width,
            height: width.map(|_| 1080),
            fps: width.map(|_| 30.0),
            video_codec: video.map(str::to_string),
            audio_codec: audio.map(str::to_string),
            container: Some(container.to_string()),
            thumbnail_path: None,
            preview_path: None,
            created_at: "t".to_string(),
            updated_at: "t".to_string(),
        }
    }

    #[test]
    fn remuxes_when_the_codecs_are_player_safe() {
        // MKV with H.264/AAC only needs a container change.
        let decision = plan(&record("mkv", Some("h264"), Some("aac"), Some(1920)), true);
        assert!(decision.remux);
        assert_eq!(decision.extension, "mp4");

        // VP9/Opus stays in WebM.
        let decision = plan(&record("mkv", Some("vp9"), Some("opus"), Some(1920)), true);
        assert!(decision.remux);
        assert_eq!(decision.extension, "webm");
    }

    #[test]
    fn transcodes_hevc_and_unsafe_audio() {
        let decision = plan(&record("mp4", Some("hevc"), Some("aac"), Some(1920)), true);
        assert!(!decision.remux);
        assert_eq!(decision.extension, "mp4");

        // H.264 video but AC-3 audio: the audio is not player-safe.
        let decision = plan(&record("mkv", Some("h264"), Some("ac3"), Some(1920)), true);
        assert!(!decision.remux);
        assert_eq!(decision.extension, "mp4");

        // Without a hardware H.264 encoder the proxy is VP9/Opus.
        let decision = plan(&record("mp4", Some("hevc"), Some("aac"), Some(1920)), false);
        assert!(!decision.remux);
        assert_eq!(decision.extension, "webm");
    }

    #[test]
    fn audio_only_files_become_m4a() {
        let plan = plan(&record("wma", None, Some("wmav2"), None), true);
        assert_eq!(plan.extension, "m4a");
        assert!(!plan.remux);
        assert!(!plan.has_video);
    }

    #[test]
    fn arguments_match_the_plan() {
        let remux = plan(&record("mkv", Some("h264"), Some("aac"), Some(1920)), true);
        let args = build_args(Path::new("in.mkv"), Path::new("out.mp4"), &remux);
        let text = args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.contains("-c copy"));
        assert!(text.contains("-movflags +faststart"));

        let transcode = plan(&record("mp4", Some("hevc"), Some("aac"), Some(1920)), true);
        let args = build_args(Path::new("in.mp4"), Path::new("out.mp4"), &transcode);
        let text = args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.contains("scale=-2:720"));
        assert!(text.contains("-c:v h264_mf"));
    }

    #[test]
    fn builds_a_real_playable_proxy() {
        let Ok(tools) = ToolPaths::discover() else {
            eprintln!("skipping: FFmpeg is not installed");
            return;
        };
        let temp = tempfile::tempdir().expect("tempdir");
        let source = temp.path().join("source.mkv");

        // MPEG-4 video + AAC in an MKV: importable, but not player-safe.
        let args: Vec<OsString> = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "testsrc=size=160x120:rate=10:duration=1".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "sine=frequency=440:duration=1".into(),
            "-shortest".into(),
            "-c:v".into(),
            "mpeg4".into(),
            "-c:a".into(),
            "aac".into(),
            "-y".into(),
            source.as_os_str().to_os_string(),
        ];
        let generated =
            run_captured(&tools.ffmpeg, &args, Duration::from_secs(60)).expect("ffmpeg");
        assert!(generated.success, "{}", generated.stderr_text());

        let mut input = record("mkv", Some("mpeg4"), Some("aac"), Some(160));
        input.path = source.to_string_lossy().into_owned();
        input.duration_ms = Some(1_000);

        let project = temp.path().join("project");
        std::fs::create_dir_all(&project).expect("project dir");
        let relative = create(&tools, &input, &project, true).expect("proxy");

        assert!(relative.starts_with("media/previews/"));
        let output = project.join(&relative);
        assert!(output.is_file());
        assert!(std::fs::metadata(&output).expect("metadata").len() > 0);

        // The proxy must really be a player-safe H.264 file.
        let probe = run_captured(
            &tools.ffprobe,
            &[
                OsString::from("-v"),
                OsString::from("error"),
                OsString::from("-show_entries"),
                OsString::from("stream=codec_name"),
                OsString::from("-of"),
                OsString::from("csv=p=0"),
                output.as_os_str().to_os_string(),
            ],
            Duration::from_secs(60),
        )
        .expect("ffprobe");
        assert!(probe.success);
        assert!(probe.stdout_text().contains("h264"));
    }

    #[test]
    fn timeouts_are_bounded() {
        assert_eq!(proxy_timeout(Some(3_600_000), true), Duration::from_secs(120));
        assert_eq!(
            proxy_timeout(Some(3_600_000), false),
            Duration::from_secs(2 * 3600)
        );
    }
}
