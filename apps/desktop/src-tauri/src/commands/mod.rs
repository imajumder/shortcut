pub mod app_info;
pub mod media;
pub mod projects;
pub mod system;

use chrono::{SecondsFormat, Utc};

/// Single timestamp format for database rows and manifests.
pub(crate) fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
