//! Speech model installation.
//!
//! Models are data-only downloads from a pinned HTTPS URL. Every file has a
//! fixed SHA-256 and size; a wrong hash deletes the download instead of
//! activating it. Files are written to a `.part` name and renamed only after
//! verification, and an `installed.json` marker records the verified hashes.
//!
//! No model bytes are bundled with the app, and no downloaded content is ever
//! executed.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::error::{AppError, AppResult};
use crate::filesystem;

pub const UPDATED_EVENT: &str = "model://updated";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const CHUNK: usize = 64 * 1024;
const INSTALL_MARKER: &str = "installed.json";

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRequirements {
    /// RAM needed to run the model at all, in mebibytes.
    pub min_ram_mb: u64,
    /// RAM for comfortable use alongside the rest of the app.
    pub recommended_ram_mb: u64,
    /// Dedicated GPU memory needed for GPU acceleration, 0 when CPU only.
    pub vram_mb: u64,
    /// Logical cores the model needs to keep up on CPU.
    pub min_cores: usize,
}

pub const CATEGORY_SPEECH: &str = "speech";
pub const CATEGORY_RANKER: &str = "ranker";

#[derive(Debug, Clone)]
pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ModelDefinition {
    pub id: &'static str,
    pub category: &'static str,
    pub family: &'static str,
    pub name: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    pub source_url: &'static str,
    pub requirements: ModelRequirements,
    pub files: &'static [ModelFile],
}

impl ModelDefinition {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size_bytes).sum()
    }
}

/// Pinned Whisper files (MIT, Systran/faster-whisper-*). Every hash was
/// computed from the downloaded file and is verified on every install.
pub const WHISPER_TINY: ModelDefinition = ModelDefinition {
    id: "tiny",
    category: CATEGORY_SPEECH,
    family: "whisper",
    name: "tiny",
    label: "Whisper tiny",
    description: "Fastest option. Good for quick drafts on very low spec machines.",
    version: "1",
    license: "MIT",
    source_url: "https://huggingface.co/Systran/faster-whisper-tiny",
    requirements: ModelRequirements {
        min_ram_mb: 1024,
        recommended_ram_mb: 2048,
        vram_mb: 1024,
        min_cores: 2,
    },
    files: &[
        ModelFile {
            name: "config.json",
            url: "https://huggingface.co/Systran/faster-whisper-tiny/resolve/main/config.json",
            sha256: "a73a28cdfe1c43ccc7202fa333d1f89c202477271407ae9a7f19afa52039cac8",
            size_bytes: 2249,
        },
        ModelFile {
            name: "model.bin",
            url: "https://huggingface.co/Systran/faster-whisper-tiny/resolve/main/model.bin",
            sha256: "dcb76c6586fc06cbdac6dd21f14cfd129cc4cdd9dce19bf4ffa62e59cbe6e6d1",
            size_bytes: 75538270,
        },
        ModelFile {
            name: "tokenizer.json",
            url: "https://huggingface.co/Systran/faster-whisper-tiny/resolve/main/tokenizer.json",
            sha256: "fb7b63191e9bb045082c79fd742a3106a12c99513ab30df4a0d47fa6cb6fd0ab",
            size_bytes: 2203239,
        },
        ModelFile {
            name: "vocabulary.txt",
            url: "https://huggingface.co/Systran/faster-whisper-tiny/resolve/main/vocabulary.txt",
            sha256: "34ce3fe1c5041027b3f8d42912270993f986dbc4bb34cf27f951e34a1e453913",
            size_bytes: 459861,
        },
    ],
};

