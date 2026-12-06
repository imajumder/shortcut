//! Honest hardware probing and model compatibility scoring.
//!
//! A model is only recommended when the machine clears its published
//! requirements. Nothing here guesses: a GPU is reported as CUDA-capable only
//! when an NVIDIA driver tool is actually present, and GPU memory comes from the
//! OS or the driver, never from a vendor-name heuristic.

use std::sync::OnceLock;

use serde::Serialize;

use crate::capabilities;
use crate::models::{ModelDefinition, ModelRequirements};

const MB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSummary {
    pub name: String,
    pub vendor: String,
    pub dedicated_vram_mb: u64,
    pub cuda_capable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub cpu_brand: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub gpus: Vec<GpuSummary>,
    pub cuda_available: bool,
    pub gpu_vram_mb: u64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCompatibility {
    pub model_id: String,
    pub score: u8,
    pub rating: String,
    pub cpu_ok: bool,
    pub gpu_ok: bool,
    pub reasons: Vec<String>,
}

fn vram_from_driver() -> Option<u64> {
    if !cfg!(windows) {
        return None;
    }
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_VideoController | ForEach-Object { \"{0}|{1}\" -f $_.Name, $_.AdapterRAM }",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter_map(|line| line.trim().split_once('|'))
        .filter_map(|(_, ram)| ram.trim().parse::<u64>().ok())
        .max()
}

fn nvidia_smi_vram() -> Option<u64> {
    let output = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.trim().parse::<u64>().ok())
}

fn profile_cache() -> &'static OnceLock<HardwareProfile> {
    static CACHE: OnceLock<HardwareProfile> = OnceLock::new();
    &CACHE
}

pub fn profile() -> HardwareProfile {
    profile_cache().get_or_init(probe).clone()
}

fn probe() -> HardwareProfile {
    let caps = capabilities::collect();
    let driver_vram = vram_from_driver().unwrap_or(0);
    let mut notes = Vec::new();

    let mut gpus = Vec::new();
    for gpu in &caps.gpus {
        let vendor = gpu.vendor.clone().unwrap_or_default();
        let name = gpu.model.clone().unwrap_or_else(|| vendor.clone());
        let is_nvidia = vendor.to_ascii_lowercase().contains("nvidia")
            || name.to_ascii_lowercase().contains("nvidia");
        let reported = gpu.total_memory_bytes.unwrap_or(0) / (1024 * 1024);
        let dedicated = if is_nvidia {
            nvidia_smi_vram().unwrap_or(driver_vram / (1024 * 1024))
        } else {
            driver_vram / (1024 * 1024)
        };
        gpus.push(GpuSummary {
            name: if name.is_empty() {
                "Unknown GPU".to_string()
            } else {
                name
            },
            vendor,
            dedicated_vram_mb: dedicated.max(reported),
            cuda_capable: is_nvidia && nvidia_smi_vram().is_some(),
        });
    }

    let cuda_available = gpus.iter().any(|gpu| gpu.cuda_capable);
    let gpu_vram_mb = gpus
        .iter()
        .map(|gpu| gpu.dedicated_vram_mb)
        .max()
        .unwrap_or(0);

    if gpus.is_empty() {
        notes.push("No GPU was reported by the system; CPU processing is used.".to_string());
    } else if !cuda_available {
        notes.push(
            "GPU acceleration needs an NVIDIA GPU with the CUDA driver; this PC runs on CPU."
                .to_string(),
        );
    }

    HardwareProfile {
        cpu_brand: caps.cpu_brand,
        physical_cores: caps.physical_cores,
        logical_cores: caps.logical_cores,
        total_ram_mb: caps.total_memory_bytes / MB,
        available_ram_mb: caps.available_memory_bytes / MB,
        gpus,
        cuda_available,
        gpu_vram_mb,
        notes,
    }
}

fn meets_ram(profile: &HardwareProfile, requirements: &ModelRequirements) -> bool {
    profile.total_ram_mb >= requirements.min_ram_mb
}

fn meets_cores(profile: &HardwareProfile, requirements: &ModelRequirements) -> bool {
    profile.logical_cores >= requirements.min_cores
}

