use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

/// All locations the application writes to. Nothing here lives inside the
/// installation directory, so upgrades and uninstalls preserve user data.
#[derive(Clone, Debug)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub projects_root: PathBuf,
    pub database_path: PathBuf,
    pub logs_dir: PathBuf,
    pub models_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub settings_dir: PathBuf,
}

impl AppPaths {
    /// Resolve production locations, honouring two documented overrides used by
    /// development scripts and tests. Missing directories are created.
    pub fn resolve() -> AppResult<Self> {
        let data_dir = env::var_os("CLIPFORGE_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                dirs::data_local_dir()
                    .unwrap_or_else(env::temp_dir)
                    .join("ClipForgeAI")
            });

        let projects_root = env::var_os("CLIPFORGE_PROJECTS_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::document_dir().map(|dir| dir.join("ClipForgeProjects")))
            .unwrap_or_else(|| data_dir.join("projects"));

        Self::from_roots(data_dir, projects_root)
    }

    /// Build paths from explicit roots. Used by tests and by `resolve`.
    pub fn from_roots(data_dir: PathBuf, projects_root: PathBuf) -> AppResult<Self> {
        let paths = Self {
            database_path: data_dir.join("database").join("clipforge.db"),
            logs_dir: data_dir.join("logs"),
            models_dir: data_dir.join("models"),
            cache_dir: data_dir.join("cache"),
            settings_dir: data_dir.join("settings"),
            data_dir,
            projects_root,
        };

        for dir in [
            &paths.data_dir,
            &paths.logs_dir,
            &paths.models_dir,
            &paths.cache_dir,
            &paths.settings_dir,
            &paths.projects_root,
        ] {
            fs::create_dir_all(dir).map_err(|error| {
                AppError::internal(format!(
                    "Could not create application directory {}: {error}",
                    dir.display()
                ))
            })?;
        }

        if let Some(parent) = paths.database_path.parent() {
            fs::create_dir_all(parent)?;
        }

        Ok(paths)
    }

    pub fn database_dir(&self) -> &Path {
        self.database_path.parent().unwrap_or(&self.data_dir)
    }

    pub fn as_string(&self, path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_all_runtime_directories() {
        let temp = tempfile::tempdir().expect("tempdir");
        let data = temp.path().join("data");
        let projects = temp.path().join("projects");

        let paths = AppPaths::from_roots(data.clone(), projects.clone()).expect("paths");

        assert!(data.is_dir());
        assert!(projects.is_dir());
        assert!(paths.logs_dir.is_dir());
        assert!(paths.models_dir.is_dir());
        assert!(paths.cache_dir.is_dir());
        assert!(paths.settings_dir.is_dir());
        assert_eq!(
            paths.database_path,
            data.join("database").join("clipforge.db")
        );
    }
}
