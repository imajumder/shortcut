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

/// ASS style for burned-in captions.
///
/// A plain SRT carries no resolution, so libass lays it out on a 384x288
/// canvas and scales that to the video. FontSize is therefore in "288-pixel"
/// units: 11 is roughly 4% of the frame height, which is a normal caption, and
/// 42 (the old value) rendered at ~280 px on a 1080p video - most of the page.
pub fn force_style() -> &'static str {
    "FontName=Segoe UI,FontSize=11,PrimaryColour=&H00FFFFFF,OutlineColour=&H00000000,\
     BackColour=&H80000000,BorderStyle=1,Outline=0.8,Shadow=0,MarginV=10,Alignment=2"
}

// ============================================================
// Styled captions (ASS)
// ============================================================

/// Accent used for the active word (#8b5cf6 as ASS &HBBGGRR).
const ASS_ACCENT: &str = "&H00F65C8B";

pub fn normalize_preset(raw: &str) -> &'static str {
    match raw {
        "bold-pop" => "bold-pop",
        "karaoke" => "karaoke",
        _ => "clean",
    }
}

pub fn preset_from_style(style_json: &str) -> &'static str {
    let raw = serde_json::from_str::<serde_json::Value>(style_json)
        .ok()
        .and_then(|value| {
            value
                .get("preset")
                .and_then(|preset| preset.as_str())
                .map(str::to_string)
        });
    normalize_preset(raw.as_deref().unwrap_or("clean"))
}

fn ass_time(ms: i64) -> String {
    let ms = ms.max(0);
    let hours = ms / 3_600_000;
    let minutes = (ms % 3_600_000) / 60_000;
    let seconds = (ms % 60_000) / 1_000;
    let centis = (ms % 1_000) / 10;
    format!("{hours}:{minutes:02}:{seconds:02}.{centis:02}")
}

/// ASS is brace-driven; user text must never be read as an override tag.
fn ass_escape(text: &str) -> String {
    text.replace('\\', "/")
        .replace('{', "(")
        .replace('}', ")")
        .replace('\n', " ")
}

/// Remap word timings into the clip's edited timeline (segments concatenated).
pub fn words_for_clip(
    clip_segments: &[(i64, i64)],
    words: &[(i64, i64, String)],
) -> Vec<(i64, i64, String)> {
    let mut out: Vec<(i64, i64, String)> = Vec::new();
    let mut offset = 0i64;

    for (start, end) in clip_segments {
        let length = end - start;
        if length <= 0 {
            continue;
        }
        for (word_start, word_end, text) in words {
            let overlap_start = (*word_start).max(*start);
            let overlap_end = (*word_end).min(*end);
            if overlap_end <= overlap_start {
                continue;
            }
            let normalized = normalize_text(text);
            if normalized.is_empty() {
                continue;
            }
            out.push((
                offset + (overlap_start - start),
                offset + (overlap_end - start),
                normalized,
            ));
        }
        offset += length;
    }

    out.sort_by_key(|(start, end, _)| (*start, *end));
    out
}

