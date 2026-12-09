use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use super::now_rfc3339;
use crate::database::{self, Project};
use crate::error::{AppError, AppResult};
use crate::filesystem;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    pub name: String,
    pub description: Option<String>,
    pub parent_directory: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectManifest {
    schema_version: u32,
    id: String,
    name: String,
    description: String,
    created_at: String,
    updated_at: String,
    app_version: String,
}

fn validate_name(raw: &str) -> AppResult<String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(AppError::validation("Give the project a name."));
    }
    if name.chars().count() > 80 {
        return Err(AppError::validation(
            "Project names must be 80 characters or fewer.",
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(AppError::validation(
            "Project names cannot contain control characters.",
        ));
    }
    Ok(name.to_string())
}

fn validate_description(raw: Option<String>) -> AppResult<String> {
    let description = raw.unwrap_or_default();
    let trimmed = description.trim();
    if trimmed.chars().count() > 1000 {
        return Err(AppError::validation(
            "Project descriptions must be 1000 characters or fewer.",
        ));
    }
    Ok(trimmed.to_string())
}

/// Resolve the chosen parent location. The user picks this through a native
/// dialog; we still verify that it exists and is a directory.
fn resolve_parent(raw: Option<&str>, default_root: &Path) -> AppResult<PathBuf> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        fs::create_dir_all(default_root)?;
        return Ok(default_root.to_path_buf());
    };

    let path = PathBuf::from(raw);
    if !path.exists() {
        return Err(AppError::validation(format!(
            "The selected location does not exist: {raw}"
        )));
    }
    if !path.is_dir() {
        return Err(AppError::validation(
            "The selected project location must be a folder.",
        ));
    }

    Ok(path)
}

