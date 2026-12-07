//! Background automation ("Automate" page).
//!
//! A single background thread watches one folder. New, stable video files are
//! recorded in `watched_files` and processed exactly once through the normal
//! pipeline in a managed "Automations" project. Depending on the settings it
//! runs immediately or only at scheduled times, then delivers the finished
//! exports to a local folder and/or YouTube.
//!
//! Nothing here runs unless the user switched background mode on, and the
//! settings are stored as one JSON value so a partial value falls back to the
//! documented defaults.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use uuid::Uuid;

use crate::database::{
    clips, exports, pipelines as pipeline_store, projects, settings, Database,
};
use crate::error::{AppError, AppResult};
use crate::media::{import, ToolPaths};
use crate::pipelines::PipelineManager;
use crate::time::now_rfc3339;

pub const SETTINGS_KEY: &str = "automation_center";
pub const YOUTUBE_KEY: &str = "youtube_credentials";
/// Name of the managed project that receives watched videos.
pub const AUTOMATION_PROJECT_NAME: &str = "Automations";
const SCAN_INTERVAL: Duration = Duration::from_secs(5);
/// A file that changed within this window may still be copying; skip it.
const SETTLE_TIME: Duration = Duration::from_secs(15);

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "mts",
    "3gp", "ogv", "mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma",
];

pub const MODE_IMMEDIATE: &str = "immediate";
pub const MODE_SCHEDULED: &str = "scheduled";
pub const OUTPUT_LOCAL: &str = "local";
pub const OUTPUT_YOUTUBE: &str = "youtube";
pub const OUTPUT_INSTAGRAM: &str = "instagram";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleEntry {
    pub id: String,
    /// Local time as "HH:MM".
    pub time: String,
    /// Videos one scheduled run may process.
    pub max_videos: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutomationCenterSettings {
    pub background_enabled: bool,
    pub watch_folder: Option<String>,
    pub mode: String,
    pub schedules: Vec<ScheduleEntry>,
    pub output_kind: String,
    pub local_output_folder: Option<String>,
    pub youtube_privacy: String,
}

impl Default for AutomationCenterSettings {
    fn default() -> Self {
        Self {
            background_enabled: false,
            watch_folder: None,
            mode: MODE_IMMEDIATE.to_string(),
            schedules: Vec::new(),
            output_kind: OUTPUT_LOCAL.to_string(),
            local_output_folder: None,
            youtube_privacy: "private".to_string(),
        }
    }
}

fn valid_time(value: &str) -> bool {
    let Some((hours, minutes)) = value.split_once(':') else {
        return false;
    };
    if hours.len() != 2 || minutes.len() != 2 {
        return false;
    }
    match (hours.parse::<u32>(), minutes.parse::<u32>()) {
        (Ok(hours), Ok(minutes)) => hours < 24 && minutes < 60,
        _ => false,
    }
}

impl AutomationCenterSettings {
    pub fn validate(&self) -> AppResult<()> {
        if !matches!(self.mode.as_str(), MODE_IMMEDIATE | MODE_SCHEDULED) {
            return Err(AppError::validation("Unknown automation mode."));
        }
        if !matches!(
            self.output_kind.as_str(),
            OUTPUT_LOCAL | OUTPUT_YOUTUBE | OUTPUT_INSTAGRAM
        ) {
            return Err(AppError::validation("Unknown output destination."));
        }
        if !matches!(self.youtube_privacy.as_str(), "private" | "unlisted" | "public") {
            return Err(AppError::validation("Unknown YouTube privacy setting."));
        }
        if self.schedules.len() > 24 {
            return Err(AppError::validation(
                "At most 24 scheduled times can be configured.",
            ));
        }
        for schedule in &self.schedules {
            if !valid_time(&schedule.time) {
                return Err(AppError::validation(format!(
                    "Invalid time '{}'. Use HH:MM, for example 03:00.",
                    schedule.time
                )));
            }
            if !(1..=50).contains(&schedule.max_videos) {
                return Err(AppError::validation(
                    "A scheduled run can process between 1 and 50 videos.",
                ));
            }
        }
        if let Some(folder) = &self.watch_folder {
            let path = Path::new(folder);
            if !path.is_absolute() || !path.is_dir() {
                return Err(AppError::validation(
                    "The watch folder does not exist. Choose it again.",
                ));
            }
        }
        if let Some(folder) = &self.local_output_folder {
            let path = Path::new(folder);
            if !path.is_absolute() || !path.is_dir() {
                return Err(AppError::validation(
                    "The output folder does not exist. Choose it again.",
                ));
            }
        }
        if self.mode == MODE_SCHEDULED && self.schedules.is_empty() {
            return Err(AppError::validation(
                "Add at least one scheduled time, or switch to immediate processing.",
            ));
        }
        Ok(())
    }

    pub fn load(connection: &rusqlite::Connection) -> AppResult<Self> {
        match settings::get(connection, SETTINGS_KEY)? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(Self::default()),
        }
    }

    pub fn save(&self, connection: &rusqlite::Connection, now: &str) -> AppResult<()> {
        self.validate()?;
        let raw = serde_json::to_string(self)?;
        settings::set(connection, SETTINGS_KEY, &raw, now)
    }
}

