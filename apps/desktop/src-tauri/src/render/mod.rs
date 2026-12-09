//! Clip rendering.
//!
//! A clip is rendered with one FFmpeg process: each segment is trimmed, the
//! segments are concatenated, and the result is cropped to the clip's aspect
//! ratio before being encoded. Progress comes from FFmpeg's `-progress pipe:1`
//! output measured against the clip's real duration, and cancellation kills the
//! child process.
//!
//! The output is written to a temporary file and renamed only after FFmpeg
//! exits successfully, so a failed or cancelled export never leaves a
//! playable-looking partial file.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::database::clips::ClipDetail;
use crate::database::exports::{
    self as export_store, ExportRecord, STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED,
    STATUS_RUNNING,
};
use crate::database::{media::MediaRecord, Database};
use crate::error::{AppError, AppResult};
use crate::filesystem;
use crate::media::tools::{run_captured, ToolPaths};
use crate::time::now_rfc3339;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const UPDATED_EVENT: &str = "export://updated";
pub const PRESET: &str = "mp4-h264-aac";
const VIDEO_BITRATE: &str = "8M";
const AUDIO_BITRATE: &str = "192k";
const MAX_STDERR_LINES: usize = 40;

struct RunningExport {
    child: Mutex<Child>,
    cancelled: AtomicBool,
}

/// Owns every in-flight FFmpeg render. Commands talk to it through the managed
/// app state; progress is written to SQLite before the UI is notified.
pub struct ExportManager {
    app: AppHandle,
    db: Database,
    running: Mutex<HashMap<String, Arc<RunningExport>>>,
    /// Notified after an export reaches a terminal state (used by the pipeline).
    terminal_hook: Mutex<Option<ExportTerminalHook>>,
}

/// Called with the persisted export record after it finishes.
pub type ExportTerminalHook = Arc<dyn Fn(&ExportRecord) + Send + Sync>;

impl ExportManager {
    pub fn new(app: AppHandle, db: Database) -> Arc<Self> {
        Arc::new(Self {
            app,
            db,
            running: Mutex::new(HashMap::new()),
            terminal_hook: Mutex::new(None),
        })
    }

    /// Install the terminal listener. Called once during setup.
    pub fn set_terminal_hook(&self, hook: ExportTerminalHook) {
        *self
            .terminal_hook
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(hook);
    }

    /// Mark exports interrupted by the previous session as failed.
    pub fn recover_interrupted(&self) -> AppResult<usize> {
        let now = now_rfc3339();
        self.db
            .with_connection(|connection| export_store::recover_interrupted(connection, &now))
    }

    pub fn list(&self, project_id: &str) -> AppResult<Vec<ExportRecord>> {
        self.db
            .with_connection(|connection| export_store::list_by_project(connection, project_id))
    }

