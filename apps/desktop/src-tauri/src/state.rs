use std::sync::Arc;

use crate::database::Database;
use crate::jobs::JobManager;
use crate::paths::AppPaths;
use crate::process::BackendManager;

/// Shared, read-mostly application state managed by Tauri.
pub struct AppState {
    pub paths: AppPaths,
    pub db: Database,
    pub backend: Arc<BackendManager>,
    pub jobs: Arc<JobManager>,
}