/// OAuth credentials for the user's own Google Cloud project. They are stored
/// in the local application database, never sent anywhere but Google's token
/// endpoint and the YouTube upload API.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct YouTubeCredentials {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
}

impl YouTubeCredentials {
    pub fn is_complete(&self) -> bool {
        !self.client_id.trim().is_empty()
            && !self.client_secret.trim().is_empty()
            && !self.refresh_token.trim().is_empty()
    }

    pub fn load(connection: &rusqlite::Connection) -> AppResult<Self> {
        match settings::get(connection, YOUTUBE_KEY)? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(Self::default()),
        }
    }

    pub fn save(&self, connection: &rusqlite::Connection, now: &str) -> AppResult<()> {
        settings::set(connection, YOUTUBE_KEY, &serde_json::to_string(self)?, now)
    }
}

// ============================================================
// YouTube
// ============================================================

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const CHANNELS_URL: &str =
    "https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true";
const UPLOAD_URL: &str =
    "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status";

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .new_agent()
}

/// Exchange the stored refresh token for a short-lived access token.
pub fn youtube_access_token(credentials: &YouTubeCredentials) -> AppResult<String> {
    if !credentials.is_complete() {
        return Err(AppError::validation(
            "Connect YouTube first: client id, client secret and refresh token are required.",
        ));
    }
    let body = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        percent_encode(credentials.client_id.trim()),
        percent_encode(credentials.client_secret.trim()),
        percent_encode(credentials.refresh_token.trim()),
    );
    let mut response = agent()
        .post(TOKEN_URL)
        .header("content-type", "application/x-www-form-urlencoded")
        .send(body)
        .map_err(|error| AppError::internal(format!("Google rejected the credentials: {error}")))?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| AppError::internal(format!("Could not read the token answer: {error}")))?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    value
        .get("access_token")
        .and_then(|token| token.as_str())
        .map(str::to_string)
        .ok_or_else(|| {
            let detail = value
                .get("error_description")
                .and_then(|error| error.as_str())
                .unwrap_or("no access token was returned");
            AppError::validation(format!("Google did not grant access: {detail}"))
        })
}

/// The channel the credentials belong to, or an error the UI can show.
pub fn youtube_channel(access_token: &str) -> AppResult<String> {
    let mut response = agent()
        .get(CHANNELS_URL)
        .header("authorization", &format!("Bearer {access_token}"))
        .call()
        .map_err(|error| AppError::internal(format!("Could not read the YouTube channel: {error}")))?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| AppError::internal(format!("Could not read the channel answer: {error}")))?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    value
        .get("items")
        .and_then(|items| items.as_array())
        .and_then(|items| items.first())
        .and_then(|item| item.get("snippet"))
        .and_then(|snippet| snippet.get("title"))
        .and_then(|title| title.as_str())
        .map(str::to_string)
        .ok_or_else(|| {
            AppError::validation(
                "The Google account has no YouTube channel, or the token lacks the YouTube scope.",
            )
        })
}

