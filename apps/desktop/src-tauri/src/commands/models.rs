use serde::Serialize;
use tauri::State;

use crate::database::settings;
use crate::error::{AppError, AppResult};
use crate::hardware::{self, HardwareProfile, ModelCompatibility};
use crate::models::{self, ModelStatus};
use crate::ollama::{self, OllamaStatus};
use crate::state::AppState;
use crate::time::now_rfc3339;

const OLLAMA_PREFIX: &str = "ollama:";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPreferences {
    pub speech_model_id: String,
    pub ranker_model_id: String,
    pub use_gpu: bool,
    pub hardware: HardwareProfile,
    pub ollama: OllamaStatus,
    pub compatibility: Vec<ModelCompatibility>,
}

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

/// Everything the model screen needs: current choices, detected hardware, the
/// local Ollama server and a compatibility rating for every catalog model.
#[tauri::command]
pub fn get_model_preferences(state: State<'_, AppState>) -> ModelPreferences {
    let profile = hardware::profile();
    let compatibility = models::MODELS
        .iter()
        .map(|model| hardware::evaluate(model, &profile))
        .collect();

    ModelPreferences {
        speech_model_id: state.jobs.selected_speech_model().id.to_string(),
        ranker_model_id: state.jobs.selected_ranker_choice(),
        use_gpu: state.jobs.use_gpu(),
        hardware: profile,
        ollama: ollama::list(),
        compatibility,
    }
}

#[tauri::command]
pub fn get_hardware_profile() -> HardwareProfile {
    hardware::profile()
}

#[tauri::command]
pub fn list_ollama_models() -> OllamaStatus {
    ollama::list()
}

#[tauri::command]
pub fn set_speech_model(state: State<'_, AppState>, model_id: String) -> AppResult<()> {
    let model = models::definition(&model_id)
        .ok_or_else(|| AppError::not_found(format!("Unknown model: {model_id}")))?;
    if model.category != models::CATEGORY_SPEECH {
        return Err(AppError::validation(format!(
            "{} is not a speech model.",
            model.label
        )));
    }
    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        settings::set(connection, settings::SPEECH_MODEL, &model_id, &now)
    })?;
    Ok(())
}

#[tauri::command]
pub fn set_ranker_model(state: State<'_, AppState>, model_id: String) -> AppResult<()> {
    if let Some(name) = model_id.strip_prefix(OLLAMA_PREFIX) {
        let status = ollama::list();
        if !status.available {
            return Err(AppError::validation(status.message.unwrap_or_else(|| {
                "Ollama is not running on this PC.".to_string()
            })));
        }
        if !status.models.iter().any(|model| model.name == name) {
            return Err(AppError::not_found(format!(
                "Ollama has no model called {name}. Pull it in Ollama first."
            )));
        }
    } else {
        let model = models::definition(&model_id)
            .ok_or_else(|| AppError::not_found(format!("Unknown model: {model_id}")))?;
        if model.category != models::CATEGORY_RANKER {
            return Err(AppError::validation(format!(
                "{} is not a ranking model.",
                model.label
            )));
        }
    }

    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        settings::set(connection, settings::RANKER_MODEL, &model_id, &now)
    })?;
    Ok(())
}

#[tauri::command]
pub fn set_use_gpu(state: State<'_, AppState>, enabled: bool) -> AppResult<()> {
    let now = now_rfc3339();
    state.db.with_connection(|connection| {
        settings::set(
            connection,
            settings::USE_GPU,
            if enabled { "true" } else { "false" },
            &now,
        )
    })?;
    Ok(())
}
