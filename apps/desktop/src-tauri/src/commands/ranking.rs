use tauri::State;

use crate::error::AppResult;
use crate::jobs::LlmStatus;
use crate::state::AppState;

#[tauri::command]
pub fn get_llm_status(state: State<'_, AppState>) -> LlmStatus {
    state.jobs.llm_status()
}

#[tauri::command]
pub fn set_llm_ranking_enabled(state: State<'_, AppState>, enabled: bool) -> AppResult<LlmStatus> {
    state.jobs.set_llm_ranking_enabled(enabled)
}