/// Group words into short caption lines: at most five words, breaking on a
/// pause or when a line would stay on screen too long.
fn group_words(words: &[(i64, i64, String)]) -> Vec<Vec<usize>> {
    const MAX_WORDS: usize = 5;
    const MAX_GAP_MS: i64 = 800;
    const MAX_LINE_MS: i64 = 5_000;

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();

    for (index, (start, end, _)) in words.iter().enumerate() {
        if let Some(&previous) = current.last() {
            let previous_end = words[previous].1;
            let line_start = words[current[0]].0;
            if current.len() >= MAX_WORDS
                || *start - previous_end > MAX_GAP_MS
                || *end - line_start > MAX_LINE_MS
            {
                groups.push(std::mem::take(&mut current));
            }
        }
        current.push(index);
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

/// Build a complete ASS subtitle file from real word timings.
///
/// `clip_segments` are source ranges in playback order; `words` are the
/// transcript's word timings in source time. The result is styled according to
/// `preset` and sized for the export resolution.
pub fn to_ass(
    clip_segments: &[(i64, i64)],
    words: &[(i64, i64, String)],
    preset: &str,
    width: u32,
    height: u32,
) -> String {
    let preset = normalize_preset(preset);
    let remapped = words_for_clip(clip_segments, words);
    let width = width.max(160);
    let height = height.max(240);
    // Small and low: about 3.8% of the frame height, sitting near the bottom
    // edge with a thin outline instead of a heavy box.
    let font_size = (height / 26).clamp(20, 72);
    let margin = (width / 20).max(20);
    let margin_v = height / 22;
    let outline = (font_size / 18).max(1);

    let mut output = format!(
        "[Script Info]\n\
         ; Styled captions generated by Shortcut\n\
         ScriptType: v4.00+\n\
         PlayResX: {width}\n\
         PlayResY: {height}\n\
         WrapStyle: 2\n\
         ScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Shortcut,Segoe UI,{font_size},&H00FFFFFF,{ASS_ACCENT},&H00000000,&H64000000,1,0,0,0,100,100,0,0,1,{outline},1,2,{margin},{margin},{margin_v},1\n\n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    );

    for group in group_words(&remapped) {
        let line_start = remapped[group[0]].0;
        let line_end = remapped[*group.last().unwrap_or(&group[0])].1;
        let plain = group
            .iter()
            .map(|index| remapped[*index].2.as_str())
            .collect::<Vec<_>>()
            .join(" ");

        match preset {
            "karaoke" => {
                let mut body = String::new();
                for (position, index) in group.iter().enumerate() {
                    let (start, end, text) = &remapped[*index];
                    if position > 0 {
                        let gap = (*start - remapped[group[position - 1]].1).max(0);
                        if gap > 0 {
                            body.push_str(&format!("{{\\k{}}}", gap / 10));
                        }
                    }
                    let centis = ((end - start) as f64 / 10.0).round().max(1.0) as i64;
                    body.push_str(&format!("{{\\k{}}}{} ", centis, ass_escape(text)));
                }
                output.push_str(&format!(
                    "Dialogue: 0,{},{},Shortcut,,0,0,0,,{}\n",
                    ass_time(line_start),
                    ass_time(line_end),
                    body.trim_end()
                ));
            }
            "bold-pop" => {
                for index in &group {
                    let (start, end, _) = &remapped[*index];
                    let body = group
                        .iter()
                        .map(|other| {
                            if other == index {
                                format!(
                                    "{{\\c{ASS_ACCENT}&}}{}{{\\c&H00FFFFFF&}}",
                                    ass_escape(&remapped[*other].2)
                                )
                            } else {
                                ass_escape(&remapped[*other].2)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    output.push_str(&format!(
                        "Dialogue: 0,{},{},Shortcut,,0,0,0,,{}\n",
                        ass_time(*start),
                        ass_time(*end),
                        body
                    ));
                }
            }
            _ => {
                output.push_str(&format!(
                    "Dialogue: 0,{},{},Shortcut,,0,0,0,,{}\n",
                    ass_time(line_start),
                    ass_time(line_end),
                    ass_escape(&plain)
                ));
            }
        }
    }

    output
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

    #[test]
    fn srt_style_is_small_and_low() {
        // libass lays plain SRT out on a 384x288 canvas, so these numbers are
        // scaled to the video: 11 is a normal caption, 42 was most of a page.
        let style = force_style();
        assert!(style.contains("FontSize=11"));
        assert!(style.contains("MarginV=10"));
        assert!(style.contains("Outline=0.8"));
    }

    #[test]
    fn styled_captions_remap_and_escape_words() {
        let clip = [(10_000, 12_000)];
        let words = vec![
            (10_000, 10_400, "Hello".to_string()),
            (10_400, 11_000, "{there}".to_string()),
        ];
        let ass = to_ass(&clip, &words, "karaoke", 1080, 1920);
        assert!(ass.contains("PlayResX: 1080"));
        assert!(ass.contains("PlayResY: 1920"));
        assert!(ass.contains("{\\k40}Hello"));
        assert!(ass.contains("(there)"));
        assert!(!ass.contains("{there}"));
    }

    #[test]
    fn preset_parsing_is_bounded() {
        assert_eq!(normalize_preset("karaoke"), "karaoke");
        assert_eq!(normalize_preset("nonsense"), "clean");
        assert_eq!(preset_from_style("{\"preset\":\"bold-pop\"}"), "bold-pop");
        assert_eq!(preset_from_style("not json"), "clean");
    }

    #[test]
    fn words_outside_the_clip_are_ignored() {
        let remapped = words_for_clip(&[(0, 1_000)], &[(2_000, 3_000, "outside".to_string())]);
        assert!(remapped.is_empty());
    }
}
