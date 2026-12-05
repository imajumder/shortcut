use tauri::State;

use crate::error::AppResult;
use crate::models::ModelStatus;
use crate::state::AppState;

#[tauri::command]
pub fn list_models(state: State<'_, AppState>) -> Vec<ModelStatus> {
    state.models.list()
}

#[tauri::command]
pub fn install_model(state: State<'_, AppState>, model_id: String) -> AppResult<ModelStatus> {
    state.models.install(&model_id)
}

#[tauri::command]
pub fn cancel_model_install(
    state: State<'_, AppState>,
    model_id: String,
) -> AppResult<ModelStatus> {
    state.models.cancel(&model_id)
}

#[tauri::command]
pub fn remove_model(state: State<'_, AppState>, model_id: String) -> AppResult<ModelStatus> {
    state.models.remove(&model_id)
}