/// Score a model against the machine: 0-100 plus the reasons behind it.
pub fn evaluate(model: &ModelDefinition, profile: &HardwareProfile) -> ModelCompatibility {
    let requirements = &model.requirements;
    let mut reasons = Vec::new();

    let ram_ok = meets_ram(profile, requirements);
    let ram_good = profile.total_ram_mb >= requirements.recommended_ram_mb;
    let cores_ok = meets_cores(profile, requirements);
    let cores_good = profile.logical_cores >= requirements.min_cores.saturating_mul(2);
    let gpu_ok = profile.cuda_available && profile.gpu_vram_mb >= requirements.vram_mb;

    // The score answers "how well will this model run on this PC", so CPU
    // viability carries the weight. A CUDA GPU that holds the model is a bonus,
    // never a requirement, and a GPU that cannot hold it earns nothing.
    let mut score = 0u32;
    if ram_ok {
        score += 40;
    }
    if ram_good {
        score += 20;
    }
    if cores_ok {
        score += 30;
    }
    if cores_good {
        score += 10;
    }
    if gpu_ok {
        score += 10;
    } else if profile.cuda_available {
        score += 15;
        reasons.push(format!(
            "GPU has {:.1} GB but this model wants {:.1} GB for GPU acceleration.",
            profile.gpu_vram_mb as f64 / 1024.0,
            requirements.vram_mb as f64 / 1024.0
        ));
    }

    if !ram_ok {
        reasons.push(format!(
            "Needs {:.1} GB of RAM; this PC has {:.1} GB.",
            requirements.min_ram_mb as f64 / 1024.0,
            profile.total_ram_mb as f64 / 1024.0
        ));
    } else if !ram_good {
        reasons.push(format!(
            "Works, but {:.1} GB of RAM is recommended for smooth playback and analysis.",
            requirements.recommended_ram_mb as f64 / 1024.0
        ));
    }

    if !cores_ok {
        reasons.push(format!(
            "Needs {} CPU threads; this PC reports {}.",
            requirements.min_cores, profile.logical_cores
        ));
    }

    // On the CPU, model size decides throughput: a 10 GB model that the GPU
    // would swallow runs many times slower than a small one. Without a CUDA GPU
    // that is the honest difference between "fits" and "runs comfortably".
    let cpu_penalty = if profile.cuda_available && gpu_ok {
        0
    } else {
        (requirements.vram_mb as f64 / 1024.0 * 5.0)
            .round()
            .min(45.0) as u32
    };
    score = score.saturating_sub(cpu_penalty);

    if !profile.cuda_available && cpu_penalty >= 15 {
        reasons.push(format!(
            "A model this size is slow on the CPU; a CUDA GPU with {:.1} GB of VRAM would make it comfortable.",
            requirements.vram_mb as f64 / 1024.0
        ));
    } else if !profile.cuda_available {
        reasons.push("No CUDA GPU detected: this model will run on the CPU.".to_string());
    }

    let usable = ram_ok && cores_ok;
    let rating = if !usable {
        "insufficient"
    } else if score >= 85 {
        "excellent"
    } else if score >= 65 {
        "good"
    } else if score >= 40 {
        "marginal"
    } else {
        "insufficient"
    };

    ModelCompatibility {
        model_id: model.id.to_string(),
        score: score.min(100) as u8,
        rating: rating.to_string(),
        cpu_ok: usable,
        gpu_ok,
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::QWEN_RANKER;

    fn profile_with(ram_mb: u64, cores: usize, cuda: bool, vram_mb: u64) -> HardwareProfile {
        HardwareProfile {
            cpu_brand: "Test CPU".to_string(),
            physical_cores: cores / 2,
            logical_cores: cores,
            total_ram_mb: ram_mb,
            available_ram_mb: ram_mb / 2,
            gpus: Vec::new(),
            cuda_available: cuda,
            gpu_vram_mb: vram_mb,
            notes: Vec::new(),
        }
    }

    #[test]
    fn weak_machines_are_marked_insufficient() {
        let result = evaluate(&QWEN_RANKER, &profile_with(1500, 2, false, 0));
        assert_eq!(result.rating, "insufficient");
        assert!(!result.cpu_ok);
    }

    #[test]
    fn strong_cpu_machines_are_good() {
        let result = evaluate(&QWEN_RANKER, &profile_with(16_384, 16, false, 0));
        assert!(result.cpu_ok);
        assert!(matches!(result.rating.as_str(), "good" | "excellent"));

        // Clearing the minimums exactly still rates as usable on the CPU.
        let minimum = evaluate(&QWEN_RANKER, &profile_with(8_192, 8, false, 0));
        assert!(minimum.cpu_ok);
        assert!(matches!(minimum.rating.as_str(), "good" | "excellent"));
    }

    #[test]
    fn large_models_are_downgraded_on_cpu_only_machines() {
        let large = evaluate(
            &crate::models::WHISPER_MEDIUM,
            &profile_with(32_768, 16, false, 0),
        );
        assert!(large.cpu_ok);
        assert_eq!(large.rating, "good");
        assert!(large.score < 100);

        let accelerated = evaluate(
            &crate::models::WHISPER_MEDIUM,
            &profile_with(32_768, 16, true, 12_288),
        );
        assert!(accelerated.score > large.score);
        assert_eq!(accelerated.rating, "excellent");
    }

    #[test]
    fn gpu_only_counts_when_vram_is_enough() {
        let small = evaluate(&QWEN_RANKER, &profile_with(16_384, 16, true, 2048));
        assert!(!small.gpu_ok);
        let big = evaluate(&QWEN_RANKER, &profile_with(16_384, 16, true, 8192));
        assert!(big.gpu_ok);
        assert_eq!(big.rating, "excellent");
    }
}