fn yt_title(raw: &str) -> String {
    let cleaned: String = raw
        .replace(['<', '>'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut title: String = cleaned.chars().take(100).collect();
    if title.is_empty() {
        title = "Shortcut clip".to_string();
    }
    title
}

/// Upload one MP4 with the resumable protocol and return the video id.
pub fn youtube_upload(
    access_token: &str,
    file: &Path,
    title: &str,
    description: &str,
    privacy: &str,
) -> AppResult<String> {
    let length = std::fs::metadata(file)
        .map_err(|error| AppError::internal(format!("Could not read {file:?}: {error}")))?
        .len();
    if length == 0 {
        return Err(AppError::validation("The export file is empty."));
    }
    let metadata = serde_json::json!({
        "snippet": {
            "title": yt_title(title),
            "description": description.chars().take(4000).collect::<String>(),
            "categoryId": "22"
        },
        "status": { "privacyStatus": privacy }
    });

    let http = agent();
    let response = http
        .post(UPLOAD_URL)
        .header("authorization", &format!("Bearer {access_token}"))
        .header("content-type", "application/json; charset=UTF-8")
        .header("x-upload-content-length", &length.to_string())
        .header("x-upload-content-type", "video/mp4")
        .send(metadata.to_string())
        .map_err(|error| AppError::internal(format!("YouTube refused the upload: {error}")))?;

    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
        .ok_or_else(|| {
            AppError::internal("YouTube did not return an upload location.")
        })?;

    let bytes = std::fs::read(file)
        .map_err(|error| AppError::internal(format!("Could not read {file:?}: {error}")))?;
    let mut uploaded = http
        .put(&location)
        .header("authorization", &format!("Bearer {access_token}"))
        .header("content-type", "video/mp4")
        .send(&bytes[..])
        .map_err(|error| AppError::internal(format!("The upload failed: {error}")))?;
    let text = uploaded
        .body_mut()
        .read_to_string()
        .map_err(|error| AppError::internal(format!("Could not read the upload answer: {error}")))?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    value
        .get("id")
        .and_then(|id| id.as_str())
        .map(str::to_string)
        .ok_or_else(|| AppError::internal(format!("YouTube returned no video id: {text}")))
}

// ============================================================
// Watch folder
// ============================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFileRecord {
    pub id: String,
    pub path: String,
    pub status: String,
    pub clips_saved: i64,
    pub error_message: Option<String>,
    pub discovered_at: String,
    pub processed_at: Option<String>,
}

fn map_watched(row: &rusqlite::Row<'_>) -> rusqlite::Result<WatchedFileRecord> {
    Ok(WatchedFileRecord {
        id: row.get("id")?,
        path: row.get("path")?,
        status: row.get("status")?,
        clips_saved: row.get("clips_saved")?,
        error_message: row.get("error_message")?,
        discovered_at: row.get("discovered_at")?,
        processed_at: row.get("processed_at")?,
    })
}

pub fn list_watched(db: &Database, limit: i64) -> AppResult<Vec<WatchedFileRecord>> {
    db.with_connection(|connection| {
        let mut statement = connection.prepare(
            "SELECT id, path, status, clips_saved, error_message, discovered_at, processed_at
             FROM watched_files ORDER BY discovered_at DESC LIMIT ?1",
        )?;
        let rows = statement
            .query_map([limit], map_watched)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

fn watched_exists(connection: &rusqlite::Connection, path: &str) -> AppResult<bool> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM watched_files WHERE path = ?1",
        [path],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn insert_watched(
    connection: &rusqlite::Connection,
    path: &str,
    size: u64,
    modified: &str,
    now: &str,
) -> AppResult<()> {
    connection.execute(
        "INSERT INTO watched_files (id, path, size_bytes, modified_at, status, discovered_at)
         VALUES (?1, ?2, ?3, ?4, 'pending', ?5)",
        rusqlite::params![Uuid::new_v4().to_string(), path, size as i64, modified, now],
    )?;
    Ok(())
}

fn next_pending(connection: &rusqlite::Connection) -> AppResult<Option<WatchedFileRecord>> {
    let mut statement = connection.prepare(
        "SELECT id, path, status, clips_saved, error_message, discovered_at, processed_at
         FROM watched_files WHERE status = 'pending' ORDER BY discovered_at ASC LIMIT 1",
    )?;
    let mut rows = statement.query_map([], map_watched)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

fn mark_failed(connection: &rusqlite::Connection, id: &str, message: &str, now: &str) -> AppResult<()> {
    connection.execute(
        "UPDATE watched_files SET status = 'failed', error_message = ?1, processed_at = ?2
         WHERE id = ?3",
        rusqlite::params![message, now, id],
    )?;
    Ok(())
}

/// One background thread owns discovery, scheduling and delivery.
pub struct AutomationCenter {
    app: AppHandle,
    db: Database,
    pipelines: Arc<PipelineManager>,
    projects_root: PathBuf,
    /// Last minute each schedule fired: schedule id -> "YYYY-MM-DD HH:MM".
    last_runs: Mutex<HashMap<String, String>>,
}

impl AutomationCenter {
    pub fn start(
        app: AppHandle,
        db: Database,
        pipelines: Arc<PipelineManager>,
        projects_root: PathBuf,
    ) -> Arc<Self> {
        let center = Arc::new(Self {
            app,
            db,
            pipelines,
            projects_root,
            last_runs: Mutex::new(HashMap::new()),
        });
        let worker = Arc::clone(&center);
        std::thread::Builder::new()
            .name("shortcut-automation".to_string())
            .spawn(move || worker.run_forever())
            .map_err(|error| log::warn!("Could not start the automation worker: {error}"))
            .ok();
        center
    }

    fn settings(&self) -> AutomationCenterSettings {
        self.db
            .with_connection(AutomationCenterSettings::load)
            .unwrap_or_default()
    }

    pub fn background_enabled(&self) -> bool {
        self.settings().background_enabled
    }

    /// Scan the watch folder right now (the "Scan now" button). Returns the
    /// number of files still waiting to be processed.
    pub fn scan_now(&self) -> AppResult<usize> {
        let settings = self.settings();
        let Some(folder) = settings.watch_folder else {
            return Ok(0);
        };
        self.discover(Path::new(&folder))?;
        self.db.with_connection(|connection| {
            let pending: i64 = connection.query_row(
                "SELECT COUNT(*) FROM watched_files WHERE status = 'pending'",
                [],
                |row| row.get(0),
            )?;
            Ok(pending as usize)
        })
    }

    fn run_forever(&self) {
        loop {
            std::thread::sleep(SCAN_INTERVAL);
            if let Err(error) = self.tick() {
                log::warn!("Automation tick failed: {error}");
            }
        }
    }

    fn tick(&self) -> AppResult<()> {
        let settings = self.settings();
        if !settings.background_enabled {
            return Ok(());
        }

        if let Some(folder) = &settings.watch_folder {
            self.discover(Path::new(folder))?;
        }

        if settings.mode == MODE_IMMEDIATE {
            self.process_pending(1)?;
        } else {
            let now = chrono::Local::now();
            let stamp = now.format("%Y-%m-%d %H:%M").to_string();
            let clock = now.format("%H:%M").to_string();
            for schedule in &settings.schedules {
                if schedule.time != clock {
                    continue;
                }
                let should_run = {
                    let mut last = self
                        .last_runs
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    match last.get(&schedule.id) {
                        Some(previous) if previous == &stamp => false,
                        _ => {
                            last.insert(schedule.id.clone(), stamp.clone());
                            true
                        }
                    }
                };
                if should_run {
                    log::info!("Scheduled automation run at {clock}.");
                    self.process_pending(schedule.max_videos)?;
                }
            }
        }

        self.poll_runs(&settings)
    }

    fn discover(&self, folder: &Path) -> AppResult<()> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                log::warn!("Could not read the watch folder {folder:?}: {error}");
                return Ok(());
            }
        };
        let now = now_rfc3339();

        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = entry.metadata() else { continue };
            if !metadata.is_file() {
                continue;
            }
            let extension = path
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if !VIDEO_EXTENSIONS.contains(&extension.as_str()) {
                continue;
            }
            // Wait until the copy has settled before treating it as complete.
            if let Ok(modified) = metadata.modified() {
                if SystemTime::now()
                    .duration_since(modified)
                    .map(|age| age < SETTLE_TIME)
                    .unwrap_or(false)
                {
                    continue;
                }
            }

            let path_string = path.to_string_lossy().into_owned();
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs().to_string())
                .unwrap_or_default();
            self.db.with_connection(|connection| {
                if watched_exists(connection, &path_string)? {
                    return Ok(());
                }
                insert_watched(connection, &path_string, metadata.len(), &modified, &now)
            })?;
        }
        Ok(())
    }

    /// Find or create the managed project that receives watched videos.
    fn automation_project(&self) -> AppResult<projects::Project> {
        let existing = self
            .db
            .with_connection(projects::list)?
            .into_iter()
            .find(|project| project.name == AUTOMATION_PROJECT_NAME);
        if let Some(project) = existing {
            return Ok(project);
        }
        crate::commands::projects::create_project_inner(
            AUTOMATION_PROJECT_NAME,
            Some(
                "Videos imported and processed automatically from the watch folder.".to_string(),
            ),
            None,
            &self.db,
            &self.projects_root,
        )
    }

    fn process_pending(&self, limit: i64) -> AppResult<()> {
        let project = match self.automation_project() {
            Ok(project) => project,
            Err(error) => {
                log::warn!("Could not open the Automations project: {error}");
                return Ok(());
            }
        };

        for _ in 0..limit.max(1) {
            let active = self.db.with_connection(|connection| {
                pipeline_store::has_active_for_project(connection, &project.id)
            })?;
            if active {
                break;
            }
            let Some(row) = self.db.with_connection(next_pending)? else {
                break;
            };

            let outcome = self.start_one(&project, &row);
            if let Err(error) = outcome {
                let now = now_rfc3339();
                log::warn!("Automation could not process {}: {error}", row.path);
                self.db.with_connection(|connection| {
                    mark_failed(connection, &row.id, &error.to_string(), &now)
                })?;
            }
        }
        Ok(())
    }

    fn start_one(
        &self,
        project: &projects::Project,
        row: &WatchedFileRecord,
    ) -> AppResult<()> {
        let tools = ToolPaths::resolve(&self.app)?;
        let now = now_rfc3339();
        let record = import::import(&self.db, &tools, &project.id, &row.path, &now)?;
        let run = self.pipelines.start(&project.id, &record.id)?;

        self.db.with_connection(|connection| {
            connection.execute(
                "UPDATE watched_files
                 SET status = 'processing', pipeline_id = ?1, project_id = ?2, media_id = ?3
                 WHERE id = ?4",
                rusqlite::params![run.id, project.id, record.id, row.id],
            )?;
            Ok(())
        })?;
        log::info!("Automation started a run for {}", row.path);
        Ok(())
    }

    /// Finish delivered runs and deliver exports of completed ones.
    fn poll_runs(&self, settings: &AutomationCenterSettings) -> AppResult<()> {
        let processing = self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, path, status, clips_saved, error_message, discovered_at, processed_at,
                        pipeline_id, project_id, media_id
                 FROM watched_files WHERE status = 'processing'",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>("id")?,
                    row.get::<_, Option<String>>("pipeline_id")?,
                    row.get::<_, Option<String>>("project_id")?,
                    row.get::<_, Option<String>>("media_id")?,
                ))
            })?;
            let mut result = Vec::new();
            for row in rows {
                result.push(row?);
            }
            Ok(result)
        })?;

        for (id, pipeline_id, project_id, media_id) in processing {
            let (Some(pipeline_id), Some(project_id), Some(media_id)) =
                (pipeline_id, project_id, media_id)
            else {
                continue;
            };
            let record = self.db.with_connection(|connection| {
                pipeline_store::get(connection, &pipeline_id)
            })?;
            let Some(record) = record else { continue };

            let now = now_rfc3339();
            match record.status.as_str() {
                pipeline_store::STATUS_RUNNING => {}
                pipeline_store::STATUS_COMPLETED => {
                    let delivered = self
                        .deliver(settings, &project_id, &media_id)
                        .unwrap_or_else(|error| {
                            log::warn!("Could not deliver automation exports: {error}");
                            0
                        });
                    self.db.with_connection(|connection| {
                        connection.execute(
                            "UPDATE watched_files
                             SET status = 'completed', clips_saved = ?1, processed_at = ?2
                             WHERE id = ?3",
                            rusqlite::params![delivered as i64, now, id],
                        )?;
                        Ok(())
                    })?;
                }
                _ => {
                    let message = record
                        .error_message
                        .unwrap_or_else(|| format!("The run ended as {}.", record.status));
                    self.db.with_connection(|connection| {
                        mark_failed(connection, &id, &message, &now)
                    })?;
                }
            }
        }
        Ok(())
    }

    /// Copy finished exports to the chosen folder and/or upload them.
    fn deliver(
        &self,
        settings: &AutomationCenterSettings,
        project_id: &str,
        media_id: &str,
    ) -> AppResult<usize> {
        let exported = self.db.with_connection(|connection| {
            let media_clips: HashSet<String> = clips::list(connection, project_id)?
                .into_iter()
                .filter(|clip| clip.media_id.as_deref() == Some(media_id))
                .map(|clip| clip.id)
                .collect();
            Ok::<Vec<exports::ExportRecord>, AppError>(
                exports::list_by_project(connection, project_id)?
                    .into_iter()
                    .filter(|export| {
                        export.status == exports::STATUS_COMPLETED
                            && media_clips.contains(&export.clip_id)
                            && export.output_path.is_some()
                    })
                    .collect(),
            )
        })?;

        if exported.is_empty() {
            return Ok(0);
        }

        let mut delivered = 0;
        for export in exported {
            let Some(output_path) = export.output_path.as_deref() else {
                continue;
            };
            let source = PathBuf::from(output_path);
            if !source.is_file() {
                continue;
            }

            if settings.output_kind == OUTPUT_LOCAL {
                if let Some(folder) = &settings.local_output_folder {
                    let destination = Path::new(folder).join(
                        source
                            .file_name()
                            .unwrap_or_else(|| std::ffi::OsStr::new("clip.mp4")),
                    );
                    if !destination.exists() {
                        std::fs::copy(&source, &destination)?;
                        delivered += 1;
                    }
                }
            } else if settings.output_kind == OUTPUT_YOUTUBE {
                let credentials = self
                    .db
                    .with_connection(YouTubeCredentials::load)?;
                if !credentials.is_complete() {
                    return Err(AppError::validation(
                        "YouTube output is selected but no credentials are saved.",
                    ));
                }
                let token = youtube_access_token(&credentials)?;
                let title = source
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Shortcut clip".to_string());
                youtube_upload(
                    &token,
                    &source,
                    &title,
                    "Created with Shortcut.",
                    &settings.youtube_privacy,
                )?;
                delivered += 1;
            }
            // Instagram is a placeholder until its API is wired.
        }
        Ok(delivered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::schema;

    fn connection() -> rusqlite::Connection {
        let mut connection = rusqlite::Connection::open_in_memory().expect("in-memory db");
        schema::migrate(&mut connection).expect("migrate");
        connection
    }

    #[test]
    fn defaults_are_the_documented_ones() {
        let settings = AutomationCenterSettings::default();
        assert!(!settings.background_enabled);
        assert_eq!(settings.mode, MODE_IMMEDIATE);
        assert_eq!(settings.output_kind, OUTPUT_LOCAL);
        assert_eq!(settings.youtube_privacy, "private");
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn saves_and_loads_round_trip() {
        let connection = connection();
        let settings = AutomationCenterSettings {
            background_enabled: true,
            mode: MODE_SCHEDULED.to_string(),
            schedules: vec![ScheduleEntry {
                id: "s1".to_string(),
                time: "03:00".to_string(),
                max_videos: 5,
            }],
            ..Default::default()
        };
        settings.save(&connection, "t1").expect("save");
        assert_eq!(
            AutomationCenterSettings::load(&connection).expect("load"),
            settings
        );
    }

    #[test]
    fn rejects_invalid_values() {
        for bad in [
            AutomationCenterSettings {
                mode: "sometimes".to_string(),
                ..Default::default()
            },
            AutomationCenterSettings {
                output_kind: "tiktok".to_string(),
                ..Default::default()
            },
            AutomationCenterSettings {
                mode: MODE_SCHEDULED.to_string(),
                schedules: vec![ScheduleEntry {
                    id: "s".to_string(),
                    time: "25:00".to_string(),
                    max_videos: 3,
                }],
                ..Default::default()
            },
            AutomationCenterSettings {
                mode: MODE_SCHEDULED.to_string(),
                schedules: vec![ScheduleEntry {
                    id: "s".to_string(),
                    time: "03:00".to_string(),
                    max_videos: 0,
                }],
                ..Default::default()
            },
            AutomationCenterSettings {
                youtube_privacy: "everyone".to_string(),
                ..Default::default()
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn scheduled_mode_requires_a_time() {
        let settings = AutomationCenterSettings {
            mode: MODE_SCHEDULED.to_string(),
            ..Default::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn credentials_are_only_complete_when_all_fields_are_set() {
        let mut credentials = YouTubeCredentials::default();
        assert!(!credentials.is_complete());
        credentials.client_id = "id".to_string();
        credentials.client_secret = "secret".to_string();
        assert!(!credentials.is_complete());
        credentials.refresh_token = "token".to_string();
        assert!(credentials.is_complete());
    }

    #[test]
    fn watched_files_are_recorded_once() {
        let connection = connection();
        insert_watched(&connection, "C:/videos/a.mp4", 10, "1", "t1").expect("insert");
        assert!(watched_exists(&connection, "C:/videos/a.mp4").expect("exists"));
        assert!(!watched_exists(&connection, "C:/videos/b.mp4").expect("missing"));
        let pending = next_pending(&connection).expect("query").expect("row");
        assert_eq!(pending.path, "C:/videos/a.mp4");
    }
}
