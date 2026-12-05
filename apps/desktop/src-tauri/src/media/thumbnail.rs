use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::Duration;

use uuid::Uuid;

use crate::error::{AppError, AppResult};

use super::tools::{run_captured, ToolPaths};

const THUMBNAIL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_SEEK_MS: i64 = 10_000;

/// Pick a representative frame: 10% in, capped at 10 seconds so a two-hour
/// recording does not pay for a long seek.
pub fn thumbnail_seek_ms(duration_ms: Option<i64>) -> i64 {
    let Some(duration) = duration_ms.filter(|value| *value > 0) else {
        return 0;
    };
    (duration / 10).min(MAX_SEEK_MS)
}

/// Extract one JPEG frame. The JPEG is written to a unique temporary file and
/// renamed into place, so a crash can never leave a half-written thumbnail that
/// the UI would try to display.
pub fn generate(
    tools: &ToolPaths,
    source: &Path,
    output: &Path,
    duration_ms: Option<i64>,
) -> AppResult<()> {
    let parent = output
        .parent()
        .ok_or_else(|| AppError::internal("Thumbnail path has no parent directory."))?;
    fs::create_dir_all(parent)?;

    let seek_ms = thumbnail_seek_ms(duration_ms);
    let seek = format!("{}.{:03}", seek_ms / 1000, seek_ms % 1000);
    let temp = parent.join(format!(".clipforge-thumb-{}.jpg", Uuid::new_v4()));

    let args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-ss".into(),
        seek.into(),
        "-i".into(),
        source.as_os_str().to_os_string(),
        "-frames:v".into(),
        "1".into(),
        "-an".into(),
        "-vf".into(),
        "scale=480:-2".into(),
        "-q:v".into(),
        "4".into(),
        "-f".into(),
        "image2".into(),
        "-y".into(),
        temp.as_os_str().to_os_string(),
    ];

    let result = (|| -> AppResult<()> {
        let output_result = run_captured(&tools.ffmpeg, &args, THUMBNAIL_TIMEOUT)?;
        if !output_result.success {
            let detail = output_result.stderr_text();
            let preview: String = detail.chars().take(400).collect();
            return Err(AppError::validation(format!(
                "A thumbnail could not be generated from this video.{}",
                if preview.is_empty() {
                    String::new()
                } else {
                    format!(" FFmpeg reported: {preview}")
                }
            )));
        }

        let size = fs::metadata(&temp)?.len();
        if size == 0 {
            return Err(AppError::internal(
                "FFmpeg reported success but produced an empty thumbnail.",
            ));
        }

        if output.exists() {
            fs::remove_file(output)?;
        }
        fs::rename(&temp, output)?;
        Ok(())
    })();

    if result.is_err() && temp.exists() {
        let _ = fs::remove_file(&temp);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeks_ten_percent_but_never_more_than_ten_seconds() {
        assert_eq!(thumbnail_seek_ms(None), 0);
        assert_eq!(thumbnail_seek_ms(Some(0)), 0);
        assert_eq!(thumbnail_seek_ms(Some(500)), 50);
        assert_eq!(thumbnail_seek_ms(Some(60_000)), 6_000);
        assert_eq!(thumbnail_seek_ms(Some(600_000)), MAX_SEEK_MS);
    }
}