pub const WHISPER_BASE: ModelDefinition = ModelDefinition {
    id: "base",
    category: CATEGORY_SPEECH,
    family: "whisper",
    name: "base",
    label: "Whisper base",
    description: "Balanced default for everyday speech.",
    version: "1",
    license: "MIT",
    source_url: "https://huggingface.co/Systran/faster-whisper-base",
    requirements: ModelRequirements {
        min_ram_mb: 2048,
        recommended_ram_mb: 4096,
        vram_mb: 2048,
        min_cores: 2,
    },
    files: &[
        ModelFile {
            name: "config.json",
            url: "https://huggingface.co/Systran/faster-whisper-base/resolve/main/config.json",
            sha256: "56a6d8110d311f19c8f0471e562832c7527f146b567275bfca59fcf7c184da9a",
            size_bytes: 2309,
        },
        ModelFile {
            name: "model.bin",
            url: "https://huggingface.co/Systran/faster-whisper-base/resolve/main/model.bin",
            sha256: "d01c3014881c9c6f3133c182f3d2887eb6ca1c789a7538c5c007196857a0a6a9",
            size_bytes: 145217532,
        },
        ModelFile {
            name: "tokenizer.json",
            url: "https://huggingface.co/Systran/faster-whisper-base/resolve/main/tokenizer.json",
            sha256: "fb7b63191e9bb045082c79fd742a3106a12c99513ab30df4a0d47fa6cb6fd0ab",
            size_bytes: 2203239,
        },
        ModelFile {
            name: "vocabulary.txt",
            url: "https://huggingface.co/Systran/faster-whisper-base/resolve/main/vocabulary.txt",
            sha256: "34ce3fe1c5041027b3f8d42912270993f986dbc4bb34cf27f951e34a1e453913",
            size_bytes: 459861,
        },
    ],
};

pub const WHISPER_SMALL: ModelDefinition = ModelDefinition {
    id: "small",
    category: CATEGORY_SPEECH,
    family: "whisper",
    name: "small",
    label: "Whisper small",
    description: "Noticeably more accurate; comfortable on 4 cores.",
    version: "1",
    license: "MIT",
    source_url: "https://huggingface.co/Systran/faster-whisper-small",
    requirements: ModelRequirements {
        min_ram_mb: 3072,
        recommended_ram_mb: 6144,
        vram_mb: 3072,
        min_cores: 4,
    },
    files: &[
        ModelFile {
            name: "config.json",
            url: "https://huggingface.co/Systran/faster-whisper-small/resolve/main/config.json",
            sha256: "b55496ac7940a7ae47d2c01eab40edfd8701feec1229d9cce3b40014383fb828",
            size_bytes: 2370,
        },
        ModelFile {
            name: "model.bin",
            url: "https://huggingface.co/Systran/faster-whisper-small/resolve/main/model.bin",
            sha256: "3e305921506d8872816023e4c273e75d2419fb89b24da97b4fe7bce14170d671",
            size_bytes: 483546902,
        },
        ModelFile {
            name: "tokenizer.json",
            url: "https://huggingface.co/Systran/faster-whisper-small/resolve/main/tokenizer.json",
            sha256: "fb7b63191e9bb045082c79fd742a3106a12c99513ab30df4a0d47fa6cb6fd0ab",
            size_bytes: 2203239,
        },
        ModelFile {
            name: "vocabulary.txt",
            url: "https://huggingface.co/Systran/faster-whisper-small/resolve/main/vocabulary.txt",
            sha256: "34ce3fe1c5041027b3f8d42912270993f986dbc4bb34cf27f951e34a1e453913",
            size_bytes: 459861,
        },
    ],
};

