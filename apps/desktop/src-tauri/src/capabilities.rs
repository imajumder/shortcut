use serde::Serialize;
use sysinfo::{Disks, Gpus, System};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub total_memory_bytes: Option<u64>,
    pub used_memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskInfo {
    pub name: String,
    pub mount_point: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub removable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemCapabilities {
    pub cpu_brand: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub gpus: Vec<GpuInfo>,
    pub disks: Vec<DiskInfo>,
    pub os_name: String,
    pub os_version: String,
    pub arch: String,
}

/// Probe hardware honestly. Values are reported as the OS exposes them; we do
/// not infer CUDA support from a vendor name.
pub fn collect() -> SystemCapabilities {
    let Some(mut system) = System::new().ok() else {
        return SystemCapabilities {
            cpu_brand: "Unknown CPU".to_string(),
            physical_cores: 0,
            logical_cores: 0,
            total_memory_bytes: 0,
            available_memory_bytes: 0,
            gpus: Vec::new(),
            disks: Vec::new(),
            os_name: std::env::consts::OS.to_string(),
            os_version: String::new(),
            arch: std::env::consts::ARCH.to_string(),
        };
    };

    system.refresh_memory();
    system.refresh_cpu_all();

    let logical_cores = system.cpus().len();
    let cpu_brand = system
        .cpus()
        .first()
        .map(|cpu| cpu.brand().trim().to_string())
        .filter(|brand| !brand.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());
    let physical_cores = System::physical_core_count().unwrap_or(logical_cores);

    let mut gpus = Vec::new();
    if let Ok(mut gpu_list) = Gpus::new() {
        gpu_list.refresh(true);
        for gpu in &gpu_list {
            gpus.push(GpuInfo {
                vendor: gpu.vendor().map(str::to_string),
                model: gpu.model().map(str::to_string),
                total_memory_bytes: gpu.total_memory(),
                used_memory_bytes: gpu.used_memory(),
            });
        }
    }

    let mut disks = Vec::new();
    if let Ok(disk_list) = Disks::new_with_refreshed_list() {
        for disk in &disk_list {
            disks.push(DiskInfo {
                name: disk.name().to_string_lossy().into_owned(),
                mount_point: disk.mount_point().to_string_lossy().into_owned(),
                total_bytes: disk.total_space(),
                available_bytes: disk.available_space(),
                removable: disk.is_removable(),
            });
        }
    }

    SystemCapabilities {
        cpu_brand,
        physical_cores,
        logical_cores,
        total_memory_bytes: system.total_memory(),
        available_memory_bytes: system.available_memory(),
        gpus,
        disks,
        os_name: System::name().unwrap_or_default(),
        os_version: System::os_version().unwrap_or_default(),
        arch: std::env::consts::ARCH.to_string(),
    }
}

pub fn os_name() -> String {
    let name = System::name().unwrap_or_default();
    if name.is_empty() {
        format!("Windows {}", std::env::consts::OS)
    } else {
        name
    }
}

pub fn os_version() -> String {
    System::os_version().unwrap_or_default()
}
