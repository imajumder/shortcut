use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::database::jobs::{
    self as job_store, JobRecord, STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_QUEUED,
    STATUS_RUNNING,
};
use crate::database::{highlights, settings, transcripts, Database};
use crate::error::{AppError, AppResult};
use crate::media::audio;
use crate::media::ToolPaths;
use crate::paths::AppPaths;
use crate::process::BackendManager;
use crate::time::now_rfc3339;

/// Job types the engine can actually run today. New analysis stages must be
/// registered here and implemented in Python before the UI may offer them.
pub const MEDIA_FINGERPRINT: &str = "media_fingerprint";
pub const TRANSCRIBE: &str = "transcribe";
pub const DETECT_SCENES: &str = "detect_scenes";
pub const DETECT_HIGHLIGHTS: &str = "detect_highlights";
pub const RANK_HIGHLIGHTS: &str = "rank_highlights";
pub const PLAN_REFRAME: &str = "plan_reframe";

const SUPPORTED_TYPES: &[&str] = &[
    MEDIA_FINGERPRINT,
    TRANSCRIBE,
    DETECT_SCENES,
    DETECT_HIGHLIGHTS,
    RANK_HIGHLIGHTS,
    PLAN_REFRAME,
];
/// Defensive bounds for engine-provided data.
const MAX_SCENES: usize = 10_000;
const MAX_HIGHLIGHTS: usize = 200;
const MAX_EXPLANATION_CHARS: usize = 2_000;
const MAX_TITLE_CHARS: usize = 300;
const HIGHLIGHT_SIGNALS: &[&str] = &["speech", "audio", "lexical", "visual"];
/// Only this many heuristic candidates are sent to the LLM, and it selects
/// this many for the refined list.
const LLM_SHORTLIST: usize = 10;
const LLM_MAX_SELECTED: usize = 3;
/// Prefix used in settings when an Ollama model is selected.
const OLLAMA_PREFIX: &str = "ollama:";
const START_TIMEOUT: Duration = Duration::from_secs(30);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(20);
const UPDATED_EVENT: &str = "job://updated";

fn is_terminal(status: &str) -> bool {
    matches!(status, STATUS_COMPLETED | STATUS_FAILED | STATUS_CANCELLED)
}

/// Called after a job reaches a terminal state, with the persisted record.
pub type JobTerminalHook = Arc<dyn Fn(&JobRecord) + Send + Sync>;

/// Where the ranking model lives: a verified GGUF file, or a local Ollama
/// server the user already runs.
#[derive(Debug, Clone)]
enum RankingBackend {
    Local(PathBuf),
    Ollama(String),
}

