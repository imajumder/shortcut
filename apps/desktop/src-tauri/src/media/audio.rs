use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::Duration;

use uuid::Uuid;

use crate::error::{AppError, AppResult};

use super::tools::{run_captured, ToolPaths};

/// Peak envelope of a canonical mono 16-bit PCM WAV, normalised to 0..1.
///
/// This is the data behind the editor's waveform. It reads the WAV FFmpeg
/// already produced for transcription - nothing is decoded twice.
pub fn waveform_peaks(path: &Path, buckets: usize) -> AppResult<Vec<f32>> {
    let buckets = buckets.clamp(8, 8_000);
    let bytes = fs::read(path)?;

    // Walk the RIFF chunks until the sample data.
    let mut offset = 12usize; // "RIFF" <size> "WAVE"
    let mut data: Option<&[u8]> = None;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let body_start = offset + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        if id == b"data" {
            data = Some(&bytes[body_start..body_end]);
            break;
        }
        offset = body_start + size + (size % 2);
    }

    let data = data.ok_or_else(|| {
        AppError::validation("The extracted audio is not a readable WAV file.")
    })?;
    let sample_count = data.len() / 2;
    if sample_count == 0 {
        return Ok(vec![0.0; buckets]);
    }

    // One streaming pass: a three-hour recording must not become a huge Vec.
    let per_bucket = sample_count.div_ceil(buckets).max(1);
    let mut peaks: Vec<f32> = Vec::with_capacity(buckets);
    for chunk in data.chunks(per_bucket * 2) {
        let mut peak = 0.0f32;
        for pair in chunk.chunks_exact(2) {
            let sample = i16::from_le_bytes([pair[0], pair[1]]);
            peak = peak.max(sample.unsigned_abs() as f32 / 32_768.0);
        }
        peaks.push(peak);
    }
    peaks.resize(buckets, 0.0);

    let max = peaks.iter().copied().fold(0.0f32, f32::max);
    if max > 0.0 {
        for peak in &mut peaks {
            *peak = (*peak / max).min(1.0);
        }
    }
    Ok(peaks)
}

/// Extract a canonical mono 16 kHz 16-bit PCM WAV for speech recognition.
/// The temporary file is renamed into place so a cancelled or failed run never
/// leaves a half-written WAV that the engine would try to transcribe.
pub fn extract_mono_wav(
    tools: &ToolPaths,
    source: &Path,
    output: &Path,
    timeout: Duration,
) -> AppResult<()> {
    let parent = output
        .parent()
        .ok_or_else(|| AppError::internal("The audio output path has no parent directory."))?;
    fs::create_dir_all(parent)?;

    let temp = parent.join(format!(".clipforge-audio-{}.wav", Uuid::new_v4()));
    let args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-i".into(),
        source.as_os_str().to_os_string(),
        "-vn".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        "16000".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        "-y".into(),
        temp.as_os_str().to_os_string(),
    ];

    let result = (|| -> AppResult<()> {
        let output_result = run_captured(&tools.ffmpeg, &args, timeout)?;
        if !output_result.success {
            let detail = output_result.stderr_text();
            let preview: String = detail.chars().take(400).collect();
            return Err(AppError::validation(format!(
                "Audio could not be extracted from this file. It may have no audio track.{}",
                if preview.is_empty() {
                    String::new()
                } else {
                    format!(" FFmpeg reported: {preview}")
                }
            )));
        }

        if fs::metadata(&temp)?.len() == 0 {
            return Err(AppError::internal(
                "FFmpeg reported success but produced an empty audio file.",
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

/// Timeout for audio extraction: generous for long recordings but still a hard
/// bound, based on the known media duration when available.
pub fn extraction_timeout(duration_ms: Option<i64>) -> Duration {
    let seconds = duration_ms.unwrap_or(0).max(0) / 1000;
    Duration::from_secs((seconds.saturating_mul(2) + 180).min(6 * 60 * 60) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_video(tools: &ToolPaths, path: &Path) {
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
            path.as_os_str().to_os_string(),
        ];
        let output = run_captured(&tools.ffmpeg, &args, Duration::from_secs(60)).expect("ffmpeg");
        assert!(
            output.success,
            "sample generation failed: {}",
            output.stderr_text()
        );
    }

    fn read_wav_format(path: &Path) -> (u16, u32, u16) {
        let bytes = fs::read(path).expect("wav");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        let channels = u16::from_le_bytes([bytes[22], bytes[23]]);
        let rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
        let bits = u16::from_le_bytes([bytes[34], bytes[35]]);
        (channels, rate, bits)
    }

    #[test]
    fn extracts_canonical_speech_audio_from_video() {
        let Ok(tools) = ToolPaths::discover() else {
            eprintln!("skipping: FFmpeg is not installed");
            return;
        };
        let temp = tempfile::tempdir().expect("tempdir");
        let video = temp.path().join("sample.mp4");
        sample_video(&tools, &video);

        let wav = temp.path().join("audio").join("sample.wav");
        extract_mono_wav(&tools, &video, &wav, Duration::from_secs(60)).expect("extract");

        assert_eq!(read_wav_format(&wav), (1, 16_000, 16));
        assert!(fs::metadata(&wav).expect("metadata").len() > 1000);

        // No temporary files are left behind.
        let leftovers: Vec<_> = fs::read_dir(wav.parent().expect("parent"))
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".clipforge-audio")
            })
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn waveform_peaks_are_normalised_and_bounded() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("tone.wav");
        let samples: Vec<i16> = (0..1_600)
            .map(|index| if index % 2 == 0 { 16_384 } else { -8_192 })
            .collect();

        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((36 + samples.len() * 2) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&32_000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&((samples.len() * 2) as u32).to_le_bytes());
        for sample in &samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        fs::write(&path, &bytes).expect("write wav");

        let peaks = waveform_peaks(&path, 8).expect("peaks");
        assert_eq!(peaks.len(), 8);
        assert!(peaks.iter().all(|peak| (0.0..=1.0).contains(peak)));
        assert!((peaks.iter().copied().fold(0.0f32, f32::max) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn extraction_timeout_scales_with_duration() {
        assert_eq!(extraction_timeout(None), Duration::from_secs(180));
        assert_eq!(extraction_timeout(Some(60_000)), Duration::from_secs(300));
        assert_eq!(
            extraction_timeout(Some(10 * 60 * 60 * 1000)),
            Duration::from_secs(6 * 60 * 60)
        );
    }
}