pub const WHISPER_MEDIUM: ModelDefinition = ModelDefinition {
    id: "medium",
    category: CATEGORY_SPEECH,
    family: "whisper",
    name: "medium",
    label: "Whisper medium",
    description: "High accuracy. Expect several minutes per hour of audio on CPU.",
    version: "1",
    license: "MIT",
    source_url: "https://huggingface.co/Systran/faster-whisper-medium",
    requirements: ModelRequirements {
        min_ram_mb: 6144,
        recommended_ram_mb: 10240,
        vram_mb: 6144,
        min_cores: 6,
    },
    files: &[
        ModelFile {
            name: "config.json",
            url: "https://huggingface.co/Systran/faster-whisper-medium/resolve/main/config.json",
            sha256: "3622a2ddc41ec0e0fd4e68c13c6830f03b90c38d89aaad184de02c8c642cf807",
            size_bytes: 2257,
        },
        ModelFile {
            name: "model.bin",
            url: "https://huggingface.co/Systran/faster-whisper-medium/resolve/main/model.bin",
            sha256: "9b45e1009dcc4ab601eff815b61d80e60ce3fd8c74c1a14f4a282258286b51ae",
            size_bytes: 1527906378,
        },
        ModelFile {
            name: "tokenizer.json",
            url: "https://huggingface.co/Systran/faster-whisper-medium/resolve/main/tokenizer.json",
            sha256: "fb7b63191e9bb045082c79fd742a3106a12c99513ab30df4a0d47fa6cb6fd0ab",
            size_bytes: 2203239,
        },
        ModelFile {
            name: "vocabulary.txt",
            url: "https://huggingface.co/Systran/faster-whisper-medium/resolve/main/vocabulary.txt",
            sha256: "34ce3fe1c5041027b3f8d42912270993f986dbc4bb34cf27f951e34a1e453913",
            size_bytes: 459861,
        },
    ],
};

pub const WHISPER_LARGE_V3: ModelDefinition = ModelDefinition {
    id: "large-v3",
    category: CATEGORY_SPEECH,
    family: "whisper",
    name: "large-v3",
    label: "Whisper large-v3",
    description: "Best accuracy, needs a fast CPU or a CUDA GPU.",
    version: "1",
    license: "MIT",
    source_url: "https://huggingface.co/Systran/faster-whisper-large-v3",
    requirements: ModelRequirements {
        min_ram_mb: 10240,
        recommended_ram_mb: 16384,
        vram_mb: 10240,
        min_cores: 8,
    },
    files: &[
        ModelFile {
            name: "config.json",
            url: "https://huggingface.co/Systran/faster-whisper-large-v3/resolve/main/config.json",
            sha256: "a9306624f5ec14270a014b647e5c316b6e03a662c369758d1b90697a7b0655b9",
            size_bytes: 2394,
        },
        ModelFile {
            name: "model.bin",
            url: "https://huggingface.co/Systran/faster-whisper-large-v3/resolve/main/model.bin",
            sha256: "69f74147e3334731bc3a76048724833325d2ec74642fb52620eda87352e3d4f1",
            size_bytes: 3087284237,
        },
        ModelFile {
            name: "tokenizer.json",
            url: "https://huggingface.co/Systran/faster-whisper-large-v3/resolve/main/tokenizer.json",
            sha256: "6d8cbd7cd0d8d5815e478dac67b85a26bbe77c1f5e0c6d76d1ce2abc0e5f21ca",
            size_bytes: 2480617,
        },
        ModelFile {
            name: "preprocessor_config.json",
            url: "https://huggingface.co/Systran/faster-whisper-large-v3/resolve/main/preprocessor_config.json",
            sha256: "7ccc62c6f2765af1f3b46c00c9b5894426835a05021c8b9c01eecb6dfb542711",
            size_bytes: 340,
        },
    ],
};

/// GGUF instruct models used to re-rank the heuristic shortlist and write
/// clip titles and summaries. They run locally through llama.cpp and are
/// data-only downloads.
pub const TINYLLAMA_RANKER: ModelDefinition = ModelDefinition {
    id: "tinyllama-1.1b-chat",
    category: CATEGORY_RANKER,
    family: "llm",
    name: "tinyllama-1.1b-chat",
    label: "TinyLlama 1.1B",
    description: "Smallest ranker. Runs on almost any PC; titles stay simple.",
    version: "1",
    license: "Apache-2.0",
    source_url: "https://huggingface.co/TheBloke/TinyLlama-1.1B-Chat-v1.0-GGUF",
    requirements: ModelRequirements {
        min_ram_mb: 2048,
        recommended_ram_mb: 4096,
        vram_mb: 1600,
        min_cores: 2,
    },
    files: &[
        ModelFile {
            name: "tinyllama-1.1b-chat-v1.0.Q4_K_M.gguf",
            url: "https://huggingface.co/TheBloke/TinyLlama-1.1B-Chat-v1.0-GGUF/resolve/main/tinyllama-1.1b-chat-v1.0.Q4_K_M.gguf",
            sha256: "9fecc3b3cd76bba89d504f29b616eedf7da85b96540e490ca5824d3f7d2776a0",
            size_bytes: 668788096,
        },
    ],
};

