pub mod audio;
pub mod import;
pub mod preview;
pub mod probe;
pub mod thumbnail;
pub mod tools;

use std::path::Path;

use crate::error::AppResult;
use crate::filesystem;

pub use tools::{capabilities, MediaCapabilities, ToolPaths};

/// Best-effort `project.json` timestamp refresh. SQLite is the source of truth,
/// so a manifest failure must not roll back a successful operation.
pub(crate) fn touch_project_manifest(project_directory: &Path, now: &str) {
    let manifest_path = project_directory.join("project.json");
    if !manifest_path.is_file() {
        return;
    }

    let result = (|| -> AppResult<()> {
        let bytes = std::fs::read(&manifest_path)?;
        let mut manifest: serde_json::Value = serde_json::from_slice(&bytes)?;
        if let Some(object) = manifest.as_object_mut() {
            object.insert(
                "updatedAt".to_string(),
                serde_json::Value::String(now.to_string()),
            );
        }
        let updated = serde_json::to_vec_pretty(&manifest)?;
        filesystem::atomic_write(&manifest_path, &updated)
    })();

    if let Err(error) = result {
        log::warn!("Could not refresh project.json: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshes_manifest_timestamp_without_losing_fields() {
        let temp = tempfile::tempdir().expect("tempdir");
        let manifest = temp.path().join("project.json");
        std::fs::write(
            &manifest,
            br#"{"schemaVersion":1,"id":"p1","name":"Keep me","updatedAt":"old"}"#,
        )
        .expect("manifest");

        touch_project_manifest(temp.path(), "2026-12-05T00:00:00.000Z");

        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).expect("read")).expect("json");
        assert_eq!(value["updatedAt"], "2026-12-05T00:00:00.000Z");
        assert_eq!(value["name"], "Keep me");
        assert_eq!(value["id"], "p1");
    }

    #[test]
    fn missing_manifest_is_not_created() {
        let temp = tempfile::tempdir().expect("tempdir");
        touch_project_manifest(temp.path(), "2026-12-05T00:00:00.000Z");
        assert!(!temp.path().join("project.json").exists());
    }
}
