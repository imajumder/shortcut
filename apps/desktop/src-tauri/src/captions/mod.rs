//! Caption generation and SRT handling.
//!
//! Captions are derived from the real transcript: each transcript segment that
//! overlaps a clip segment is remapped into the clip's edited timeline (the
//! concatenation of its segments). Nothing is invented when text is missing.

use serde::Serialize;

use crate::error::{AppError, AppResult};

pub const MAX_SRT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_CUES: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

fn normalize_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Remap transcript segments into the clip timeline.
///
/// `clip_segments` are source ranges in playback order; the output timeline
/// places them back to back. A transcript segment that only partly overlaps a
/// clip segment is clamped to the overlap.
pub fn cues_for_clip(
    clip_segments: &[(i64, i64)],
    transcript: &[(i64, i64, String)],
) -> Vec<CaptionCue> {
    let mut cues: Vec<CaptionCue> = Vec::new();
    let mut offset = 0i64;

    for (start, end) in clip_segments {
        let length = end - start;
        if length <= 0 {
            continue;
        }

        for (text_start, text_end, text) in transcript {
            let overlap_start = (*text_start).max(*start);
            let overlap_end = (*text_end).min(*end);
            if overlap_end <= overlap_start {
                continue;
            }

            let normalized = normalize_text(text);
            if normalized.is_empty() {
                continue;
            }

            let cue = CaptionCue {
                start_ms: offset + (overlap_start - start),
                end_ms: offset + (overlap_end - start),
                text: normalized,
            };
            if cue.end_ms > cue.start_ms {
                cues.push(cue);
            }
        }

        offset += length;
    }

    cues.sort_by_key(|cue| (cue.start_ms, cue.end_ms));
    cues.truncate(MAX_CUES);
    cues
}

fn timecode(ms: i64) -> String {
    let ms = ms.max(0);
    let hours = ms / 3_600_000;
    let minutes = (ms % 3_600_000) / 60_000;
    let seconds = (ms % 60_000) / 1_000;
    let millis = ms % 1_000;
    format!("{hours:02}:{minutes:02}:{seconds:02},{millis:03}")
}

pub fn to_srt(cues: &[CaptionCue]) -> String {
    let mut output = String::new();
    for (index, cue) in cues.iter().enumerate() {
        output.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            index + 1,
            timecode(cue.start_ms),
            timecode(cue.end_ms),
            cue.text
        ));
    }
    output
}

fn parse_timecode(raw: &str) -> AppResult<i64> {
    let raw = raw.trim().replace(',', ".");
    let mut parts = raw.split(':');
    let (Some(hours), Some(minutes), Some(seconds)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(AppError::validation(format!(
            "Invalid caption timecode: {raw}"
        )));
    };
    if parts.next().is_some() {
        return Err(AppError::validation(format!(
            "Invalid caption timecode: {raw}"
        )));
    }

    let hours: i64 = hours
        .parse()
        .map_err(|_| AppError::validation(format!("Invalid caption timecode: {raw}")))?;
    let minutes: i64 = minutes
        .parse()
        .map_err(|_| AppError::validation(format!("Invalid caption timecode: {raw}")))?;
    let seconds: f64 = seconds
        .parse()
        .map_err(|_| AppError::validation(format!("Invalid caption timecode: {raw}")))?;

    if hours < 0 || !(0..60).contains(&minutes) || !(0.0..60.0).contains(&seconds) {
        return Err(AppError::validation(format!(
            "Invalid caption timecode: {raw}"
        )));
    }

    Ok(hours * 3_600_000 + minutes * 60_000 + (seconds * 1000.0).round() as i64)
}