pub const QWEN_RANKER: ModelDefinition = ModelDefinition {
    id: "qwen2.5-1.5b-instruct",
    category: CATEGORY_RANKER,
    family: "llm",
    name: "qwen2.5-1.5b-instruct",
    label: "Qwen2.5 1.5B Instruct",
    description: "Default ranker: strong JSON output and clip titles at a small size.",
    version: "1",
    license: "Apache-2.0",
    source_url: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF",
    requirements: ModelRequirements {
        min_ram_mb: 3072,
        recommended_ram_mb: 6144,
        vram_mb: 3000,
        min_cores: 4,
    },
    files: &[
        ModelFile {
            name: "qwen2.5-1.5b-instruct-q4_k_m.gguf",
            url: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf",
            sha256: "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e",
            size_bytes: 1117320736,
        },
    ],
};

pub const LLAMA32_RANKER: ModelDefinition = ModelDefinition {
    id: "llama-3.2-3b-instruct",
    category: CATEGORY_RANKER,
    family: "llm",
    name: "llama-3.2-3b-instruct",
    label: "Llama 3.2 3B Instruct",
    description: "Better copywriting and nuance on a mid-range PC.",
    version: "1",
    license: "Llama-3.2 Community License",
    source_url: "https://huggingface.co/bartowski/Llama-3.2-3B-Instruct-GGUF",
    requirements: ModelRequirements {
        min_ram_mb: 4096,
        recommended_ram_mb: 8192,
        vram_mb: 4500,
        min_cores: 6,
    },
    files: &[
        ModelFile {
            name: "Llama-3.2-3B-Instruct-Q4_K_M.gguf",
            url: "https://huggingface.co/bartowski/Llama-3.2-3B-Instruct-GGUF/resolve/main/Llama-3.2-3B-Instruct-Q4_K_M.gguf",
            sha256: "6c1a2b41161032677be168d354123594c0e6e67d2b9227c84f296ad037c728ff",
            size_bytes: 2019377696,
        },
    ],
};

pub const QWEN3B_RANKER: ModelDefinition = ModelDefinition {
    id: "qwen2.5-3b-instruct",
    category: CATEGORY_RANKER,
    family: "llm",
    name: "qwen2.5-3b-instruct",
    label: "Qwen2.5 3B Instruct",
    description: "Best quality without a discrete GPU; slower on CPU.",
    version: "1",
    license: "Apache-2.0",
    source_url: "https://huggingface.co/Qwen/Qwen2.5-3B-Instruct-GGUF",
    requirements: ModelRequirements {
        min_ram_mb: 4096,
        recommended_ram_mb: 8192,
        vram_mb: 4500,
        min_cores: 6,
    },
    files: &[
        ModelFile {
            name: "qwen2.5-3b-instruct-q4_k_m.gguf",
            url: "https://huggingface.co/Qwen/Qwen2.5-3B-Instruct-GGUF/resolve/main/qwen2.5-3b-instruct-q4_k_m.gguf",
            sha256: "626b4a6678b86442240e33df819e00132d3ba7dddfe1cdc4fbb18e0a9615c62d",
            size_bytes: 2104932768,
        },
    ],
};

pub const MODELS: &[&ModelDefinition] = &[
    &WHISPER_TINY,
    &WHISPER_BASE,
    &WHISPER_SMALL,
    &WHISPER_MEDIUM,
    &WHISPER_LARGE_V3,
    &TINYLLAMA_RANKER,
    &QWEN_RANKER,
    &LLAMA32_RANKER,
    &QWEN3B_RANKER,
];