fn display_path(path: &Path) -> String {
    filesystem::strip_verbatim_prefix(path)
        .to_string_lossy()
        .into_owned()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteProjectResult {
    /// The folder went to the Recycle Bin.
    pub folder_moved: bool,
    /// The folder was removed permanently (the Recycle Bin refused).
    pub folder_deleted: bool,
    /// Something the user should know, e.g. a locked folder left on disk.
    pub warning: Option<String>,
}

/// Remove a project from the library.
///
/// The library entry is the primary intent, so it is deleted first; the folder
/// is handled afterwards and its outcome is reported instead of failing the
/// whole action. With `delete_files` the folder goes to the Recycle Bin, is
/// retried once, and - since permanent deletion was approved - is removed
/// outright if the shell still refuses (a file is locked). Without it the
/// folder is kept.
#[tauri::command]
pub fn delete_project(
    state: State<'_, AppState>,
    project_id: String,
    delete_files: bool,
) -> AppResult<DeleteProjectResult> {
    let directory = state
        .db
        .with_connection(|connection| database::projects::directory(connection, &project_id))?;

    let busy = state.db.with_connection(|connection| {
        Ok::<bool, crate::error::AppError>(
            database::jobs::has_active_for_project(connection, &project_id)?
                || database::pipelines::has_active_for_project(connection, &project_id)?,
        )
    })?;
    if busy {
        return Err(AppError::conflict(
            "This project is still processing. Stop its jobs before deleting it.",
        ));
    }

    let deleted = state
        .db
        .with_connection(|connection| database::projects::delete(connection, &project_id))?;
    if !deleted {
        return Err(AppError::not_found("That project no longer exists."));
    }

    let mut result = DeleteProjectResult {
        folder_moved: false,
        folder_deleted: false,
        warning: None,
    };
    if !delete_files {
        return Ok(result);
    }

    let path = PathBuf::from(&directory);
    if !path.exists() {
        return Ok(result);
    }

    match trash::delete(&path) {
        Ok(()) => result.folder_moved = true,
        Err(first) => {
            // A player or antivirus scan often releases the handle within a
            // moment; one retry is cheap and usually enough.
            std::thread::sleep(std::time::Duration::from_millis(400));
            match trash::delete(&path) {
                Ok(()) => result.folder_moved = true,
                Err(second) => match std::fs::remove_dir_all(&path) {
                    Ok(()) => {
                        result.folder_deleted = true;
                        result.warning = Some(format!(
                            "The Recycle Bin refused the folder ({second}), so it was deleted permanently."
                        ));
                    }
                    Err(third) => {
                        result.warning = Some(format!(
                            "The project was removed from the library, but its folder is still in use: {third}. Close apps using it and delete {directory} manually."
                        ));
                    }
                },
            }
            log::warn!("Recycle Bin refused {directory}: {first}");
        }
    }

    Ok(result)
}

#[tauri::command]
pub fn create_project(input: CreateProjectInput, state: State<'_, AppState>) -> AppResult<Project> {
    create_project_inner(
        &input.name,
        input.description,
        input.parent_directory.as_deref(),
        &state.db,
        &state.paths.projects_root,
    )
}

/// Core project creation, independent of Tauri so it can be integration-tested
/// against a real temporary database and directory tree. Also used by the
/// automation watcher to create its managed project.
pub(crate) fn create_project_inner(
    raw_name: &str,
    description: Option<String>,
    parent_directory: Option<&str>,
    db: &crate::database::Database,
    projects_root: &Path,
) -> AppResult<Project> {
    let name = validate_name(raw_name)?;
    let description = validate_description(description)?;
    let parent = resolve_parent(parent_directory, projects_root)?;

    let directory = filesystem::create_unique_directory(&parent, &name)?;

    let result = (|| -> AppResult<Project> {
        filesystem::create_project_tree(&directory)?;

        let id = Uuid::new_v4().to_string();
        let timestamp = now_rfc3339();
        let directory_string = display_path(&directory);

        let manifest = ProjectManifest {
            schema_version: 1,
            id: id.clone(),
            name: name.clone(),
            description: description.clone(),
            created_at: timestamp.clone(),
            updated_at: timestamp.clone(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        filesystem::atomic_write(&directory.join("project.json"), &manifest_bytes)?;

        let project = Project {
            id,
            name,
            description,
            directory: directory_string,
            created_at: timestamp.clone(),
            updated_at: timestamp,
            media_count: 0,
            analysis_job_count: 0,
            clip_count: 0,
        };

        db.with_connection(|connection| database::projects::insert(connection, &project))?;

        Ok(project)
    })();

    if result.is_err() {
        // The directory was created by us moments ago; remove the partial tree
        // rather than leaving a half-initialised project behind.
        if let Err(cleanup_error) = fs::remove_dir_all(&directory) {
            log::warn!(
                "Could not clean up partial project folder {}: {cleanup_error}",
                directory.display()
            );
        }
    }

    result
}

#[tauri::command]
pub fn list_projects(state: State<'_, AppState>) -> AppResult<Vec<Project>> {
    state.db.with_connection(database::projects::list)
}

#[tauri::command]
pub fn reveal_project(
    project_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let directory = state
        .db
        .with_connection(|connection| database::projects::directory(connection, &project_id))?;
    let path = PathBuf::from(&directory);

    if !path.is_dir() {
        return Err(AppError::not_found(format!(
            "The project folder is missing or was moved: {directory}"
        )));
    }

    let timestamp = now_rfc3339();
    state.db.with_connection(|connection| {
        database::projects::touch(connection, &project_id, &timestamp)
    })?;

    open_path(&app, &path)
}

#[tauri::command]
pub fn reveal_app_path(kind: String, app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let path = match kind.as_str() {
        "projects" => state.paths.projects_root.clone(),
        "data" => state.paths.data_dir.clone(),
        "logs" => state.paths.logs_dir.clone(),
        "database" => state.paths.database_dir().to_path_buf(),
        other => {
            return Err(AppError::validation(format!(
                "Unknown application folder: {other}"
            )))
        }
    };

    fs::create_dir_all(&path)?;
    open_path(&app, &path)
}

fn open_path(app: &AppHandle, path: &Path) -> AppResult<()> {
    app.opener()
        .open_path(display_path(path), None::<&str>)
        .map_err(|error| AppError::internal(format!("Could not open the folder: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_project_names() {
        assert!(validate_name("   ").is_err());
        assert!(validate_name(&"a".repeat(81)).is_err());
        assert_eq!(validate_name("  Episode 1  ").unwrap(), "Episode 1");
    }

    #[test]
    fn validates_description_length() {
        assert!(validate_description(Some("a".repeat(1001))).is_err());
        assert_eq!(
            validate_description(Some("  notes  ".to_string())).unwrap(),
            "notes"
        );
        assert_eq!(validate_description(None).unwrap(), "");
    }

    #[test]
    fn creates_project_tree_manifest_and_database_row() {
        use crate::database::Database;

        let temp = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&temp.path().join("test.db")).expect("database");
        let projects_root = temp.path().join("projects");

        let project = create_project_inner(
            "My Podcast",
            Some(" Episode notes ".to_string()),
            None,
            &database,
            &projects_root,
        )
        .expect("create project");

        let directory = PathBuf::from(&project.directory);
        assert!(directory.is_dir());
        assert!(directory.join("analysis/transcripts").is_dir());
        assert!(directory.join("clips/thumbnails").is_dir());
        assert!(directory.join("exports").is_dir());
        assert_eq!(project.description, "Episode notes");

        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("project.json")).expect("manifest"))
                .expect("manifest json");
        assert_eq!(manifest["id"], project.id);
        assert_eq!(manifest["name"], "My Podcast");
        assert_eq!(manifest["schemaVersion"], 1);

        let stored = database
            .with_connection(database::projects::list)
            .expect("list");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, project.id);
    }

    #[test]
    fn duplicate_names_get_separate_folders() {
        use crate::database::Database;

        let temp = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&temp.path().join("test.db")).expect("database");
        let projects_root = temp.path().join("projects");

        let first = create_project_inner("Same Name", None, None, &database, &projects_root)
            .expect("first");
        let second = create_project_inner("Same Name", None, None, &database, &projects_root)
            .expect("second");

        assert_ne!(first.directory, second.directory);
        assert!(second.directory.ends_with("Same Name (2)"));
    }

    #[test]
    fn missing_parent_directory_is_rejected() {
        use crate::database::Database;

        let temp = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&temp.path().join("test.db")).expect("database");
        let missing = temp.path().join("does-not-exist");

        let error = create_project_inner(
            "Bad Parent",
            None,
            Some(missing.to_string_lossy().as_ref()),
            &database,
            &temp.path().join("projects"),
        )
        .expect_err("missing parent");

        assert!(matches!(error, AppError::Validation(_)));
    }

    #[test]
    fn strips_windows_verbatim_prefix_for_display() {
        assert_eq!(
            display_path(Path::new(r"\\?\C:\Users\Test\Project")),
            r"C:\Users\Test\Project"
        );
        assert_eq!(
            display_path(Path::new(r"C:\Users\Test\Project")),
            r"C:\Users\Test\Project"
        );
    }
}
