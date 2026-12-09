//! User-facing automation settings.
//!
//! Stored as one JSON value in `application_settings` so a partial or unknown
//! value falls back to defaults instead of breaking the app.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::database::{clips, settings};
use crate::error::{AppError, AppResult};

pub const SETTINGS_KEY: &str = "automation_settings";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutomationSettings {
    /// Start the pipeline as soon as a video is imported.
    pub auto_run_on_import: bool,
    /// Render the created clips after captions.
    pub auto_export: bool,
    /// How many highlight clips to create (1-10).
    pub draft_clips: i64,
    pub aspect_ratio: String,
    pub crop_mode: String,
    /// Shortest clip the analysis may produce, in milliseconds.
    pub min_clip_ms: i64,
    /// Longest clip the analysis may produce, in milliseconds.
    pub max_clip_ms: i64,
}

impl Default for AutomationSettings {
    fn default() -> Self {
        Self {
            auto_run_on_import: true,
            auto_export: true,
            draft_clips: 3,
            // Blur fill keeps the whole frame visible instead of cutting most
            // of a landscape recording away for a vertical export.
            aspect_ratio: "9:16".to_string(),
            crop_mode: "blur".to_string(),
            min_clip_ms: 5_000,
            max_clip_ms: 60_000,
        }
    }
}

impl AutomationSettings {
    pub fn validate(&self) -> AppResult<()> {
        if !(1..=10).contains(&self.draft_clips) {
            return Err(AppError::validation(
                "Draft clips must be between 1 and 10.",
            ));
        }
        if !clips::ASPECT_RATIOS.contains(&self.aspect_ratio.as_str()) {
            return Err(AppError::validation(format!(
                "Unsupported aspect ratio: {}",
                self.aspect_ratio
            )));
        }
        if !clips::CROP_MODES.contains(&self.crop_mode.as_str()) {
            return Err(AppError::validation(format!(
                "Unsupported crop mode: {}",
                self.crop_mode
            )));
        }
        if self.min_clip_ms < 1_000 {
            return Err(AppError::validation(
                "The shortest clip must be at least 1 second.",
            ));
        }
        if self.max_clip_ms > 600_000 {
            return Err(AppError::validation(
                "The longest clip can be at most 10 minutes.",
            ));
        }
        if self.min_clip_ms >= self.max_clip_ms {
            return Err(AppError::validation(
                "The shortest clip must be shorter than the longest clip.",
            ));
        }
        Ok(())
    }

    pub fn load(connection: &Connection) -> AppResult<Self> {
        match settings::get(connection, SETTINGS_KEY)? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(Self::default()),
        }
    }

    pub fn save(&self, connection: &Connection, now: &str) -> AppResult<()> {
        self.validate()?;
        let raw = serde_json::to_string(self)?;
        settings::set(connection, SETTINGS_KEY, &raw, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::schema;

    fn connection() -> Connection {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        schema::migrate(&mut connection).expect("migrate");
        connection
    }

    #[test]
    fn defaults_are_the_documented_ones() {
        let settings = AutomationSettings::default();
        assert!(settings.auto_run_on_import);
        assert!(settings.auto_export);
        assert_eq!(settings.draft_clips, 3);
        assert_eq!(settings.aspect_ratio, "9:16");
        // Blur fill is the default so a landscape video is not cut down.
        assert_eq!(settings.crop_mode, "blur");
        assert_eq!(settings.min_clip_ms, 5_000);
        assert_eq!(settings.max_clip_ms, 60_000);
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn saves_and_loads_round_trip() {
        let connection = connection();
        let settings = AutomationSettings {
            auto_run_on_import: false,
            auto_export: false,
            draft_clips: 5,
            aspect_ratio: "1:1".to_string(),
            crop_mode: "top".to_string(),
            min_clip_ms: 8_000,
            max_clip_ms: 30_000,
        };
        settings.save(&connection, "t1").expect("save");
        assert_eq!(
            AutomationSettings::load(&connection).expect("load"),
            settings
        );
    }

    #[test]
    fn corrupt_values_fall_back_to_defaults() {
        let connection = connection();
        settings::set(&connection, SETTINGS_KEY, "{not json", "t1").expect("set");
        assert_eq!(
            AutomationSettings::load(&connection).expect("load"),
            AutomationSettings::default()
        );
    }

    #[test]
    fn rejects_out_of_range_values() {
        let connection = connection();
        for bad in [
            AutomationSettings {
                draft_clips: 0,
                ..Default::default()
            },
            AutomationSettings {
                draft_clips: 11,
                ..Default::default()
            },
            AutomationSettings {
                aspect_ratio: "3:2".to_string(),
                ..Default::default()
            },
            AutomationSettings {
                crop_mode: "middle".to_string(),
                ..Default::default()
            },
            AutomationSettings {
                min_clip_ms: 500,
                ..Default::default()
            },
            AutomationSettings {
                min_clip_ms: 10_000,
                max_clip_ms: 10_000,
                ..Default::default()
            },
            AutomationSettings {
                max_clip_ms: 700_000,
                ..Default::default()
            },
        ] {
            assert!(bad.save(&connection, "t1").is_err());
        }
    }
}