pub const DEFAULT_SPEECH_MODEL: &str = "tiny";
pub const DEFAULT_RANKER_MODEL: &str = "qwen2.5-1.5b-instruct";

/// Look up a model by its id, independent of the wire format.
pub fn definition(model_id: &str) -> Option<&'static ModelDefinition> {
    MODELS.iter().copied().find(|model| model.id == model_id)
}

#[cfg(test)]
pub fn models_in_category(category: &str) -> Vec<&'static ModelDefinition> {
    MODELS
        .iter()
        .copied()
        .filter(|model| model.category == category)
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub id: String,
    pub category: String,
    pub family: String,
    pub name: String,
    pub label: String,
    pub description: String,
    pub version: String,
    pub license: String,
    pub source_url: String,
    pub requirements: ModelRequirements,
    pub total_bytes: u64,
    pub installed: bool,
    pub installing: bool,
    pub progress: f64,
    pub stage: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
struct InstallState {
    cancel: AtomicBool,
    finished: AtomicBool,
    progress: Mutex<f64>,
    stage: Mutex<Option<String>>,
    error: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct ModelManager {
    app: AppHandle,
    models_dir: PathBuf,
    installs: Mutex<HashMap<String, Arc<InstallState>>>,
}

impl ModelManager {
    pub fn new(app: AppHandle, models_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            app,
            models_dir,
            installs: Mutex::new(HashMap::new()),
        })
    }

    /// Directory a model is installed into. The transcription job reads the
    /// same location through `AppPaths::models_dir`.
    pub fn model_dir(&self, definition: &ModelDefinition) -> PathBuf {
        self.models_dir
            .join(definition.family)
            .join(definition.name)
    }

    pub fn list(&self) -> Vec<ModelStatus> {
        let installs = lock(&self.installs);
        MODELS
            .iter()
            .map(|definition| {
                let handle = installs.get(definition.id).map(|handle| handle.as_ref());
                status_for(definition, &self.model_dir(definition), handle)
            })
            .collect()
    }

    pub fn install(self: &Arc<Self>, model_id: &str) -> AppResult<ModelStatus> {
        let definition = find_definition(model_id)?;
        let target = self.model_dir(definition);

        {
            let mut installs = lock(&self.installs);
            if installs
                .get(definition.id)
                .map(|handle| !handle.finished.load(Ordering::SeqCst))
                .unwrap_or(false)
            {
                return Err(AppError::conflict("This model is already being installed."));
            }
            installs.insert(definition.id.to_string(), Arc::new(InstallState::default()));
        }

        let manager = Arc::clone(self);
        let id = definition.id.to_string();
        let spawned = std::thread::Builder::new()
            .name(format!("clipforge-model-{id}"))
            .spawn(move || manager.run_install(definition, target, id));

        if let Err(error) = spawned {
            self.finish_install(
                definition.id,
                Some("failed"),
                Some(format!("Could not start the download: {error}")),
            );
            self.emit(definition, &self.model_dir(definition), None);
            return Err(AppError::internal(format!(
                "Could not start the download: {error}"
            )));
        }

        self.status(definition.id)
    }

    pub fn cancel(&self, model_id: &str) -> AppResult<ModelStatus> {
        let definition = find_definition(model_id)?;
        if let Some(handle) = lock(&self.installs).get(definition.id).cloned() {
            if !handle.finished.load(Ordering::SeqCst) {
                handle.cancel.store(true, Ordering::SeqCst);
                *lock(&handle.stage) = Some("cancelling".to_string());
                self.emit(
                    definition,
                    &self.model_dir(definition),
                    Some(handle.as_ref()),
                );
            }
        }
        self.status(definition.id)
    }

    pub fn remove(&self, model_id: &str) -> AppResult<ModelStatus> {
        let definition = find_definition(model_id)?;
        if lock(&self.installs)
            .get(definition.id)
            .map(|handle| !handle.finished.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            return Err(AppError::conflict("Cancel the installation first."));
        }

        let target = self.model_dir(definition);
        if target.is_dir() {
            if !filesystem::is_path_within(&self.models_dir, &target) {
                return Err(AppError::internal(
                    "Refusing to delete a model outside the models folder.",
                ));
            }
            fs::remove_dir_all(&target).map_err(|error| {
                AppError::internal(format!("Could not remove the model: {error}"))
            })?;
        }

        // Drop the stale terminal state so the UI shows a clean "not installed".
        lock(&self.installs).remove(definition.id);
        self.status(definition.id)
    }

    fn status(&self, model_id: &str) -> AppResult<ModelStatus> {
        self.list()
            .into_iter()
            .find(|status| status.id == model_id)
            .ok_or_else(|| AppError::not_found("The model was not found."))
    }

    fn run_install(
        self: Arc<Self>,
        definition: &'static ModelDefinition,
        target: PathBuf,
        id: String,
    ) {
        let handle = lock(&self.installs)
            .get(&id)
            .cloned()
            .expect("install handle");

        match self.download_all(definition, &target, &handle) {
            Ok(()) => {
                *lock(&handle.progress) = 1.0;
                self.finish_install(definition.id, Some("done"), None);
                log::info!("Model {id} installed and verified.");
            }
            Err(InstallError::Cancelled) => {
                self.finish_install(definition.id, Some("cancelled"), None);
                log::info!("Model installation {id} cancelled.");
            }
            Err(InstallError::Failed(message)) => {
                log::warn!("Model installation {id} failed: {message}");
                self.finish_install(definition.id, Some("failed"), Some(message));
            }
        }

        self.emit(definition, &target, Some(handle.as_ref()));
    }

    fn download_all(
        &self,
        definition: &'static ModelDefinition,
        target: &Path,
        handle: &InstallState,
    ) -> Result<(), InstallError> {
        fs::create_dir_all(target).map_err(|error| {
            InstallError::Failed(format!("Could not create the model folder: {error}"))
        })?;

        let total: u64 = definition.files.iter().map(|file| file.size_bytes).sum();
        let mut completed = 0u64;

        for file in definition.files {
            if handle.cancel.load(Ordering::SeqCst) {
                return Err(InstallError::Cancelled);
            }

            let destination = target.join(file.name);
            let size_matches = fs::metadata(&destination)
                .map(|metadata| metadata.len() == file.size_bytes)
                .unwrap_or(false);
            if destination.is_file() && size_matches {
                // Size matches: still verify the hash so a corrupted file is
                // never trusted just because it looks right.
                let digest = hash_file(&destination).map_err(InstallError::Failed)?;
                if digest == file.sha256 {
                    completed += file.size_bytes;
                    self.report(definition, target, handle, completed, total, "verifying");
                    continue;
                }
                let _ = fs::remove_file(&destination);
            }

            self.report(definition, target, handle, completed, total, "downloading");
            self.download_file(definition, file, target, handle, completed, total)?;
            completed += file.size_bytes;
        }

        let marker = serde_json::json!({
            "id": definition.id,
            "version": definition.version,
            "files": definition
                .files
                .iter()
                .map(|file| (file.name, file.sha256))
                .collect::<HashMap<_, _>>(),
        });
        let bytes = serde_json::to_vec_pretty(&marker).map_err(|error| {
            InstallError::Failed(format!("Could not write the install marker: {error}"))
        })?;
        filesystem::atomic_write(&target.join(INSTALL_MARKER), &bytes)
            .map_err(|error| InstallError::Failed(error.to_string()))?;

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn download_file(
        &self,
        definition: &ModelDefinition,
        file: &ModelFile,
        target: &Path,
        handle: &InstallState,
        completed: u64,
        total: u64,
    ) -> Result<(), InstallError> {
        let part = target.join(format!(".{}.part", file.name));

        let request = ureq::get(file.url)
            .config()
            .timeout_global(Some(DOWNLOAD_TIMEOUT))
            .build();
        let mut response = request
            .call()
            .map_err(|error| InstallError::Failed(format!("Download failed: {error}")))?;
        let mut reader = response.body_mut().as_reader();

        let mut output = fs::File::create(&part).map_err(|error| {
            InstallError::Failed(format!("Could not create the download file: {error}"))
        })?;
        let mut hasher = Sha256::new();
        let mut written = 0u64;
        let mut buffer = vec![0u8; CHUNK];
        let mut last_report = Instant::now();

        loop {
            if handle.cancel.load(Ordering::SeqCst) {
                drop(output);
                let _ = fs::remove_file(&part);
                return Err(InstallError::Cancelled);
            }

            let read = reader.read(&mut buffer).map_err(|error| {
                InstallError::Failed(format!("The download was interrupted: {error}"))
            })?;
            if read == 0 {
                break;
            }
            output.write_all(&buffer[..read]).map_err(|error| {
                InstallError::Failed(format!("Could not write the download: {error}"))
            })?;
            hasher.update(&buffer[..read]);
            written += read as u64;

            if last_report.elapsed() >= Duration::from_millis(200) {
                last_report = Instant::now();
                self.report(
                    definition,
                    target,
                    handle,
                    completed + written,
                    total,
                    "downloading",
                );
            }
        }

        output.flush().map_err(|error| {
            InstallError::Failed(format!("Could not flush the download: {error}"))
        })?;
        drop(output);

        let actual = format!("{:x}", hasher.finalize());
        if written != file.size_bytes || actual != file.sha256 {
            let _ = fs::remove_file(&part);
            return Err(InstallError::Failed(format!(
                "{} failed verification (expected {} bytes / {}, got {} bytes / {}). The download was deleted.",
                file.name, file.size_bytes, file.sha256, written, actual
            )));
        }

        fs::rename(&part, target.join(file.name)).map_err(|error| {
            InstallError::Failed(format!("Could not activate the downloaded file: {error}"))
        })?;
        Ok(())
    }

    fn report(
        &self,
        definition: &ModelDefinition,
        target: &Path,
        handle: &InstallState,
        completed: u64,
        total: u64,
        stage: &str,
    ) {
        let progress = if total == 0 {
            0.0
        } else {
            (completed as f64 / total as f64).clamp(0.0, 1.0)
        };
        *lock(&handle.progress) = progress;
        *lock(&handle.stage) = Some(stage.to_string());
        self.emit(definition, target, Some(handle));
    }

    fn emit(&self, definition: &ModelDefinition, target: &Path, handle: Option<&InstallState>) {
        let status = status_for(definition, target, handle);
        if let Err(error) = self.app.emit(UPDATED_EVENT, status) {
            log::warn!("Could not emit model status: {error}");
        }
    }

    /// Keep the final stage/error visible, but stop reporting the install as
    /// active. The next install replaces the handle.
    fn finish_install(&self, id: &str, stage: Option<&str>, error: Option<String>) {
        if let Some(handle) = lock(&self.installs).get(id) {
            if let Some(stage) = stage {
                *lock(&handle.stage) = Some(stage.to_string());
            }
            if let Some(error) = error {
                *lock(&handle.error) = Some(error);
            }
            handle.finished.store(true, Ordering::SeqCst);
        }
    }
}