    pub fn start(self: &Arc<Self>, clip_id: &str) -> AppResult<ExportRecord> {
        let clip = self
            .db
            .with_connection(|connection| crate::database::clips::require(connection, clip_id))?;
        let media_id = clip.summary.media_id.clone().ok_or_else(|| {
            AppError::validation("This clip is not linked to a media file any more.")
        })?;
        let media = self
            .db
            .with_connection(|connection| crate::database::media::require(connection, &media_id))?;
        let source = PathBuf::from(&media.path);
        if !source.is_file() {
            return Err(AppError::not_found(
                "The source media file is missing. Re-import it before exporting.",
            ));
        }

        let project_directory = self.db.with_connection(|connection| {
            crate::database::projects::directory(connection, &clip.summary.project_id)
        })?;
        let exports_dir = PathBuf::from(project_directory).join("exports");
        std::fs::create_dir_all(&exports_dir)?;

        let tools = ToolPaths::resolve(&self.app)?;
        if !has_h264_encoder(&tools) {
            return Err(AppError::validation(
                "H.264 encoding is unavailable on this machine, so this clip cannot be exported yet.",
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let stamp = now
            .replace(['-', ':', '.'], "")
            .get(0..15)
            .unwrap_or("export")
            .to_string();
        let file_name = format!(
            "{}-{stamp}-{}.mp4",
            filesystem::sanitize_folder_name(&clip.summary.name),
            &id[..8]
        );
        let output = exports_dir.join(file_name);
        let temp = exports_dir.join(format!(".{id}.part.mp4"));

        let record = ExportRecord {
            id: id.clone(),
            project_id: clip.summary.project_id.clone(),
            clip_id: clip_id.to_string(),
            preset: PRESET.to_string(),
            output_path: None,
            status: STATUS_RUNNING.to_string(),
            progress: 0.0,
            error_message: None,
            created_at: now.clone(),
            updated_at: now,
            completed_at: None,
        };
        self.db
            .with_connection(|connection| export_store::insert(connection, &record))?;
        self.emit(&record);

        let total_ms = clip.summary.total_duration_ms.max(1);

        // Burn in captions if the clip has them. The subtitle file is written
        // next to the output and FFmpeg runs with that directory as its working
        // directory, so the filter never has to escape a Windows path.
        // A styled preset with real word timings becomes an ASS file; anything
        // else keeps the editable SRT.
        let caption_file = match self.db.with_connection(|connection| {
            crate::database::subtitles::get_by_clip(connection, clip_id)
        })? {
            Some(record) => {
                let preset = crate::captions::preset_from_style(&record.style_json);
                let words: Vec<(i64, i64, String)> = if preset == "clean" {
                    Vec::new()
                } else {
                    self.db.with_connection(|connection| {
                        let transcript =
                            crate::database::transcripts::get_by_media(connection, &media_id)?;
                        Ok(transcript
                            .map(|transcript| {
                                transcript
                                    .segments
                                    .iter()
                                    .flat_map(|segment| {
                                        segment.words.iter().map(|word| {
                                            (word.start_ms, word.end_ms, word.text.clone())
                                        })
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default())
                    })?
                };

                if preset != "clean" && !words.is_empty() {
                    let (target_w, target_h) = target_size(&clip.summary.aspect_ratio);
                    let ranges: Vec<(i64, i64)> = clip
                        .segments
                        .iter()
                        .map(|segment| (segment.start_ms, segment.end_ms))
                        .collect();
                    let ass = crate::captions::to_ass(
                        &ranges, &words, preset, target_w, target_h,
                    );
                    let path = exports_dir.join(format!(".{id}.ass"));
                    crate::filesystem::atomic_write(&path, ass.as_bytes())?;
                    Some(path)
                } else {
                    let path = exports_dir.join(format!(".{id}.srt"));
                    crate::filesystem::atomic_write(&path, record.content.as_bytes())?;
                    Some(path)
                }
            }
            None => None,
        };
        let caption_name = caption_file
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str());

        // A stored reframe plan becomes a keyframe path on the clip timeline:
        // segment offsets are known here, so the crop can follow the subject
        // continuously instead of jumping between per-segment averages.
        let smart_path: Vec<(f64, f64)> = if clip.summary.crop_mode == "smart" {
            self.db
                .with_connection(|connection| {
                    crate::database::clips::crop_plan(connection, clip_id)
                })
                .ok()
                .map(|plan| {
                    let planned = plan
                        .get("segments")
                        .and_then(|segments| segments.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let mut path: Vec<(f64, f64)> = Vec::new();
                    let mut offset_ms = 0i64;
                    for segment in &clip.segments {
                        let length = (segment.end_ms - segment.start_ms).max(0);
                        let matching = planned.iter().find(|item| {
                            item.get("startMs").and_then(|value| value.as_i64())
                                == Some(segment.start_ms)
                                && item.get("endMs").and_then(|value| value.as_i64())
                                    == Some(segment.end_ms)
                        });
                        if let Some(item) = matching {
                            if let Some(samples) = item.get("path").and_then(|path| path.as_array())
                            {
                                for sample in samples {
                                    let time = sample
                                        .get("tMs")
                                        .and_then(|value| value.as_i64())
                                        .unwrap_or(segment.start_ms);
                                    let center = sample
                                        .get("centerX")
                                        .and_then(|value| value.as_f64())
                                        .unwrap_or(0.5)
                                        .clamp(0.0, 1.0);
                                    let timeline_ms =
                                        offset_ms + (time - segment.start_ms).max(0);
                                    path.push((timeline_ms as f64 / 1000.0, center));
                                }
                            }
                        }
                        offset_ms += length;
                    }
                    path.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                    path.dedup_by(|a, b| (a.0 - b.0).abs() < 0.001);
                    path
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let args = build_args(
            &clip,
            &media,
            &source,
            &temp,
            caption_name,
            if smart_path.is_empty() {
                None
            } else {
                Some(smart_path.as_slice())
            },
        );

        let mut command = Command::new(&tools.ffmpeg);
        command
            .args(&args)
            .current_dir(&exports_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);

        let mut child = command.spawn().map_err(|error| {
            let message = format!("Could not start FFmpeg: {error}");
            let _ = self.db.with_connection(|connection| {
                export_store::finish(
                    connection,
                    &id,
                    STATUS_FAILED,
                    None,
                    Some(&message),
                    &now_rfc3339(),
                )
            });
            self.emit_by_id(&id);
            AppError::internal(message)
        })?;

        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            self.fail_export(&id, "FFmpeg did not expose its progress output.");
            return Err(AppError::internal(
                "FFmpeg did not expose its progress output.",
            ));
        };
        let Some(stderr) = child.stderr.take() else {
            let _ = child.kill();
            self.fail_export(&id, "FFmpeg did not expose its error output.");
            return Err(AppError::internal(
                "FFmpeg did not expose its error output.",
            ));
        };

        let running = Arc::new(RunningExport {
            child: Mutex::new(child),
            cancelled: AtomicBool::new(false),
        });
        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id.clone(), Arc::clone(&running));

        let manager = Arc::clone(self);
        let worker_id = id.clone();
        let worker_temp = temp.clone();
        let worker_captions = caption_file.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("clipforge-export-{}", &id[..8]))
            .spawn(move || {
                manager.run(
                    worker_id,
                    running,
                    stdout,
                    stderr,
                    worker_temp,
                    output,
                    worker_captions,
                    total_ms,
                );
            });

        if let Err(error) = spawned {
            // The child was started but nothing will ever read it: kill it and
            // close the row instead of leaving a running process behind.
            if let Some(running) = self
                .running
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&id)
            {
                if let Ok(mut child) = running.child.lock() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            let _ = std::fs::remove_file(&temp);
            if let Some(captions) = &caption_file {
                let _ = std::fs::remove_file(captions);
            }
            let message = format!("Could not start the export worker: {error}");
            self.fail_export(&id, &message);
            return Err(AppError::internal(message));
        }

        self.db
            .with_connection(|connection| export_store::require(connection, &id))
    }

    fn fail_export(&self, export_id: &str, message: &str) {
        let now = now_rfc3339();
        let _ = self.db.with_connection(|connection| {
            export_store::finish(
                connection,
                export_id,
                STATUS_FAILED,
                None,
                Some(message),
                &now,
            )
        });
        self.emit_by_id(export_id);
    }

    pub fn cancel(&self, export_id: &str) -> AppResult<ExportRecord> {
        let record = self
            .db
            .with_connection(|connection| export_store::require(connection, export_id))?;
        if record.status != STATUS_RUNNING {
            return Ok(record);
        }

        if let Some(running) = self
            .running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(export_id)
            .cloned()
        {
            running.cancelled.store(true, Ordering::SeqCst);
            if let Ok(mut child) = running.child.lock() {
                let _ = child.kill();
            }
        }

        // Mark it immediately so the UI responds even before the worker notices.
        let now = now_rfc3339();
        self.db.with_connection(|connection| {
            export_store::finish(connection, export_id, STATUS_CANCELLED, None, None, &now)
        })?;
        self.emit_by_id(export_id);

        self.db
            .with_connection(|connection| export_store::require(connection, export_id))
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        self: Arc<Self>,
        export_id: String,
        running: Arc<RunningExport>,
        stdout: std::process::ChildStdout,
        stderr: std::process::ChildStderr,
        temp: PathBuf,
        output: PathBuf,
        caption_file: Option<PathBuf>,
        total_ms: i64,
    ) {
        let errors: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        let stderr_errors = Arc::clone(&errors);
        let stderr_thread = std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if line.trim().is_empty() {
                    continue;
                }
                let mut tail = stderr_errors
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if tail.len() == MAX_STDERR_LINES {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
        });

        let mut last_progress = -1.0f64;
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            let Some(value) = line.strip_prefix("out_time_us=") else {
                continue;
            };
            let Ok(microseconds) = value.trim().parse::<i64>() else {
                continue;
            };
            if microseconds < 0 {
                continue;
            }
            let progress = (microseconds as f64 / 1000.0 / total_ms as f64).clamp(0.0, 0.99);
            if (progress - last_progress >= 0.01
                || last_emit.elapsed() >= Duration::from_millis(500))
                && progress > last_progress
            {
                last_progress = progress;
                last_emit = Instant::now();
                let now = now_rfc3339();
                if let Err(error) = self.db.with_connection(|connection| {
                    export_store::update_progress(connection, &export_id, progress, &now)
                }) {
                    log::warn!("Could not store export progress: {error}");
                }
                self.emit_by_id(&export_id);
            }
        }

        let _ = stderr_thread.join();
        let status = running
            .child
            .lock()
            .map_err(|_| ())
            .and_then(|mut child| child.wait().map_err(|_| ()))
            .ok();

        let cancelled = running.cancelled.load(Ordering::SeqCst);
        let now = now_rfc3339();

        if cancelled {
            let _ = std::fs::remove_file(&temp);
            // The row was already finished by `cancel`; this is a no-op guard.
            let _ = self.db.with_connection(|connection| {
                export_store::finish(connection, &export_id, STATUS_CANCELLED, None, None, &now)
            });
        } else if status.map(|status| status.success()).unwrap_or(false) {
            let renamed = std::fs::rename(&temp, &output);
            match renamed {
                Ok(()) => {
                    let output_text = output.to_string_lossy().into_owned();
                    let _ = self.db.with_connection(|connection| {
                        export_store::finish(
                            connection,
                            &export_id,
                            STATUS_COMPLETED,
                            Some(&output_text),
                            None,
                            &now,
                        )
                    });
                }
                Err(error) => {
                    let _ = std::fs::remove_file(&temp);
                    let message = format!("The rendered file could not be saved: {error}");
                    let _ = self.db.with_connection(|connection| {
                        export_store::finish(
                            connection,
                            &export_id,
                            STATUS_FAILED,
                            None,
                            Some(&message),
                            &now,
                        )
                    });
                }
            }
        } else {
            let _ = std::fs::remove_file(&temp);
            let tail = errors
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let message = if tail.is_empty() {
                "FFmpeg failed without an error message.".to_string()
            } else {
                tail.chars().take(1_500).collect()
            };
            let _ = self.db.with_connection(|connection| {
                export_store::finish(
                    connection,
                    &export_id,
                    STATUS_FAILED,
                    None,
                    Some(&message),
                    &now,
                )
            });
        }

        // The SRT is a temporary rendering input, never a user artifact.
        if let Some(captions) = &caption_file {
            let _ = std::fs::remove_file(captions);
        }

        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&export_id);
        let record = self.emit_by_id(&export_id);
        let hook = self
            .terminal_hook
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let (Some(hook), Some(record)) = (hook, record) {
            hook(&record);
        }
    }

    fn emit_by_id(&self, export_id: &str) -> Option<ExportRecord> {
        match self
            .db
            .with_connection(|connection| export_store::get(connection, export_id))
        {
            Ok(Some(record)) => {
                self.emit(&record);
                Some(record)
            }
            Ok(None) => None,
            Err(error) => {
                log::warn!("Could not read export {export_id}: {error}");
                None
            }
        }
    }

    fn emit(&self, record: &ExportRecord) {
        if let Err(error) = self.app.emit(UPDATED_EVENT, record) {
            log::warn!("Could not emit export update: {error}");
        }
    }
}

/// The pinned FFmpeg build must actually provide the encoder we plan to use.
fn has_h264_encoder(tools: &ToolPaths) -> bool {
    run_captured(
        &tools.ffmpeg,
        &[OsString::from("-hide_banner"), OsString::from("-encoders")],
        Duration::from_secs(20),
    )
    .map(|output| output.success && output.stdout_text().contains("h264_mf"))
    .unwrap_or(false)
}

/// Output dimensions for each offered aspect ratio.
pub fn target_size(aspect: &str) -> (u32, u32) {
    match aspect {
        "9:16" => (1080, 1920),
        "4:5" => (1080, 1350),
        "1:1" => (1080, 1080),
        "16:9" => (1920, 1080),
        _ => (1080, 1920),
    }
}

/// Crop the source to the target aspect, anchored by the clip's crop mode.
/// `top`/`bottom` matter when cropping vertically; `left`/`right` when cropping
/// horizontally; `center` always keeps the middle.
/// Convenience form for tests and callers with no subject center.
#[cfg(test)]
pub fn crop_filter(
    source_w: u32,
    source_h: u32,
    target_w: u32,
    target_h: u32,
    anchor: &str,
) -> String {
    crop_filter_centered(source_w, source_h, target_w, target_h, anchor, None)
}

/// Same crop, but `smart` can follow a detected subject center (0..1). A
/// missing or invalid center falls back to the middle - never a guess.
/// The largest window of the target aspect that fits in the source.
fn crop_dimensions(source_w: u32, source_h: u32, target_w: u32, target_h: u32) -> (u32, u32) {
    let target_ratio = target_w as f64 / target_h as f64;
    let source_ratio = source_w as f64 / source_h as f64;

    let (crop_w_f, crop_h_f) = if source_ratio > target_ratio {
        (source_h as f64 * target_ratio, source_h as f64)
    } else {
        (source_w as f64, source_w as f64 / target_ratio)
    };
    // H.264 needs even dimensions.
    (
        (crop_w_f.round() as u32).clamp(2, source_w) & !1,
        (crop_h_f.round() as u32).clamp(2, source_h) & !1,
    )
}

/// A crop whose horizontal position follows a subject path over time.
///
/// The path is (seconds, center 0..1). The expression is a piecewise linear
/// curve: `x0 + Σ Δx · clip((t − tᵢ)/(tᵢ₊₁ − tᵢ), 0, 1)`, which FFmpeg
/// evaluates per frame. It is single-quoted so the filter parser leaves the
/// commas inside `clip()` alone.
pub fn crop_filter_tracked(
    source_w: u32,
    source_h: u32,
    target_w: u32,
    target_h: u32,
    path: &[(f64, f64)],
) -> String {
    let (crop_w, crop_h) = crop_dimensions(source_w, source_h, target_w, target_h);
    let y = (source_h.saturating_sub(crop_h)) / 2;
    let max_x = source_w.saturating_sub(crop_w) as f64;

    let points: Vec<(f64, f64)> = path
        .iter()
        .filter(|(time, center)| time.is_finite() && *time >= 0.0 && center.is_finite())
        .map(|(time, center)| {
            (
                *time,
                (center.clamp(0.0, 1.0) * source_w as f64 - crop_w as f64 / 2.0)
                    .clamp(0.0, max_x),
            )
        })
        .collect();
    if points.len() < 2 {
        return format!(
            "crop={crop_w}:{crop_h}:{}:{y}",
            (source_w.saturating_sub(crop_w)) / 2
        );
    }

    let mut expression = format!("{:.2}", points[0].1);
    for pair in points.windows(2) {
        let (t0, x0) = pair[0];
        let (t1, x1) = pair[1];
        let span = t1 - t0;
        let delta = x1 - x0;
        if span <= 0.001 || delta.abs() < 0.05 {
            continue;
        }
        expression.push_str(&format!(
            "+({delta:.2})*clip((t-{t0:.3})/{span:.3},0,1)"
        ));
    }
    format!("crop={crop_w}:{crop_h}:'{expression}':{y}")
}

pub fn crop_filter_centered(
    source_w: u32,
    source_h: u32,
    target_w: u32,
    target_h: u32,
    anchor: &str,
    center: Option<f64>,
) -> String {
    let (crop_w, crop_h) = crop_dimensions(source_w, source_h, target_w, target_h);

    let x = match anchor {
        "left" => 0,
        "right" => source_w.saturating_sub(crop_w),
        "smart" => match center {
            Some(center) if center.is_finite() => {
                let max_x = source_w.saturating_sub(crop_w) as f64;
                ((center.clamp(0.0, 1.0) * source_w as f64) - crop_w as f64 / 2.0)
                    .round()
                    .clamp(0.0, max_x) as u32
            }
            _ => (source_w.saturating_sub(crop_w)) / 2,
        },
        _ => (source_w.saturating_sub(crop_w)) / 2,
    };
    let y = match anchor {
        "top" => 0,
        "bottom" => source_h.saturating_sub(crop_h),
        _ => (source_h.saturating_sub(crop_h)) / 2,
    };

    format!("crop={crop_w}:{crop_h}:{x}:{y}")
}

/// Full FFmpeg argument vector. Re-encoding is required because segments are
/// trimmed and concatenated, and because the output is cropped and rescaled.
/// `captions` is the file name of an SRT in the process working directory.
pub fn build_args(
    clip: &ClipDetail,
    media: &MediaRecord,
    source: &Path,
    temp_output: &Path,
    captions: Option<&str>,
    // Subject path on the clip timeline as (seconds, center 0..1).
    smart_path: Option<&[(f64, f64)]>,
) -> Vec<OsString> {
    let has_audio = media.audio_codec.is_some();
    let segments = &clip.segments;
    let mut filters: Vec<String> = Vec::new();
    let mut concat_inputs = String::new();

    for (index, segment) in segments.iter().enumerate() {
        let start = segment.start_ms as f64 / 1000.0;
        let end = segment.end_ms as f64 / 1000.0;
        filters.push(format!(
            "[0:v]trim=start={start:.3}:end={end:.3},setpts=PTS-STARTPTS[v{index}]"
        ));
        concat_inputs.push_str(&format!("[v{index}]"));
        if has_audio {
            filters.push(format!(
                "[0:a]atrim=start={start:.3}:end={end:.3},asetpts=PTS-STARTPTS[a{index}]"
            ));
            concat_inputs.push_str(&format!("[a{index}]"));
        }
    }

    let (video_label, audio_label) = if segments.len() > 1 {
        if has_audio {
            filters.push(format!(
                "{concat_inputs}concat=n={}:v=1:a=1[vc][ac]",
                segments.len()
            ));
            ("vc", Some("ac"))
        } else {
            filters.push(format!(
                "{concat_inputs}concat=n={}:v=1:a=0[vc]",
                segments.len()
            ));
            ("vc", None)
        }
    } else if has_audio {
        ("v0", Some("a0"))
    } else {
        ("v0", None)
    };

    let (target_w, target_h) = target_size(&clip.summary.aspect_ratio);
    let caption_filter = captions
        .map(|name| {
            // ASS files carry their own style; forcing one would override it.
            if name.to_ascii_lowercase().ends_with(".ass") {
                format!(",subtitles={name}")
            } else {
                format!(
                    ",subtitles={name}:force_style='{}'",
                    crate::captions::force_style()
                )
            }
        })
        .unwrap_or_default();
    let visual = match (media.width, media.height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => {
            match clip.summary.crop_mode.as_str() {
                // Keep the entire frame, letterboxed.
                "fit" => format!(
                    "[{video_label}]scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,\
                     pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1{caption_filter}[vout]"
                ),
                // Keep the entire frame over a blurred, filled background - the
                // standard vertical-video look, with nothing cropped away.
                // The background is blurred at 1/8 scale and scaled back up:
                // visually identical and far cheaper than a large-radius blur
                // at full resolution. gblur, not boxblur: the pinned LGPL build
                // does not compile boxblur in, and `gblur=sigma=12` on the
                // 1/8-scale copy is an equivalent, verified-working blur.
                "blur" => format!(
                    "[{video_label}]split=2[bgsrc][fgsrc];\
                     [bgsrc]scale={target_w}:{target_h}:force_original_aspect_ratio=increase,\
                     crop={target_w}:{target_h},scale=iw/8:ih/8,gblur=sigma=12,\
                     scale={target_w}:{target_h}[bgv];\
                     [fgsrc]scale={target_w}:{target_h}:force_original_aspect_ratio=decrease[fgv];\
                     [bgv][fgv]overlay=(W-w)/2:(H-h)/2,setsar=1{caption_filter}[vout]"
                ),
                _ => {
                    // Two or more tracked points follow the subject over time;
                    // otherwise the static anchor (or the average) is used.
                    let crop = match smart_path {
                        Some(path) if path.len() >= 2 => crop_filter_tracked(
                            width as u32,
                            height as u32,
                            target_w,
                            target_h,
                            path,
                        ),
                        _ => {
                            let center = smart_path.and_then(|path| {
                                if path.is_empty() {
                                    return None;
                                }
                                Some(path.iter().map(|(_, center)| center).sum::<f64>()
                                    / path.len() as f64)
                            });
                            crop_filter_centered(
                                width as u32,
                                height as u32,
                                target_w,
                                target_h,
                                &clip.summary.crop_mode,
                                center,
                            )
                        }
                    };
                    format!(
                        "[{video_label}]{crop},scale={target_w}:{target_h},setsar=1{caption_filter}[vout]"
                    )
                }
            }
        }
        _ => format!(
            "[{video_label}]scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,\
             pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2,setsar=1{caption_filter}[vout]"
        ),
    };
    filters.push(visual);

    if let Some(label) = audio_label {
        filters.push(format!("[{label}]anull[aout]"));
    }

    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-i".into(),
        source.as_os_str().to_os_string(),
        "-filter_complex".into(),
        filters.join(";").into(),
        "-map".into(),
        "[vout]".into(),
    ];
    if audio_label.is_some() {
        args.push("-map".into());
        args.push("[aout]".into());
        args.push("-c:a".into());
        args.push("aac".into());
        args.push("-b:a".into());
        args.push(AUDIO_BITRATE.into());
    }
    args.extend([
        "-c:v".into(),
        "h264_mf".into(),
        "-b:v".into(),
        VIDEO_BITRATE.into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-f".into(),
        "mp4".into(),
        "-y".into(),
        temp_output.as_os_str().to_os_string(),
    ]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::clips::{ClipSegment, ClipSummary};

    fn clip(aspect: &str, crop: &str, segments: &[(i64, i64)]) -> ClipDetail {
        let total = segments.iter().map(|(start, end)| end - start).sum();
        ClipDetail {
            summary: ClipSummary {
                id: "c1".to_string(),
                project_id: "p1".to_string(),
                media_id: Some("m1".to_string()),
                name: "Clip".to_string(),
                title: String::new(),
                description: String::new(),
                aspect_ratio: aspect.to_string(),
                crop_mode: crop.to_string(),
                status: "draft".to_string(),
                segment_count: segments.len() as i64,
                total_duration_ms: total,
                created_at: "t".to_string(),
                updated_at: "t".to_string(),
            },
            segments: segments
                .iter()
                .enumerate()
                .map(|(seq, (start, end))| ClipSegment {
                    seq: seq as i64,
                    start_ms: *start,
                    end_ms: *end,
                })
                .collect(),
        }
    }

    fn media(audio: bool) -> MediaRecord {
        MediaRecord {
            id: "m1".to_string(),
            project_id: "p1".to_string(),
            path: "C:/Media/a.mp4".to_string(),
            file_name: "a.mp4".to_string(),
            size_bytes: 1,
            duration_ms: Some(60_000),
            width: Some(1920),
            height: Some(1080),
            fps: Some(30.0),
            video_codec: Some("h264".to_string()),
            audio_codec: audio.then(|| "aac".to_string()),
            container: Some("mp4".to_string()),
            thumbnail_path: None,
            preview_path: None,
            created_at: "t".to_string(),
            updated_at: "t".to_string(),
        }
    }

    fn args_text(args: &[OsString]) -> String {
        args.iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn target_sizes_match_each_ratio() {
        assert_eq!(target_size("9:16"), (1080, 1920));
        assert_eq!(target_size("4:5"), (1080, 1350));
        assert_eq!(target_size("1:1"), (1080, 1080));
        assert_eq!(target_size("16:9"), (1920, 1080));
        assert_eq!(target_size("unknown"), (1080, 1920));
    }

    #[test]
    fn crop_removes_the_long_axis_and_respects_anchors() {
        // Wide source into vertical output: crop width, keep full height.
        assert_eq!(
            crop_filter(1920, 1080, 1080, 1920, "center"),
            "crop=608:1080:656:0"
        );
        assert_eq!(
            crop_filter(1920, 1080, 1080, 1920, "left"),
            "crop=608:1080:0:0"
        );
        assert_eq!(
            crop_filter(1920, 1080, 1080, 1920, "right"),
            "crop=608:1080:1312:0"
        );

        // Tall source into 16:9: crop height, anchored vertically.
        assert_eq!(
            crop_filter(1080, 1920, 1920, 1080, "top"),
            "crop=1080:608:0:0"
        );
        assert_eq!(
            crop_filter(1080, 1920, 1920, 1080, "bottom"),
            "crop=1080:608:0:1312"
        );
    }

    #[test]
    fn smart_path_crop_is_a_piecewise_linear_expression() {
        let filter = crop_filter_tracked(
            1920,
            1080,
            1080,
            1920,
            &[(0.0, 0.2), (2.0, 0.5), (4.0, 0.8)],
        );
        assert!(filter.starts_with("crop=608:1080:'"), "{filter}");
        assert!(filter.contains("clip((t-0.000)/2.000,0,1)"), "{filter}");
        assert!(filter.ends_with(":0"), "{filter}");

        // One point cannot form a path: it degrades to the centered crop.
        assert_eq!(
            crop_filter_tracked(1920, 1080, 1080, 1920, &[(0.0, 0.9)]),
            "crop=608:1080:656:0"
        );
    }

    #[test]
    fn smart_crop_follows_the_subject_and_stays_in_bounds() {
        // 1920x1080 into 9:16 crops a 608x1080 window (max x = 1312).
        assert_eq!(
            crop_filter_centered(1920, 1080, 1080, 1920, "smart", Some(0.9)),
            "crop=608:1080:1312:0",
            "a subject on the right edge is clamped, never out of frame"
        );
        assert_eq!(
            crop_filter_centered(1920, 1080, 1080, 1920, "smart", Some(0.1)),
            "crop=608:1080:0:0"
        );
        // No plan or a nonsense center falls back to the middle.
        assert_eq!(
            crop_filter_centered(1920, 1080, 1080, 1920, "smart", None),
            "crop=608:1080:656:0"
        );
        assert_eq!(
            crop_filter_centered(1920, 1080, 1080, 1920, "smart", Some(f64::NAN)),
            "crop=608:1080:656:0"
        );
    }

    #[test]
    fn builds_a_multi_segment_filter_graph() {
        let detail = clip("9:16", "center", &[(0, 5_000), (8_000, 12_000)]);
        let args = build_args(
            &detail,
            &media(true),
            Path::new("C:/Media/a.mp4"),
            Path::new("C:/out.part.mp4"),
            None,
            None,
        );
        let text = args_text(&args);

        assert!(text.contains("[0:v]trim=start=0.000:end=5.000,setpts=PTS-STARTPTS[v0]"));
        assert!(text.contains("[0:a]atrim=start=8.000:end=12.000,asetpts=PTS-STARTPTS[a1]"));
        assert!(text.contains("[v0][a0][v1][a1]concat=n=2:v=1:a=1[vc][ac]"));
        assert!(text.contains("crop=608:1080:656:0,scale=1080:1920,setsar=1[vout]"));
        assert!(text.contains("-map [vout] -map [aout]"));
        assert!(text.contains("-c:v h264_mf"));
        assert!(text.contains("-c:a aac"));
        assert!(text.contains("-progress pipe:1"));
        assert!(text.ends_with("-y C:/out.part.mp4"));
    }

    #[test]
    fn single_segment_without_audio_skips_concat_and_audio_map() {
        let detail = clip("1:1", "center", &[(1_000, 2_500)]);
        let args = build_args(
            &detail,
            &media(false),
            Path::new("C:/Media/a.mp4"),
            Path::new("C:/out.part.mp4"),
            None,
            None,
        );
        let text = args_text(&args);

        assert!(!text.contains("concat="));
        assert!(text.contains("[v0]crop="));
        assert!(!text.contains("[aout]"));
        assert!(!text.contains("-c:a"));
    }

    #[test]
    fn unknown_dimensions_pad_instead_of_guessing_a_crop() {
        let detail = clip("9:16", "center", &[(0, 1_000)]);
        let mut record = media(true);
        record.width = None;
        record.height = None;
        let args = build_args(
            &detail,
            &record,
            Path::new("C:/Media/a.mp4"),
            Path::new("C:/o.mp4"),
            None,
            None,
        );
        let text = args_text(&args);

        assert!(!text.contains("crop="));
        assert!(text.contains("force_original_aspect_ratio=decrease"));
        assert!(text.contains("pad=1080:1920"));
    }

    #[test]
    fn fit_and_blur_keep_the_whole_frame() {
        let record = media(true);
        let source = Path::new("C:/Media/a.mp4");
        let output = Path::new("C:/out.part.mp4");

        let fit = args_text(&build_args(
            &clip("9:16", "fit", &[(0, 1_000)]),
            &record,
            source,
            output,
            None,
            None,
        ));
        assert!(fit.contains("force_original_aspect_ratio=decrease"));
        assert!(fit.contains("pad=1080:1920"));
        assert!(!fit.contains("crop=608"), "fit must not crop");

        let blur = args_text(&build_args(
            &clip("9:16", "blur", &[(0, 1_000)]),
            &record,
            source,
            output,
            None,
            None,
        ));
        assert!(blur.contains("split=2[bgsrc][fgsrc]"));
        assert!(blur.contains("gblur=sigma=12"));
        assert!(blur.contains("overlay=(W-w)/2:(H-h)/2"));
        assert!(!blur.contains("crop=608"), "blur must not crop the subject");
    }

    #[test]
    fn captions_are_burned_in_after_scaling() {
        let detail = clip("9:16", "center", &[(0, 2_000)]);
        let args = build_args(
            &detail,
            &media(true),
            Path::new("C:/Media/a.mp4"),
            Path::new("C:/out.part.mp4"),
            Some(".export.srt"),
            None,
        );
        let text = args_text(&args);

        assert!(text.contains("subtitles=.export.srt:force_style='FontName=Segoe UI"));
        // The filter must come after the scale, on the final video label.
        let subtitles = text.find("subtitles=").expect("subtitles");
        let scale = text.find("scale=1080:1920").expect("scale");
        assert!(scale < subtitles);
    }

    #[test]
    fn burns_real_captions_into_a_rendered_clip() {
        let Ok(tools) = ToolPaths::discover() else {
            eprintln!("skipping: FFmpeg is not installed");
            return;
        };
        if !has_h264_encoder(&tools) {
            eprintln!("skipping: this FFmpeg build has no h264_mf encoder");
            return;
        }

        let temp = tempfile::tempdir().expect("tempdir");
        let source = temp.path().join("source.mp4");
        let generated = run_captured(
            &tools.ffmpeg,
            &[
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "testsrc2=s=320x240:r=25:d=2".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "sine=frequency=440:duration=2".into(),
                "-shortest".into(),
                "-c:v".into(),
                "mpeg4".into(),
                "-c:a".into(),
                "aac".into(),
                "-y".into(),
                source.as_os_str().to_os_string(),
            ],
            Duration::from_secs(120),
        )
        .expect("generate source");
        assert!(generated.success, "{}", generated.stderr_text());

        let srt = temp.path().join("captions.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,500\nHello captions\n\n").expect("srt");

        let detail = clip("1:1", "center", &[(0, 1_500)]);
        let mut record = media(true);
        record.width = Some(320);
        record.height = Some(240);
        let output = temp.path().join("captioned.mp4");
        let args = build_args(&detail, &record, &source, &output, Some("captions.srt"), None);

        // FFmpeg resolves the SRT through its working directory, exactly as the
        // export manager does in production.
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(&tools.ffmpeg);
        command
            .args(&args)
            .current_dir(temp.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let rendered = command.output().expect("run ffmpeg");

        assert!(
            rendered.status.success(),
            "caption render failed: {}",
            String::from_utf8_lossy(&rendered.stderr)
        );
        assert!(output.is_file());
        assert!(std::fs::metadata(&output).expect("metadata").len() > 1_000);
    }

    #[test]
    fn renders_a_real_multi_segment_clip() {
        let Ok(tools) = ToolPaths::discover() else {
            eprintln!("skipping: FFmpeg is not installed");
            return;
        };
        if !has_h264_encoder(&tools) {
            eprintln!("skipping: this FFmpeg build has no h264_mf encoder");
            return;
        }

        let temp = tempfile::tempdir().expect("tempdir");
        let source = temp.path().join("source.mp4");
        let generated = run_captured(
            &tools.ffmpeg,
            &[
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "testsrc2=s=320x240:r=25:d=4".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "sine=frequency=440:duration=4".into(),
                "-shortest".into(),
                "-c:v".into(),
                "mpeg4".into(),
                "-c:a".into(),
                "aac".into(),
                "-y".into(),
                source.as_os_str().to_os_string(),
            ],
            Duration::from_secs(120),
        )
        .expect("generate source");
        assert!(generated.success, "{}", generated.stderr_text());

        let detail = clip("1:1", "center", &[(0, 1_000), (2_000, 3_000)]);
        let mut record = media(true);
        record.width = Some(320);
        record.height = Some(240);
        let output = temp.path().join("render.mp4");

        let args = build_args(&detail, &record, &source, &output, None, None);
        let rendered =
            run_captured(&tools.ffmpeg, &args, Duration::from_secs(180)).expect("render");
        assert!(
            rendered.success,
            "render failed: {}",
            rendered.stderr_text()
        );
        assert!(output.is_file());

        let probed = run_captured(
            &tools.ffprobe,
            &[
                "-v".into(),
                "error".into(),
                "-print_format".into(),
                "json".into(),
                "-show_format".into(),
                "-show_streams".into(),
                "-i".into(),
                output.as_os_str().to_os_string(),
            ],
            Duration::from_secs(60),
        )
        .expect("probe");
        let json: serde_json::Value = serde_json::from_slice(&probed.stdout).expect("probe json");

        let video = json["streams"]
            .as_array()
            .and_then(|streams| {
                streams
                    .iter()
                    .find(|stream| stream["codec_type"] == "video")
            })
            .expect("video stream");
        assert_eq!(video["codec_name"], "h264");
        assert_eq!(video["width"], 1080);
        assert_eq!(video["height"], 1080);

        let duration: f64 = json["format"]["duration"]
            .as_str()
            .and_then(|value| value.parse().ok())
            .expect("duration");
        assert!(
            (duration - 2.0).abs() < 0.3,
            "expected about 2 s, got {duration}"
        );
    }
}
