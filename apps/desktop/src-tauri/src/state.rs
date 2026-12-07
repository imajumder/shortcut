use std::sync::Arc;

use tauri::AppHandle;

use crate::automation_center::AutomationCenter;
use crate::database::Database;
use crate::jobs::JobManager;
use crate::models::ModelManager;
use crate::paths::AppPaths;
use crate::pipelines::PipelineManager;
use crate::process::BackendManager;
use crate::render::ExportManager;

/// Shared, read-mostly application state managed by Tauri.
pub struct AppState {
    pub app_handle: AppHandle,
    pub paths: AppPaths,
    pub db: Database,
    pub backend: Arc<BackendManager>,
    pub jobs: Arc<JobManager>,
    pub exports: Arc<ExportManager>,
    pub models: Arc<ModelManager>,
    pub pipelines: Arc<PipelineManager>,
    pub automation: Arc<AutomationCenter>,
}