enum InstallError {
    Cancelled,
    Failed(String),
}

fn find_definition(model_id: &str) -> AppResult<&'static ModelDefinition> {
    definition(model_id).ok_or_else(|| AppError::not_found(format!("Unknown model: {model_id}")))
}

fn hash_file(path: &Path) -> Result<String, String> {
    let mut file =
        fs::File::open(path).map_err(|error| format!("Could not read {path:?}: {error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("Could not read {path:?}: {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn is_installed(definition: &ModelDefinition, target: &Path) -> bool {
    if !target.join(INSTALL_MARKER).is_file() {
        return false;
    }
    definition.files.iter().all(|file| {
        fs::metadata(target.join(file.name))
            .map(|metadata| metadata.len() == file.size_bytes)
            .unwrap_or(false)
    })
}

fn status_for(
    definition: &ModelDefinition,
    target: &Path,
    handle: Option<&InstallState>,
) -> ModelStatus {
    let installing = handle
        .map(|handle| !handle.finished.load(Ordering::SeqCst))
        .unwrap_or(false);
    let progress = handle.map(|handle| *lock(&handle.progress)).unwrap_or(0.0);
    let stage = handle.and_then(|handle| lock(&handle.stage).clone());
    let error = handle.and_then(|handle| lock(&handle.error).clone());

    ModelStatus {
        id: definition.id.to_string(),
        category: definition.category.to_string(),
        family: definition.family.to_string(),
        name: definition.name.to_string(),
        label: definition.label.to_string(),
        description: definition.description.to_string(),
        requirements: definition.requirements,
        version: definition.version.to_string(),
        license: definition.license.to_string(),
        source_url: definition.source_url.to_string(),
        total_bytes: definition.total_bytes(),
        installed: is_installed(definition, target),
        installing,
        progress,
        stage,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_pinned_and_consistent() {
        assert!(MODELS.iter().all(|definition| !definition.files.is_empty()));
        for definition in MODELS {
            for file in definition.files {
                assert!(file.url.starts_with("https://"));
                assert_eq!(file.sha256.len(), 64);
                assert!(file.sha256.chars().all(|c| c.is_ascii_hexdigit()));
                assert!(file.size_bytes > 0);
            }
        }
    }

    #[test]
    fn catalog_is_unique_and_categorised() {
        let mut ids = std::collections::HashSet::new();
        for definition in MODELS {
            assert!(ids.insert(definition.id), "duplicate id {}", definition.id);
            assert!(matches!(
                definition.category,
                CATEGORY_SPEECH | CATEGORY_RANKER
            ));
            assert!(definition.requirements.min_ram_mb > 0);
        }
        assert!(!models_in_category(CATEGORY_SPEECH).is_empty());
        assert!(!models_in_category(CATEGORY_RANKER).is_empty());
        for speech in models_in_category(CATEGORY_SPEECH) {
            assert!(
                speech.files.iter().any(|file| file.name == "model.bin"),
                "{} needs a model.bin",
                speech.id
            );
        }
        for ranker in models_in_category(CATEGORY_RANKER) {
            assert!(
                ranker.files.iter().any(|file| file.name.ends_with(".gguf")),
                "{} needs a gguf file",
                ranker.id
            );
        }
        assert!(definition(DEFAULT_SPEECH_MODEL).is_some());
        assert!(definition(DEFAULT_RANKER_MODEL).is_some());
    }

    #[test]
    fn unknown_models_are_rejected() {
        assert!(matches!(
            find_definition("nope"),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn installed_requires_marker_and_matching_sizes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let target = temp.path().join("whisper").join("tiny");
        fs::create_dir_all(&target).expect("dir");
        assert!(!is_installed(&WHISPER_TINY, &target));

        fs::write(target.join(INSTALL_MARKER), b"{}").expect("marker");
        assert!(
            !is_installed(&WHISPER_TINY, &target),
            "a marker without files is not installed"
        );

        for file in WHISPER_TINY.files {
            fs::write(target.join(file.name), vec![0u8; file.size_bytes as usize]).expect("file");
        }
        assert!(is_installed(&WHISPER_TINY, &target));
    }

    #[test]
    fn hashes_match_the_pinned_manifest_for_a_local_model() {
        let Some(models) = std::env::var_os("CLIPFORGE_TEST_MODELS_DIR").map(PathBuf::from) else {
            eprintln!("skipping: set CLIPFORGE_TEST_MODELS_DIR to a model folder");
            return;
        };
        let target = models.join("whisper").join("tiny");
        for file in WHISPER_TINY.files {
            let path = target.join(file.name);
            if !path.is_file() {
                eprintln!("skipping: {} is missing", path.display());
                return;
            }
            assert_eq!(
                hash_file(&path).expect("hash"),
                file.sha256,
                "{}",
                file.name
            );
        }
    }
}