/// What the worker must do before the engine can start the job.
enum JobPlan {
    Direct {
        params: Value,
    },
    Transcribe {
        source: PathBuf,
        audio: PathBuf,
        model: PathBuf,
        duration_ms: Option<i64>,
    },
    DetectScenes {
        source: PathBuf,
        thumbnail_dir: PathBuf,
        /// Shortest/longest scene the analysis may produce.
        min_ms: i64,
        max_ms: i64,
    },
    Highlights {
        source: PathBuf,
        audio: PathBuf,
        transcript: Value,
        scenes: Value,
        duration_ms: Option<i64>,
        /// Signal weights adjusted from the user's thumbs up/down.
        weights: Value,
        /// Clip length limits from Settings.
        min_ms: i64,
        max_ms: i64,
    },
    RankHighlights {
        candidates: Value,
        model: RankingBackend,
    },
    Reframe {
        source: PathBuf,
        segments: Value,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionStatus {
    pub available: bool,
    pub model_name: String,
    pub model_path: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmStatus {
    pub available: bool,
    pub model_name: String,
    pub model_path: Option<String>,
    pub ranking_enabled: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RankResult {
    ranking: Vec<RankItem>,
}

#[derive(Debug, Deserialize)]
struct RankItem {
    index: usize,
    score: f64,
    title: String,
    summary: String,
    reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptionResult {
    language: Option<String>,
    model_name: String,
    text: String,
    segments: Vec<TranscriptionSegment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptionSegment {
    start_ms: i64,
    end_ms: i64,
    text: String,
    confidence: Option<f64>,
    #[serde(default)]
    words: Vec<TranscriptionWord>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptionWord {
    start_ms: i64,
    end_ms: i64,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SceneResult {
    scenes: Vec<SceneItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SceneItem {
    start_ms: i64,
    end_ms: i64,
    thumbnail: Option<String>,
    #[serde(default)]
    filmstrip: Option<String>,
    #[serde(default)]
    subject_x: Option<f64>,
    #[serde(default)]
    face_confidence: Option<f64>,
    #[serde(default)]
    label: Option<String>,
}

/// Fixed `scene-NNNN.jpg` names only; the engine cannot choose arbitrary paths.
fn valid_scene_thumbnail(name: &str) -> bool {
    let Some(digits) = name
        .strip_prefix("scene-")
        .and_then(|rest| rest.strip_suffix(".jpg"))
    else {
        return false;
    };
    digits.len() == 4 && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Fixed `scene-NNNN-strip.jpg` names for the filmstrip image.
fn valid_scene_filmstrip(name: &str) -> bool {
    let Some(digits) = name
        .strip_prefix("scene-")
        .and_then(|rest| rest.strip_suffix("-strip.jpg"))
    else {
        return false;
    };
    digits.len() == 4 && digits.bytes().all(|byte| byte.is_ascii_digit())
}

#[derive(Debug, Deserialize)]
struct HighlightResult {
    candidates: Vec<HighlightItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HighlightItem {
    start_ms: i64,
    end_ms: i64,
    title: String,
    summary: String,
    category: String,
    transcript_excerpt: String,
    confidence: f64,
    reason: String,
    scores: Value,
    rank: Option<i64>,
}

/// A validated highlight with owned strings, ready to borrow for the insert.
struct ValidHighlight {
    start_ms: i64,
    end_ms: i64,
    title: String,
    summary: String,
    category: String,
    transcript_excerpt: String,
    confidence: f64,
    scores_json: String,
    reason: String,
    rank: i64,
}

fn bounded_text(value: &str, field: &str, max: usize) -> AppResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation(format!(
            "The engine returned an empty {field}."
        )));
    }
    if trimmed.chars().count() > max {
        return Err(AppError::validation(format!(
            "The engine returned an oversized {field}."
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_scores(scores: &Value) -> AppResult<String> {
    let components = scores
        .get("components")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::validation("The engine returned no score breakdown."))?;
    if components.len() > HIGHLIGHT_SIGNALS.len() {
        return Err(AppError::validation(
            "The engine returned too many score components.",
        ));
    }

    let mut seen = HashSet::new();
    for component in components {
        let signal = component
            .get("signal")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::validation("A score component has no signal name."))?;
        if !HIGHLIGHT_SIGNALS.contains(&signal) || !seen.insert(signal) {
            return Err(AppError::validation(
                "The engine returned an unknown or repeated score signal.",
            ));
        }
        for key in ["normalized", "weight", "points"] {
            let value = component
                .get(key)
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
                .ok_or_else(|| {
                    AppError::validation(format!("A score component has an invalid {key}."))
                })?;
            let _ = value;
        }
    }

    serde_json::to_string(scores).map_err(AppError::from)
}

fn validate_highlight(item: HighlightItem, index: usize) -> AppResult<ValidHighlight> {
    if item.start_ms < 0 || item.end_ms <= item.start_ms {
        return Err(AppError::validation(
            "The engine returned an invalid highlight range.",
        ));
    }
    if !item.confidence.is_finite() || !(0.0..=1.0).contains(&item.confidence) {
        return Err(AppError::validation(
            "The engine returned an invalid highlight confidence.",
        ));
    }

    let rank = item.rank.unwrap_or(index as i64 + 1);
    if rank < 1 {
        return Err(AppError::validation(
            "The engine returned an invalid highlight rank.",
        ));
    }

    Ok(ValidHighlight {
        start_ms: item.start_ms,
        end_ms: item.end_ms,
        title: bounded_text(&item.title, "highlight title", MAX_TITLE_CHARS)?,
        summary: bounded_text(&item.summary, "highlight summary", MAX_EXPLANATION_CHARS)?,
        category: bounded_text(&item.category, "highlight category", 64)?,
        transcript_excerpt: bounded_text(
            &item.transcript_excerpt,
            "transcript excerpt",
            MAX_EXPLANATION_CHARS,
        )?,
        confidence: item.confidence,
        scores_json: validate_scores(&item.scores)?,
        reason: bounded_text(&item.reason, "highlight reason", MAX_EXPLANATION_CHARS)?,
        rank,
    })
}

/// Bridges the Python job runner to SQLite and the UI. Every state change is
/// persisted first, then emitted, so the renderer can never show progress that
/// was not actually recorded.
pub struct JobManager {
    app: AppHandle,
    db: Database,
    backend: Arc<BackendManager>,
    paths: AppPaths,
    /// Jobs the user cancelled while their start request was still in flight.
    pending_cancel: Mutex<HashSet<String>>,
    /// Notified after a job reaches a terminal state (used by the pipeline).
    terminal_hook: Mutex<Option<JobTerminalHook>>,
}

impl JobManager {
    pub fn new(
        app: AppHandle,
        db: Database,
        backend: Arc<BackendManager>,
        paths: AppPaths,
    ) -> Arc<Self> {
        Arc::new(Self {
            app,
            db,
            backend,
            paths,
            pending_cancel: Mutex::new(HashSet::new()),
            terminal_hook: Mutex::new(None),
        })
    }

    /// Install the terminal listener. Called once during setup.
    pub fn set_terminal_hook(&self, hook: JobTerminalHook) {
        *self
            .terminal_hook
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(hook);
    }

    /// Install the engine event listener without creating an Arc cycle.
    pub fn install_hook(self: &Arc<Self>) {
        let weak: Weak<JobManager> = Arc::downgrade(self);
        self.backend
            .set_event_hook(Arc::new(move |event, job_id, data| {
                if let Some(manager) = weak.upgrade() {
                    manager.handle_engine_event(event, job_id, data);
                    if event == "job.completed" {
                        if let Some(job_id) = job_id {
                            manager.chain_ranking(job_id);
                        }
                    }
                }
            }));
    }

    /// After a successful highlight run, optionally start the LLM re-rank.
    ///
    /// The engine event arrives on the stdout reader thread, so the job is
    /// started from a fresh thread: making a request there would deadlock
    /// waiting for a reply only the blocked reader could deliver.
    fn chain_ranking(self: &Arc<Self>, detection_job_id: &str) {
        let manager = Arc::clone(self);
        let detection_job_id = detection_job_id.to_string();
        let spawned = std::thread::Builder::new()
            .name("clipforge-rank-chain".to_string())
            .spawn(move || {
                let job = match manager
                    .db
                    .with_connection(|connection| job_store::get(connection, &detection_job_id))
                {
                    Ok(Some(job)) => job,
                    _ => return,
                };
                if job.job_type != DETECT_HIGHLIGHTS || job.status != STATUS_COMPLETED {
                    return;
                }
                let Some(media_id) = job.media_id.as_deref() else {
                    return;
                };
                if !manager.llm_ranking_enabled() || !manager.llm_status().available {
                    return;
                }

                // Never stack a second ranking on top of an active one.
                let busy = manager
                    .db
                    .with_connection(|connection| {
                        job_store::list_by_project(connection, &job.project_id)
                    })
                    .map(|jobs| {
                        jobs.iter().any(|entry| {
                            entry.job_type == RANK_HIGHLIGHTS
                                && entry.media_id.as_deref() == Some(media_id)
                                && matches!(entry.status.as_str(), STATUS_QUEUED | STATUS_RUNNING)
                        })
                    })
                    .unwrap_or(false);
                if busy {
                    return;
                }

                if let Err(error) = manager.start_job(&job.project_id, media_id, RANK_HIGHLIGHTS) {
                    log::warn!("Could not start LLM re-ranking: {error}");
                }
            });

        if let Err(error) = spawned {
            log::warn!("Could not start the ranking chain: {error}");
        }
    }

    /// Mark jobs interrupted by the previous session as failed.
    pub fn recover_interrupted(&self) -> AppResult<usize> {
        let now = now_rfc3339();
        self.db
            .with_connection(|connection| job_store::recover_interrupted(connection, &now))
    }

    pub fn list_jobs(&self, project_id: &str) -> AppResult<Vec<JobRecord>> {
        self.db
            .with_connection(|connection| job_store::list_by_project(connection, project_id))
    }

    /// The speech model the user selected, falling back to the default when
    /// the stored choice no longer exists.
    pub fn selected_speech_model(&self) -> &'static crate::models::ModelDefinition {
        self.selected_model(
            settings::SPEECH_MODEL,
            crate::models::DEFAULT_SPEECH_MODEL,
            crate::models::CATEGORY_SPEECH,
        )
    }

    /// The stored ranking choice: a catalog id, or `ollama:<name>`.
    pub fn selected_ranker_choice(&self) -> String {
        self.db
            .with_connection(|connection| settings::get(connection, settings::RANKER_MODEL))
            .ok()
            .flatten()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| crate::models::DEFAULT_RANKER_MODEL.to_string())
    }

    fn selected_model(
        &self,
        key: &str,
        default: &str,
        category: &str,
    ) -> &'static crate::models::ModelDefinition {
        let stored = self
            .db
            .with_connection(|connection| settings::get(connection, key))
            .ok()
            .flatten();
        let fallback = crate::models::definition(default).expect("default model exists");
        stored
            .and_then(|value| crate::models::definition(&value))
            .filter(|model| model.category == category)
            .unwrap_or(fallback)
    }

    pub fn use_gpu(&self) -> bool {
        self.db
            .with_connection(|connection| settings::get_bool(connection, settings::USE_GPU, false))
            .unwrap_or(false)
    }

    /// Whitelisted device string for the engine. GPU is only requested when the
    /// machine actually reports a CUDA GPU; otherwise the CPU is used.
    fn transcription_device(&self) -> &'static str {
        if self.use_gpu() && crate::hardware::profile().cuda_available {
            "cuda"
        } else {
            "cpu"
        }
    }

    /// Clip length limits from Settings. Validated when saved; clamped here so
    /// a hand-edited database can never produce a reversed range.
    fn clip_length(&self) -> (i64, i64) {
        self.db
            .with_connection(crate::automation::AutomationSettings::load)
            .map(|settings| {
                let min = settings.min_clip_ms.max(1_000);
                let max = settings.max_clip_ms.max(min + 1);
                (min, max)
            })
            .unwrap_or((5_000, 60_000))
    }

    pub fn transcription_status(&self) -> TranscriptionStatus {
        let model = self.selected_speech_model();
        let directory = self.model_dir(model);
        if directory.join("model.bin").is_file() {
            TranscriptionStatus {
                available: true,
                model_name: model.label.to_string(),
                model_path: Some(directory.to_string_lossy().into_owned()),
                reason: None,
            }
        } else {
            TranscriptionStatus {
                available: false,
                model_name: model.label.to_string(),
                model_path: None,
                reason: Some(format!(
                    "The {} speech model is not installed. Open Settings → Models to download it.",
                    model.label
                )),
            }
        }
    }

    /// Install directory of a catalog model, mirroring `ModelManager::model_dir`.
    pub fn model_dir(&self, model: &crate::models::ModelDefinition) -> PathBuf {
        self.paths.models_dir.join(model.family).join(model.name)
    }

    fn llm_backend(&self) -> Option<RankingBackend> {
        let choice = self.selected_ranker_choice();
        if let Some(name) = choice.strip_prefix(OLLAMA_PREFIX) {
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            // Only claim the model is usable when the local server actually
            // serves it; the ranking step is best effort and must not lie.
            let status = crate::ollama::list();
            if !status.available {
                return None;
            }
            let wanted = name.split(':').next().unwrap_or(name);
            let present = status.models.iter().any(|model| {
                let candidate = model.name.split(':').next().unwrap_or(&model.name);
                candidate.eq_ignore_ascii_case(wanted)
            });
            return present.then(|| RankingBackend::Ollama(name.to_string()));
        }
        let model = crate::models::definition(&choice)?;
        if model.category != crate::models::CATEGORY_RANKER {
            return None;
        }
        let file = self.model_dir(model).join(model.files[0].name);
        file.is_file().then_some(RankingBackend::Local(file))
    }

    pub fn llm_status(&self) -> LlmStatus {
        let enabled = self.llm_ranking_enabled();
        let choice = self.selected_ranker_choice();
        let backend = self.llm_backend();
        let available = backend.is_some();
        let (model_name, model_path) = match &backend {
            Some(RankingBackend::Local(path)) => {
                (choice.clone(), Some(path.to_string_lossy().into_owned()))
            }
            Some(RankingBackend::Ollama(name)) => (name.clone(), None),
            None => (choice.clone(), None),
        };
        LlmStatus {
            available,
            model_name,
            model_path,
            ranking_enabled: enabled,
            reason: if available {
                None
            } else if choice.starts_with(OLLAMA_PREFIX) {
                Some(
                    "The selected Ollama model is not answering. Start Ollama or pick another model in Settings → Models."
                        .to_string(),
                )
            } else {
                Some(
                    "The selected ranking model is not installed. Download it in Settings → Models."
                        .to_string(),
                )
            },
        }
    }

    fn llm_ranking_enabled(&self) -> bool {
        self.db
            .with_connection(|connection| {
                settings::get_bool(connection, settings::LLM_RANKING_ENABLED, true)
            })
            .unwrap_or(true)
    }

    pub fn set_llm_ranking_enabled(&self, enabled: bool) -> AppResult<LlmStatus> {
        let now = now_rfc3339();
        self.db.with_connection(|connection| {
            settings::set(
                connection,
                settings::LLM_RANKING_ENABLED,
                if enabled { "true" } else { "false" },
                &now,
            )
        })?;
        Ok(self.llm_status())
    }

    pub fn start_job(
        self: &Arc<Self>,
        project_id: &str,
        media_id: &str,
        job_type: &str,
    ) -> AppResult<JobRecord> {
        self.start_job_with(project_id, media_id, job_type, None)
    }

    /// Like `start_job`, plus engine-specific extras (for example the clip
    /// segments a reframe plan needs).
    pub fn start_job_with(
        self: &Arc<Self>,
        project_id: &str,
        media_id: &str,
        job_type: &str,
        extra: Option<Value>,
    ) -> AppResult<JobRecord> {
        if !SUPPORTED_TYPES.contains(&job_type) {
            return Err(AppError::validation(format!(
                "Unsupported job type: {job_type}"
            )));
        }

        let media = self
            .db
            .with_connection(|connection| crate::database::media::require(connection, media_id))?;
        if media.project_id != project_id {
            return Err(AppError::validation(
                "The media file does not belong to this project.",
            ));
        }

        let job_id = Uuid::new_v4().to_string();
        let plan = match job_type {
            MEDIA_FINGERPRINT => JobPlan::Direct {
                params: json!({ "path": media.path }),
            },
            TRANSCRIBE => {
                let model = self.model_dir(self.selected_speech_model());
                if !model.join("model.bin").is_file() {
                    return Err(AppError::not_found(
                        self.transcription_status()
                            .reason
                            .unwrap_or_else(|| "No speech model is installed.".to_string()),
                    ));
                }
                let project_directory = self.db.with_connection(|connection| {
                    crate::database::projects::directory(connection, project_id)
                })?;
                let audio = PathBuf::from(project_directory)
                    .join("analysis")
                    .join("audio")
                    .join(format!("{}.wav", media.id));
                JobPlan::Transcribe {
                    source: PathBuf::from(&media.path),
                    audio,
                    model,
                    duration_ms: media.duration_ms,
                }
            }
            DETECT_SCENES => {
                let project_directory = self.db.with_connection(|connection| {
                    crate::database::projects::directory(connection, project_id)
                })?;
                // Each run writes into its own folder so a cancelled or failed
                // run can never corrupt the thumbnails of the last good one.
                let thumbnail_dir = PathBuf::from(project_directory)
                    .join("analysis")
                    .join("scenes")
                    .join(&media.id)
                    .join(&job_id);
                let (min_ms, max_ms) = self.clip_length();
                JobPlan::DetectScenes {
                    source: PathBuf::from(&media.path),
                    thumbnail_dir,
                    min_ms,
                    max_ms,
                }
            }
            DETECT_HIGHLIGHTS => {
                let project_directory = self.db.with_connection(|connection| {
                    crate::database::projects::directory(connection, project_id)
                })?;
                // A transcript improves the result but is not required: without
                // one the engine scores audio and scene signals only, and the
                // weights are renormalised instead of guessing missing values.
                let (transcript, scenes) = self.db.with_connection(|connection| {
                    let transcript = transcripts::get_by_media(connection, &media.id)?;
                    let scenes = crate::database::scenes::list_by_media(connection, &media.id)?;
                    Ok((transcript, scenes))
                })?;

                let transcript_json = match &transcript {
                    Some(transcript) => serde_json::to_value(&transcript.segments)?,
                    None => Value::Array(Vec::new()),
                };
                let scenes_json: Vec<Value> = scenes
                    .iter()
                    .map(|scene| json!({ "startMs": scene.start_ms, "endMs": scene.end_ms }))
                    .collect();

                // Thumbs up/down on earlier highlights shifts the weights.
                let weights = self
                    .db
                    .with_connection(|connection| {
                        highlights::feedback_summary(connection, project_id)
                    })?
                    .weights;
                let (min_ms, max_ms) = self.clip_length();

                JobPlan::Highlights {
                    source: PathBuf::from(&media.path),
                    audio: PathBuf::from(project_directory)
                        .join("analysis")
                        .join("audio")
                        .join(format!("{}.wav", media.id)),
                    transcript: transcript_json,
                    scenes: Value::Array(scenes_json),
                    duration_ms: media.duration_ms,
                    weights: serde_json::to_value(weights)?,
                    min_ms,
                    max_ms,
                }
            }
            RANK_HIGHLIGHTS => {
                let Some(model) = self.llm_backend() else {
                    return Err(AppError::not_found(
                        self.llm_status()
                            .reason
                            .unwrap_or_else(|| "The ranking model is not installed.".to_string()),
                    ));
                };

                let shortlist = self.db.with_connection(|connection| {
                    highlights::list_top(connection, &media.id, LLM_SHORTLIST)
                })?;
                if shortlist.is_empty() {
                    return Err(AppError::validation(
                        "Run highlight detection before LLM ranking.",
                    ));
                }

                let candidates: Vec<Value> = shortlist
                    .iter()
                    .map(|item| {
                        json!({
                            "startMs": item.start_ms,
                            "endMs": item.end_ms,
                            "excerpt": item.transcript_excerpt,
                            "title": item.title,
                            "summary": item.summary,
                            "confidence": item.confidence,
                        })
                    })
                    .collect();

                JobPlan::RankHighlights {
                    candidates: Value::Array(candidates),
                    model,
                }
            }
            PLAN_REFRAME => {
                let extra = extra.as_ref().ok_or_else(|| {
                    AppError::validation("The reframe job needs the clip's segments.")
                })?;
                JobPlan::Reframe {
                    source: PathBuf::from(&media.path),
                    segments: extra
                        .get("segments")
                        .cloned()
                        .unwrap_or(Value::Array(Vec::new())),
                }
            }
            _ => unreachable!("supported job types are matched above"),
        };

        let now = now_rfc3339();
        let record = JobRecord {
            id: job_id,
            project_id: project_id.to_string(),
            media_id: Some(media.id.clone()),
            job_type: job_type.to_string(),
            status: STATUS_QUEUED.to_string(),
            progress: 0.0,
            current_stage: None,
            error_message: None,
            result_json: None,
            created_at: now.clone(),
            updated_at: now,
            started_at: None,
            finished_at: None,
        };

        self.db
            .with_connection(|connection| job_store::insert(connection, &record))?;
        self.emit_updated(&record);

        let manager = Arc::clone(self);
        let job_id = record.id.clone();
        let job_type = job_type.to_string();
        let spawn = std::thread::Builder::new()
            .name(format!(
                "clipforge-job-{}",
                &record.id[..8.min(record.id.len())]
            ))
            .spawn(move || manager.run_job(job_id, job_type, plan));

        if let Err(error) = spawn {
            let message = format!("Could not start the job worker: {error}");
            self.fail_job(&record.id, &message);
            return Err(AppError::internal(message));
        }

        Ok(record)
    }

    pub fn cancel_job(&self, job_id: &str) -> AppResult<JobRecord> {
        let record = self
            .db
            .with_connection(|connection| job_store::require(connection, job_id))?;
        if is_terminal(&record.status) {
            return Ok(record);
        }

        self.pending_cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(job_id.to_string());

        match record.status.as_str() {
            STATUS_QUEUED => {
                // The worker has not started it yet; the terminal row stops it
                // from being dispatched. A pending cancel is left for the
                // worker to consume if the start request is already in flight.
                let now = now_rfc3339();
                self.db.with_connection(|connection| {
                    job_store::finish(connection, job_id, STATUS_CANCELLED, None, None, &now)
                })?;
                self.emit_by_id(job_id);
            }
            STATUS_RUNNING => {
                match self
                    .backend
                    .request("job.cancel", json!({ "jobId": job_id }), CANCEL_TIMEOUT)
                {
                    Ok(value) if value.get("cancelled").and_then(Value::as_bool) == Some(true) => {
                        // The engine acknowledges by emitting job.cancelled.
                    }
                    Ok(_) => {
                        let now = now_rfc3339();
                        self.db.with_connection(|connection| {
                            job_store::finish(
                                connection,
                                job_id,
                                STATUS_CANCELLED,
                                None,
                                None,
                                &now,
                            )
                        })?;
                        self.clear_pending_cancel(job_id);
                        self.emit_by_id(job_id);
                    }
                    Err(error) => {
                        let now = now_rfc3339();
                        let message = format!(
                            "Cancelled locally because the AI engine was unreachable: {error}"
                        );
                        self.db.with_connection(|connection| {
                            job_store::finish(
                                connection,
                                job_id,
                                STATUS_CANCELLED,
                                None,
                                Some(&message),
                                &now,
                            )
                        })?;
                        self.clear_pending_cancel(job_id);
                        self.emit_by_id(job_id);
                    }
                }
            }
            _ => {}
        }

        self.db
            .with_connection(|connection| job_store::require(connection, job_id))
    }

    /// Block the calling worker until the job is terminal. Used by commands
    /// that must act on a job's result (the reframe plan).
    pub fn wait_for_terminal(&self, job_id: &str, timeout: Duration) -> AppResult<JobRecord> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(record) = self
                .db
                .with_connection(|connection| job_store::get(connection, job_id))?
            {
                if is_terminal(&record.status) {
                    return Ok(record);
                }
            }
            if Instant::now() >= deadline {
                return Err(AppError::internal(
                    "The engine did not finish this job in time.",
                ));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn run_job(self: Arc<Self>, job_id: String, job_type: String, plan: JobPlan) {
        // A queued job may already be cancelled before this worker runs.
        let queued = self
            .db
            .with_connection(|connection| job_store::get(connection, &job_id))
            .ok()
            .flatten()
            .map(|record| record.status == STATUS_QUEUED)
            .unwrap_or(false);
        if !queued {
            self.clear_pending_cancel(&job_id);
            return;
        }

        let params = match plan {
            JobPlan::Direct { params } => params,
            JobPlan::DetectScenes {
                source,
                thumbnail_dir,
                min_ms,
                max_ms,
            } => json!({
                "path": source,
                "thumbnailDir": thumbnail_dir,
                "minMs": min_ms,
                "maxMs": max_ms,
            }),
            JobPlan::Transcribe {
                source,
                audio,
                model,
                duration_ms,
            } => {
                if let Err(error) = self.prepare_audio(&job_id, &source, &audio, duration_ms) {
                    self.fail_job(&job_id, &error.to_string());
                    return;
                }
                json!({
                    "audioPath": audio,
                    "modelPath": model,
                    "language": null,
                    "device": self.transcription_device(),
                })
            }
            JobPlan::Highlights {
                source,
                audio,
                transcript,
                scenes,
                duration_ms,
                weights,
                min_ms,
                max_ms,
            } => {
                if let Err(error) = self.prepare_audio(&job_id, &source, &audio, duration_ms) {
                    self.fail_job(&job_id, &error.to_string());
                    return;
                }
                json!({
                    "audioPath": audio,
                    "transcript": transcript,
                    "scenes": scenes,
                    "durationMs": duration_ms,
                    "maxCandidates": 10,
                    "weights": weights,
                    "minWindowMs": min_ms,
                    "maxWindowMs": max_ms,
                })
            }
            JobPlan::Reframe { source, segments } => json!({
                "path": source,
                "segments": segments,
            }),
            JobPlan::RankHighlights { candidates, model } => match model {
                RankingBackend::Local(path) => json!({
                    "candidates": candidates,
                    "backend": "gguf",
                    "modelPath": path,
                    "maxSelected": LLM_MAX_SELECTED,
                }),
                RankingBackend::Ollama(name) => json!({
                    "candidates": candidates,
                    "backend": "ollama",
                    "modelName": name,
                    "maxSelected": LLM_MAX_SELECTED,
                }),
            },
        };

        let started = self.backend.request(
            "job.start",
            json!({
                "jobId": job_id,
                "jobType": job_type,
                "params": params,
            }),
            START_TIMEOUT,
        );

        if let Err(error) = started {
            self.fail_job(&job_id, &error.to_string());
            self.clear_pending_cancel(&job_id);
            return;
        }

        // The engine accepted the job. If a cancel arrived while the request
        // was in flight, do not leave it running. Note that `job.started` may
        // already have marked the row running, so a failed mark is not proof
        // the job is inactive.
        let now = now_rfc3339();
        let status = self
            .db
            .with_connection(|connection| job_store::get(connection, &job_id))
            .ok()
            .flatten()
            .map(|record| record.status);

        match status.as_deref() {
            Some(STATUS_QUEUED) => {
                let _ = self.db.with_connection(|connection| {
                    job_store::mark_running(connection, &job_id, &now)
                });
            }
            Some(STATUS_RUNNING) => {}
            _ => {
                let _ =
                    self.backend
                        .request("job.cancel", json!({ "jobId": job_id }), CANCEL_TIMEOUT);
                self.clear_pending_cancel(&job_id);
                return;
            }
        }
        self.emit_by_id(&job_id);

        if self.take_pending_cancel(&job_id) {
            let _ = self
                .backend
                .request("job.cancel", json!({ "jobId": job_id }), CANCEL_TIMEOUT);
        }
    }

    /// Extract canonical speech audio for a job, reporting a real stage.
    fn prepare_audio(
        &self,
        job_id: &str,
        source: &Path,
        audio: &Path,
        duration_ms: Option<i64>,
    ) -> AppResult<()> {
        let now = now_rfc3339();
        if self
            .db
            .with_connection(|connection| {
                job_store::set_stage(connection, job_id, "extracting audio", &now)
            })
            .unwrap_or(false)
        {
            self.emit_by_id(job_id);
        }

        let tools = ToolPaths::resolve(&self.app)?;
        audio::extract_mono_wav(
            &tools,
            source,
            audio,
            audio::extraction_timeout(duration_ms),
        )
    }

    fn fail_job(&self, job_id: &str, message: &str) {
        let now = now_rfc3339();
        let _ = self.db.with_connection(|connection| {
            job_store::finish(connection, job_id, STATUS_FAILED, None, Some(message), &now)
        });
        self.emit_by_id(job_id);
    }

    fn handle_engine_event(&self, event: &str, job_id: Option<&str>, data: &Value) {
        let Some(job_id) = job_id else {
            return;
        };
        let now = now_rfc3339();

        if event == "job.completed" {
            self.handle_completed(job_id, data, &now);
        } else {
            let updated = self.db.with_connection(|connection| -> AppResult<()> {
                match event {
                    "job.started" => {
                        job_store::mark_running(connection, job_id, &now)?;
                    }
                    "job.progress" => {
                        let progress = data.get("progress").and_then(Value::as_f64).unwrap_or(0.0);
                        let stage = data.get("stage").and_then(Value::as_str);
                        job_store::update_progress(connection, job_id, progress, stage, &now)?;
                    }
                    "job.failed" => {
                        let message = data
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("The job failed.");
                        job_store::finish(
                            connection,
                            job_id,
                            STATUS_FAILED,
                            None,
                            Some(message),
                            &now,
                        )?;
                    }
                    "job.cancelled" => {
                        job_store::finish(connection, job_id, STATUS_CANCELLED, None, None, &now)?;
                    }
                    _ => {}
                }
                Ok(())
            });

            if let Err(error) = updated {
                log::warn!("Could not persist engine event {event} for job {job_id}: {error}");
            }
        }

        if is_terminal_event(event) {
            self.clear_pending_cancel(job_id);
            if matches!(event, "job.failed" | "job.cancelled") {
                if let Ok(Some(job)) = self
                    .db
                    .with_connection(|connection| job_store::get(connection, job_id))
                {
                    if job.job_type == DETECT_SCENES {
                        if let Some(media_id) = job.media_id.as_deref() {
                            self.remove_scene_run(&job.project_id, media_id, job_id);
                        }
                    }
                }
            }
        }

        let record = self.emit_by_id(job_id);
        if is_terminal_event(event) {
            let hook = self
                .terminal_hook
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if let (Some(hook), Some(record)) = (hook, record) {
                hook(&record);
            }
        }
    }

    /// Persist structured results (transcripts, scenes) before marking the job
    /// done. If saving fails the job is reported failed instead of completed.
    fn handle_completed(&self, job_id: &str, data: &Value, now: &str) {
        let result_json = data.get("result").map(Value::to_string);

        let job = match self
            .db
            .with_connection(|connection| job_store::require(connection, job_id))
        {
            Ok(job) => job,
            Err(error) => {
                log::warn!("Could not read completed job {job_id}: {error}");
                return;
            }
        };

        let outcome = self.db.with_connection(|connection| -> AppResult<()> {
            if job.job_type == TRANSCRIBE {
                let media_id = job.media_id.as_deref().ok_or_else(|| {
                    AppError::internal("The transcription job has no media file.")
                })?;
                let result = data.get("result").ok_or_else(|| {
                    AppError::internal("The engine returned no transcription result.")
                })?;
                let parsed: TranscriptionResult =
                    serde_json::from_value(result.clone()).map_err(|error| {
                        AppError::validation(format!(
                            "The engine returned an invalid transcript: {error}"
                        ))
                    })?;

                let segments = parsed
                    .segments
                    .iter()
                    .map(|segment| {
                        if segment.start_ms < 0 || segment.end_ms < segment.start_ms {
                            return Err(AppError::validation(
                                "The engine returned an invalid transcript segment.",
                            ));
                        }
                        let confidence = segment
                            .confidence
                            .filter(|value| (0.0..=1.0).contains(value));
                        // Word timings are optional, but never stored malformed:
                        // they must be ordered, inside the segment and bounded.
                        let words: Vec<&TranscriptionWord> = segment
                            .words
                            .iter()
                            .filter(|word| {
                                word.start_ms >= segment.start_ms
                                    && word.end_ms > word.start_ms
                                    && word.end_ms <= segment.end_ms
                                    && !word.text.trim().is_empty()
                            })
                            .take(10_000)
                            .collect();
                        let words_json = if words.is_empty() {
                            None
                        } else {
                            Some(serde_json::to_string(&words)?)
                        };
                        Ok((
                            segment.start_ms,
                            segment.end_ms,
                            segment.text.clone(),
                            confidence,
                            words_json,
                        ))
                    })
                    .collect::<AppResult<Vec<_>>>()?;

                let transcript_id = Uuid::new_v4().to_string();
                transcripts::replace_for_media(
                    connection,
                    &transcripts::NewTranscript {
                        id: &transcript_id,
                        project_id: &job.project_id,
                        media_id,
                        language: parsed.language.as_deref(),
                        model_name: &parsed.model_name,
                        text: &parsed.text,
                        segments: &segments,
                        now,
                    },
                )?;
            }

            if job.job_type == DETECT_SCENES {
                let media_id = job.media_id.as_deref().ok_or_else(|| {
                    AppError::internal("The scene-detection job has no media file.")
                })?;
                let result = data
                    .get("result")
                    .ok_or_else(|| AppError::internal("The engine returned no scene result."))?;
                let parsed: SceneResult =
                    serde_json::from_value(result.clone()).map_err(|error| {
                        AppError::validation(format!(
                            "The engine returned invalid scene data: {error}"
                        ))
                    })?;
                if parsed.scenes.len() > MAX_SCENES {
                    return Err(AppError::validation(
                        "The engine returned more scenes than Shortcut can store.",
                    ));
                }

                let project_directory =
                    crate::database::projects::directory(connection, &job.project_id)
                        .map(std::path::PathBuf::from)?;
                let run_directory = project_directory
                    .join("analysis")
                    .join("scenes")
                    .join(media_id)
                    .join(job_id);

                let mut validated = Vec::with_capacity(parsed.scenes.len());
                for scene in &parsed.scenes {
                    if scene.start_ms < 0 || scene.end_ms <= scene.start_ms {
                        return Err(AppError::validation(
                            "The engine returned an invalid scene range.",
                        ));
                    }
                    let thumbnail = match &scene.thumbnail {
                        Some(name) => {
                            if !valid_scene_thumbnail(name) {
                                return Err(AppError::validation(
                                    "The engine returned an invalid scene thumbnail name.",
                                ));
                            }
                            let file = run_directory.join(name);
                            if !file.is_file() {
                                return Err(AppError::validation(format!(
                                    "The scene thumbnail {name} is missing."
                                )));
                            }
                            Some(format!("analysis/scenes/{media_id}/{job_id}/{name}"))
                        }
                        None => None,
                    };
                    let subject_x = scene
                        .subject_x
                        .filter(|value| value.is_finite())
                        .map(|value| value.clamp(0.0, 1.0));
                    let face_confidence = scene
                        .face_confidence
                        .filter(|value| value.is_finite())
                        .map(|value| value.clamp(0.0, 1.0));
                    let label = scene.label.as_deref().map(|label| {
                        label
                            .chars()
                            .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
                            .take(24)
                            .collect::<String>()
                    });
                    let filmstrip = match &scene.filmstrip {
                        Some(name) => {
                            if !valid_scene_filmstrip(name) {
                                return Err(AppError::validation(
                                    "The engine returned an invalid filmstrip name.",
                                ));
                            }
                            let file = run_directory.join(name);
                            if !file.is_file() {
                                return Err(AppError::validation(format!(
                                    "The filmstrip {name} is missing."
                                )));
                            }
                            Some(format!("analysis/scenes/{media_id}/{job_id}/{name}"))
                        }
                        None => None,
                    };

                    validated.push(crate::database::scenes::NewScene {
                        start_ms: scene.start_ms,
                        end_ms: scene.end_ms,
                        thumbnail,
                        filmstrip,
                        subject_x,
                        face_confidence,
                        label: label.filter(|label| !label.is_empty()),
                    });
                }

                crate::database::scenes::replace_for_media(connection, media_id, &validated, now)?;
            }

            if job.job_type == DETECT_HIGHLIGHTS {
                let media_id = job
                    .media_id
                    .as_deref()
                    .ok_or_else(|| AppError::internal("The highlight job has no media file."))?;
                let result = data.get("result").ok_or_else(|| {
                    AppError::internal("The engine returned no highlight result.")
                })?;
                let parsed: HighlightResult =
                    serde_json::from_value(result.clone()).map_err(|error| {
                        AppError::validation(format!(
                            "The engine returned invalid highlight data: {error}"
                        ))
                    })?;
                if parsed.candidates.len() > MAX_HIGHLIGHTS {
                    return Err(AppError::validation(
                        "The engine returned more highlights than Shortcut can store.",
                    ));
                }

                let valid = parsed
                    .candidates
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| validate_highlight(item, index))
                    .collect::<AppResult<Vec<_>>>()?;

                let rows: Vec<highlights::NewHighlight<'_>> = valid
                    .iter()
                    .map(|item| highlights::NewHighlight {
                        start_ms: item.start_ms,
                        end_ms: item.end_ms,
                        title: &item.title,
                        summary: &item.summary,
                        category: &item.category,
                        transcript_excerpt: &item.transcript_excerpt,
                        confidence: item.confidence,
                        scores_json: &item.scores_json,
                        reason: &item.reason,
                        rank: item.rank,
                    })
                    .collect();

                highlights::replace_for_media(connection, &job.project_id, media_id, &rows, now)?;
            }

            if job.job_type == RANK_HIGHLIGHTS {
                let media_id = job
                    .media_id
                    .as_deref()
                    .ok_or_else(|| AppError::internal("The ranking job has no media file."))?;
                let result = data
                    .get("result")
                    .ok_or_else(|| AppError::internal("The engine returned no ranking result."))?;
                let parsed: RankResult =
                    serde_json::from_value(result.clone()).map_err(|error| {
                        AppError::validation(format!(
                            "The engine returned an invalid ranking: {error}"
                        ))
                    })?;

                // Same deterministic ordering that built the shortlist.
                let shortlist = highlights::list_top(connection, media_id, LLM_SHORTLIST)?;
                let mut seen = std::collections::HashSet::new();
                let mut refined = Vec::new();
                for item in &parsed.ranking {
                    if !seen.insert(item.index) {
                        continue;
                    }
                    let Some(target) = shortlist.get(item.index) else {
                        continue;
                    };
                    if !item.score.is_finite() || !(0.0..=100.0).contains(&item.score) {
                        continue;
                    }
                    let title = bounded_text(&item.title, "AI title", 120)?;
                    let summary = bounded_text(&item.summary, "AI summary", 400)?;
                    let reason = bounded_text(&item.reason, "AI reason", 400)?;
                    refined.push((
                        target.id.clone(),
                        title,
                        summary,
                        reason,
                        item.score / 100.0,
                    ));
                }

                if refined.is_empty() {
                    return Err(AppError::validation(
                        "The model returned no usable ranking entries.",
                    ));
                }

                highlights::update_refined(connection, &refined)?;
            }

            job_store::finish(
                connection,
                job_id,
                STATUS_COMPLETED,
                result_json.as_deref(),
                None,
                now,
            )?;
            Ok(())
        });

        match outcome {
            Ok(()) => {
                if job.job_type == DETECT_SCENES {
                    if let Some(media_id) = job.media_id.as_deref() {
                        self.prune_scene_runs(&job.project_id, media_id, job_id);
                    }
                }
            }
            Err(error) => {
                let message =
                    format!("The job finished but its result could not be saved: {error}");
                let _ = self.db.with_connection(|connection| {
                    job_store::finish(connection, job_id, STATUS_FAILED, None, Some(&message), now)
                });
                if job.job_type == DETECT_SCENES {
                    if let Some(media_id) = job.media_id.as_deref() {
                        self.remove_scene_run(&job.project_id, media_id, job_id);
                    }
                }
            }
        }
    }

    fn scene_run_base(&self, project_id: &str, media_id: &str) -> Option<std::path::PathBuf> {
        let directory = self
            .db
            .with_connection(|connection| {
                crate::database::projects::directory(connection, project_id)
            })
            .ok()?;
        Some(
            std::path::PathBuf::from(directory)
                .join("analysis")
                .join("scenes")
                .join(media_id),
        )
    }

    /// Delete every scene run folder except `keep_job` (the run just stored).
    fn prune_scene_runs(&self, project_id: &str, media_id: &str, keep_job: &str) {
        let Some(base) = self.scene_run_base(project_id, media_id) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(&base) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || path.file_name().and_then(|name| name.to_str()) == Some(keep_job) {
                continue;
            }
            if !crate::filesystem::is_path_within(&base, &path) {
                log::warn!(
                    "Refusing to remove a scene folder outside the project: {}",
                    path.display()
                );
                continue;
            }
            if let Err(error) = std::fs::remove_dir_all(&path) {
                log::warn!(
                    "Could not remove the old scene folder {}: {error}",
                    path.display()
                );
            }
        }
    }

    /// Delete one run folder's partial thumbnails after a failure or cancel.
    /// Scenes stored by an earlier successful run keep their own folder.
    fn remove_scene_run(&self, project_id: &str, media_id: &str, job_id: &str) {
        let Some(base) = self.scene_run_base(project_id, media_id) else {
            return;
        };
        let path = base.join(job_id);
        if !path.is_dir() || !crate::filesystem::is_path_within(&base, &path) {
            return;
        }
        if let Err(error) = std::fs::remove_dir_all(&path) {
            log::warn!(
                "Could not remove the partial scene folder {}: {error}",
                path.display()
            );
        }
    }

    fn emit_by_id(&self, job_id: &str) -> Option<JobRecord> {
        match self
            .db
            .with_connection(|connection| job_store::get(connection, job_id))
        {
            Ok(Some(record)) => {
                self.emit_updated(&record);
                Some(record)
            }
            Ok(None) => {
                log::warn!("Job {job_id} disappeared before it could be emitted.");
                None
            }
            Err(error) => {
                log::warn!("Could not read job {job_id} for the UI: {error}");
                None
            }
        }
    }

    fn emit_updated(&self, record: &JobRecord) {
        if let Err(error) = self.app.emit(UPDATED_EVENT, record) {
            log::warn!("Could not emit job update: {error}");
        }
    }

    fn take_pending_cancel(&self, job_id: &str) -> bool {
        self.pending_cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(job_id)
    }

    fn clear_pending_cancel(&self, job_id: &str) {
        self.pending_cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(job_id);
    }
}

fn is_terminal_event(event: &str) -> bool {
    matches!(event, "job.completed" | "job.failed" | "job.cancelled")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::jobs::STATUS_RUNNING;

    #[test]
    fn only_real_terminal_states_are_terminal() {
        assert!(is_terminal(STATUS_COMPLETED));
        assert!(is_terminal(STATUS_FAILED));
        assert!(is_terminal(STATUS_CANCELLED));
        assert!(!is_terminal(STATUS_RUNNING));
        assert!(!is_terminal(STATUS_QUEUED));
    }

    #[test]
    fn every_supported_type_is_exposed() {
        assert_eq!(
            SUPPORTED_TYPES,
            &[
                MEDIA_FINGERPRINT,
                TRANSCRIBE,
                DETECT_SCENES,
                DETECT_HIGHLIGHTS,
                RANK_HIGHLIGHTS,
                PLAN_REFRAME
            ]
        );
    }

    #[test]
    fn accepts_only_fixed_scene_thumbnail_names() {
        assert!(valid_scene_thumbnail("scene-0000.jpg"));
        assert!(valid_scene_thumbnail("scene-0199.jpg"));
        assert!(!valid_scene_thumbnail("scene-1.jpg"));
        assert!(!valid_scene_thumbnail("scene-00001.jpg"));
        assert!(!valid_scene_thumbnail("scene-0000.png"));
        assert!(!valid_scene_thumbnail("../scene-0000.jpg"));
        assert!(!valid_scene_thumbnail(r"..\scene-0000.jpg"));
        assert!(!valid_scene_thumbnail("thumb.jpg"));
        assert!(!valid_scene_thumbnail("scene-abcd.jpg"));

        assert!(valid_scene_filmstrip("scene-0000-strip.jpg"));
        assert!(!valid_scene_filmstrip("scene-0000.jpg"));
        assert!(!valid_scene_filmstrip("scene-1-strip.jpg"));
        assert!(!valid_scene_filmstrip("../scene-0000-strip.jpg"));
        assert!(!valid_scene_filmstrip("scene-abcd-strip.jpg"));
    }
}
