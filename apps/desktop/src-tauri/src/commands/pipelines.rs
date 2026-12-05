use tauri::State;

use crate::automation::AutomationSettings;
use crate::database::pipelines::PipelineRecord;
use crate::error::AppResult;
use crate::state::AppState;
use crate::time::now_rfc3339;

#[tauri::command]
pub fn list_pipelines(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<Vec<PipelineRecord>> {
    state.pipelines.list(&project_id)
}

#[tauri::command]
pub fn start_pipeline(
    state: State<'_, AppState>,
    project_id: String,
    media_id: String,
) -> AppResult<PipelineRecord> {
    state.pipelines.start(&project_id, &media_id)
}

#[tauri::command]
pub fn cancel_pipeline(
    state: State<'_, AppState>,
    pipeline_id: String,
) -> AppResult<PipelineRecord> {
    state.pipelines.cancel(&pipeline_id)
}

#[tauri::command]
pub fn get_automation_settings(state: State<'_, AppState>) -> AppResult<AutomationSettings> {
    state.db.with_connection(AutomationSettings::load)
}

#[tauri::command]
pub fn set_automation_settings(
    state: State<'_, AppState>,
    input: AutomationSettings,
) -> AppResult<AutomationSettings> {
    let now = now_rfc3339();
    state
        .db
        .with_connection(|connection| input.save(connection, &now))?;
    Ok(input)
}