/// Parse and validate SRT text. Used before storing user-edited captions so a
/// malformed file is rejected here instead of failing the export later.
pub fn parse_srt(content: &str) -> AppResult<Vec<CaptionCue>> {
    if content.len() > MAX_SRT_BYTES {
        return Err(AppError::validation("The caption file is too large."));
    }

    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();

    for block in normalized.split("\n\n") {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }

        let mut lines = block.lines();
        let first = lines.next().unwrap_or_default().trim();
        let timing = if first.contains("-->") {
            first
        } else {
            lines.next().unwrap_or_default().trim()
        };

        let (start_raw, end_raw) = timing.split_once("-->").ok_or_else(|| {
            AppError::validation(format!("Caption block without a timing line: {first}"))
        })?;
        let start_ms = parse_timecode(start_raw)?;
        let end_ms = parse_timecode(end_raw)?;
        if end_ms <= start_ms {
            return Err(AppError::validation(
                "A caption ends before or when it starts.",
            ));
        }

        let text = normalize_text(&lines.collect::<Vec<_>>().join(" "));
        if text.is_empty() {
            return Err(AppError::validation("A caption has no text."));
        }

        cues.push(CaptionCue {
            start_ms,
            end_ms,
            text,
        });
        if cues.len() > MAX_CUES {
            return Err(AppError::validation("The caption file has too many cues."));
        }
    }

    if cues.is_empty() {
        return Err(AppError::validation("The caption file contains no cues."));
    }

    Ok(cues)
}

/// ASS style for burned-in captions. Kept short and readable at 1080p class.
pub fn force_style() -> &'static str {
    "FontName=Segoe UI,FontSize=42,PrimaryColour=&H00FFFFFF,OutlineColour=&H00000000,\
     BackColour=&H80000000,BorderStyle=1,Outline=2,Shadow=0,MarginV=60,Alignment=2"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_transcript_into_the_edited_timeline() {
        // Clip plays 10-12 s and then 20-23 s.
        let clip = [(10_000, 12_000), (20_000, 23_000)];
        let transcript = vec![
            (9_000, 10_500, " before and into".to_string()),
            (11_500, 12_500, " crossing the cut".to_string()),
            (20_500, 21_000, " second segment".to_string()),
            (30_000, 31_000, " outside".to_string()),
        ];

        let cues = cues_for_clip(&clip, &transcript);

        assert_eq!(
            cues,
            vec![
                CaptionCue {
                    start_ms: 0,
                    end_ms: 500,
                    text: "before and into".to_string()
                },
                CaptionCue {
                    start_ms: 1_500,
                    end_ms: 2_000,
                    text: "crossing the cut".to_string()
                },
                CaptionCue {
                    start_ms: 2_500,
                    end_ms: 3_000,
                    text: "second segment".to_string()
                },
            ]
        );
    }

    #[test]
    fn ignores_empty_and_invalid_ranges() {
        let cues = cues_for_clip(
            &[(0, 1_000), (5_000, 5_000)],
            &[
                (0, 500, "   ".to_string()),
                (500, 500, "zero length".to_string()),
                (200, 800, "kept".to_string()),
            ],
        );
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "kept");
    }

    #[test]
    fn formats_and_parses_srt_round_trip() {
        let cues = vec![
            CaptionCue {
                start_ms: 0,
                end_ms: 1_500,
                text: "Hello".to_string(),
            },
            CaptionCue {
                start_ms: 3_723_456,
                end_ms: 3_725_000,
                text: "One hour later".to_string(),
            },
        ];

        let srt = to_srt(&cues);
        assert!(srt.starts_with("1\n00:00:00,000 --> 00:00:01,500\nHello\n\n"));
        assert!(srt.contains("2\n01:02:03,456 --> 01:02:05,000\nOne hour later\n\n"));
        assert_eq!(parse_srt(&srt).expect("parse"), cues);
    }

    #[test]
    fn accepts_crlf_and_dot_milliseconds() {
        let srt = "1\r\n00:00:01.250 --> 00:00:02.500\r\nLine one\r\nline two\r\n\r\n";
        let cues = parse_srt(srt).expect("parse");
        assert_eq!(cues[0].start_ms, 1_250);
        assert_eq!(cues[0].end_ms, 2_500);
        assert_eq!(cues[0].text, "Line one line two");
    }

    #[test]
    fn rejects_malformed_srt() {
        assert!(parse_srt("").is_err());
        assert!(parse_srt("no timing here").is_err());
        assert!(parse_srt("1\n00:00:02,000 --> 00:00:01,000\nbackwards\n").is_err());
        assert!(parse_srt("1\n00:00:01,000 --> 00:00:02,000\n\n").is_err());
        assert!(parse_srt("1\n99:00:01,000 --> 00:00:02,000\ntext\n").is_err());
    }

    #[test]
    fn style_is_quoted_safely() {
        let style = force_style();
        assert!(style.contains("FontName=Segoe UI"));
        assert!(!style.contains('\''));
        assert!(!style.contains(':'));
    }
}
