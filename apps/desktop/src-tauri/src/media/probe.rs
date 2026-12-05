use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

use super::tools::{run_captured, ToolPaths};

/// Metadata copied from FFprobe. Nothing here is estimated: missing values
/// stay `None` and the UI shows them as unknown.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaProbe {
    pub duration_ms: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub container: Option<String>,
    pub has_video: bool,
    pub has_audio: bool,
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Deserialize)]
struct RawProbe {
    #[serde(default)]
    format: Option<RawFormat>,
    #[serde(default)]
    streams: Vec<RawStream>,
}

#[derive(Debug, Deserialize)]
struct RawFormat {
    duration: Option<String>,
    format_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
    #[serde(default)]
    disposition: RawDisposition,
}

#[derive(Debug, Default, Deserialize)]
struct RawDisposition {
    #[serde(default)]
    attached_pic: i64,
}

pub fn probe_file(tools: &ToolPaths, path: &Path) -> AppResult<MediaProbe> {
    let args: Vec<OsString> = vec![
        "-v".into(),
        "error".into(),
        "-print_format".into(),
        "json".into(),
        "-show_format".into(),
        "-show_streams".into(),
        "-i".into(),
        path.as_os_str().to_os_string(),
    ];

    let output = run_captured(&tools.ffprobe, &args, PROBE_TIMEOUT)?;
    if !output.success {
        let detail = output.stderr_text();
        let preview: String = detail.chars().take(500).collect();
        return Err(AppError::validation(format!(
            "This file could not be read as media.{}",
            if preview.is_empty() {
                String::new()
            } else {
                format!(" FFprobe reported: {preview}")
            }
        )));
    }

    parse_probe_json(&output.stdout)
}

pub fn parse_probe_json(bytes: &[u8]) -> AppResult<MediaProbe> {
    let raw: RawProbe = serde_json::from_slice(bytes).map_err(|error| {
        AppError::validation(format!("FFprobe returned unreadable metadata: {error}"))
    })?;

    let video = raw.streams.iter().find(|stream| {
        stream.codec_type.as_deref() == Some("video") && stream.disposition.attached_pic == 0
    });
    let audio = raw
        .streams
        .iter()
        .find(|stream| stream.codec_type.as_deref() == Some("audio"));

    let has_video = video.is_some();
    let has_audio = audio.is_some();

    if !has_video && !has_audio {
        return Err(AppError::validation(
            "The selected file contains no audio or video streams.",
        ));
    }

    let duration_ms = raw
        .format
        .as_ref()
        .and_then(|format| parse_ms(format.duration.as_deref()))
        .or_else(|| {
            raw.streams
                .iter()
                .filter_map(|stream| parse_ms(stream.duration.as_deref()))
                .max()
        });

    let fps = video.and_then(|stream| {
        parse_rate(stream.avg_frame_rate.as_deref())
            .or_else(|| parse_rate(stream.r_frame_rate.as_deref()))
    });

    let container = raw.format.as_ref().and_then(|format| {
        format
            .format_name
            .as_deref()
            .and_then(|names| names.split(',').next())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
    });

    Ok(MediaProbe {
        duration_ms,
        width: video.and_then(|stream| stream.width),
        height: video.and_then(|stream| stream.height),
        fps,
        video_codec: video.and_then(|stream| stream.codec_name.clone()),
        audio_codec: audio.and_then(|stream| stream.codec_name.clone()),
        container,
        has_video,
        has_audio,
    })
}

fn parse_ms(raw: Option<&str>) -> Option<i64> {
    let seconds: f64 = raw?.trim().parse().ok()?;
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    Some((seconds * 1000.0).round() as i64)
}

fn parse_rate(raw: Option<&str>) -> Option<f64> {
    let raw = raw?.trim();
    let (numerator, denominator) = raw.split_once('/')?;
    let numerator: f64 = numerator.parse().ok()?;
    let denominator: f64 = denominator.parse().ok()?;
    if denominator == 0.0 {
        return None;
    }
    let rate = numerator / denominator;
    if !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    Some((rate * 1000.0).round() / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"{
        "streams": [
            {"codec_type":"video","codec_name":"h264","width":1920,"height":1080,
             "avg_frame_rate":"30000/1001","r_frame_rate":"30000/1001","duration":"12.500000",
             "disposition":{"attached_pic":0}},
            {"codec_type":"audio","codec_name":"aac","duration":"12.480000",
             "disposition":{"attached_pic":0}}
        ],
        "format": {"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"12.520000"}
    }"#;

    #[test]
    fn parses_video_and_audio_metadata() {
        let probe = parse_probe_json(FULL.as_bytes()).expect("probe");
        assert_eq!(probe.duration_ms, Some(12_520));
        assert_eq!(probe.width, Some(1920));
        assert_eq!(probe.height, Some(1080));
        assert_eq!(probe.fps, Some(29.97));
        assert_eq!(probe.video_codec.as_deref(), Some("h264"));
        assert_eq!(probe.audio_codec.as_deref(), Some("aac"));
        assert_eq!(probe.container.as_deref(), Some("mov"));
        assert!(probe.has_video);
        assert!(probe.has_audio);
    }

    #[test]
    fn ignores_cover_art_as_video() {
        let json = r#"{
            "streams": [
                {"codec_type":"audio","codec_name":"mp3","duration":"30.0","disposition":{}},
                {"codec_type":"video","codec_name":"mjpeg","width":600,"height":600,
                 "duration":"30.0","disposition":{"attached_pic":1}}
            ],
            "format": {"format_name":"mp3","duration":"30.0"}
        }"#;

        let probe = parse_probe_json(json.as_bytes()).expect("probe");
        assert!(probe.has_audio);
        assert!(!probe.has_video);
        assert_eq!(probe.width, None);
        assert_eq!(probe.duration_ms, Some(30_000));
    }

    #[test]
    fn audio_only_has_no_video_fields() {
        let json = r#"{
            "streams": [{"codec_type":"audio","codec_name":"pcm_s16le","duration":"5.0","disposition":{}}],
            "format": {"format_name":"wav"}
        }"#;
        let probe = parse_probe_json(json.as_bytes()).expect("probe");
        assert!(!probe.has_video);
        assert!(probe.has_audio);
        assert_eq!(probe.fps, None);
        assert_eq!(probe.width, None);
    }

    #[test]
    fn files_without_playable_streams_are_rejected() {
        let json = r#"{"streams": [{"codec_type":"data","codec_name":"bin"}], "format": {}}"#;
        let error = parse_probe_json(json.as_bytes()).expect_err("no streams");
        assert!(matches!(error, AppError::Validation(_)));
    }

    #[test]
    fn malformed_metadata_is_rejected() {
        let error = parse_probe_json(b"not json").expect_err("bad json");
        assert!(matches!(error, AppError::Validation(_)));
    }

    #[test]
    fn handles_fractional_and_zero_rates() {
        assert_eq!(parse_rate(Some("25/1")), Some(25.0));
        assert_eq!(parse_rate(Some("24/1")), Some(24.0));
        assert_eq!(parse_rate(Some("0/0")), None);
        assert_eq!(parse_rate(Some("garbage")), None);
        assert_eq!(parse_rate(None), None);
    }
}
