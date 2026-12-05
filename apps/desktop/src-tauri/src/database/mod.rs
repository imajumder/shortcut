pub mod clips;
pub mod exports;
pub mod highlights;
pub mod jobs;
pub mod media;
pub mod pipelines;
pub mod projects;
pub mod scenes;
pub mod schema;
pub mod settings;
pub mod subtitles;
pub mod transcripts;

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

use crate::error::{AppError, AppResult};

/// SQLite connection owned by the Rust core. The renderer never opens the
/// database directly; all writes go through typed functions in this module.
/// Cloning shares the same connection so blocking media work can move to a
/// worker thread without borrowing Tauri state across an await point.
#[derive(Clone)]
pub struct Database {
    connection: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> AppResult<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        schema::migrate(&mut connection)?;

        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> AppResult<Self> {
        let mut connection = Connection::open_in_memory()?;
        schema::migrate(&mut connection)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    /// Run a closure with the shared connection. Short, synchronous queries
    /// only; long work belongs in a background job.
    pub fn with_connection<T>(
        &self,
        operation: impl FnOnce(&Connection) -> AppResult<T>,
    ) -> AppResult<T> {
        let guard = self
            .connection
            .lock()
            .map_err(|_| AppError::internal("The project database lock was poisoned."))?;
        operation(&guard)
    }
}

pub use projects::Project;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_and_migrates_in_memory_database() {
        let database = Database::open_in_memory().expect("database");
        let version: i64 = database
            .with_connection(|connection| {
                Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
            })
            .expect("version");
        assert_eq!(version, schema::SCHEMA_VERSION);
    }

    #[test]
    fn projects_survive_closing_and_reopening_the_database() {
        use projects::Project;

        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("clipforge.db");

        {
            let database = Database::open(&path).expect("open");
            database
                .with_connection(|connection| {
                    projects::insert(
                        connection,
                        &Project {
                            id: "persisted".to_string(),
                            name: "Persisted Project".to_string(),
                            description: String::new(),
                            directory: temp.path().join("project").to_string_lossy().into_owned(),
                            created_at: "2026-01-01T00:00:00.000Z".to_string(),
                            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
                            media_count: 0,
                            analysis_job_count: 0,
                            clip_count: 0,
                        },
                    )
                })
                .expect("insert");
        }

        // Simulate a fresh application start against the same file.
        let reopened = Database::open(&path).expect("reopen");
        let stored = reopened
            .with_connection(projects::list)
            .expect("list after reopen");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, "persisted");
    }
}
