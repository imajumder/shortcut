//! Minimal, read-only helpers for a locally running Ollama server.
//!
//! Ollama is entirely optional: when it is not installed the app keeps using
//! the built-in llama.cpp models. Nothing is installed or pulled behind the
//! user's back, and a missing server is reported as unavailable instead of
//! being treated as an error.

use std::time::Duration;

use serde::{Deserialize, Serialize};

const BASE_URL: &str = "http://127.0.0.1:11434";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModel {
    pub name: String,
    pub size_bytes: u64,
    pub parameter_size: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaStatus {
    pub available: bool,
    pub message: Option<String>,
    pub models: Vec<OllamaModel>,
}

#[derive(Debug, Deserialize)]
struct TagsResponse {
    #[serde(default)]
    models: Vec<TagEntry>,
}

#[derive(Debug, Deserialize)]
struct TagEntry {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    details: TagDetails,
}

#[derive(Debug, Default, Deserialize)]
struct TagDetails {
    #[serde(default)]
    parameter_size: Option<String>,
}

/// Ask the local server for its tags. Never panics and never blocks for long.
pub fn list() -> OllamaStatus {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(1200)))
        .build()
        .new_agent();

    match agent.get(&format!("{BASE_URL}/api/tags")).call() {
        Ok(mut response) => {
            let text = response
                .body_mut()
                .read_to_string()
                .unwrap_or_else(|_| String::new());
            match serde_json::from_str::<TagsResponse>(&text) {
                Ok(tags) => OllamaStatus {
                    available: true,
                    message: None,
                    models: tags
                        .models
                        .into_iter()
                        .map(|model| OllamaModel {
                            name: model.name,
                            size_bytes: model.size,
                            parameter_size: model.details.parameter_size,
                        })
                        .collect(),
                },
                Err(error) => OllamaStatus {
                    available: false,
                    message: Some(format!("Ollama answered with unexpected data: {error}")),
                    models: Vec::new(),
                },
            }
        }
        Err(error) => OllamaStatus {
            available: false,
            message: Some(match error {
                ureq::Error::StatusCode(_) => {
                    "Ollama is running but did not answer /api/tags.".to_string()
                }
                _ => "Ollama is not running on this PC (install it from ollama.com to use its models)."
                    .to_string(),
            }),
            models: Vec::new(),
        },
    }
}
