use rusqlite::{params, Connection, Row};
use serde::Serialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRecord {
    pub id: String,
    pub project_id: String,
    pub clip_id: String,
    pub preset: String,
    pub output_path: Option<String>,
    pub status: String,
    pub progress: f64,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
}

pub const STATUS_RUNNING: &str = "running";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_CANCELLED: &str = "cancelled";

const SELECT: &str = r#"
SELECT
    id, project_id, clip_id, preset, output_path, status, progress,
    error_message, created_at, updated_at, completed_at
FROM export_jobs
"#;

fn map_row(row: &Row<'_>) -> rusqlite::Result<ExportRecord> {
    Ok(ExportRecord {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        clip_id: row.get("clip_id")?,
        preset: row.get("preset")?,
        output_path: row.get("output_path")?,
        status: row.get("status")?,
        progress: row.get("progress")?,
        error_message: row.get("error_message")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        completed_at: row.get("completed_at")?,
    })
}

pub fn insert(connection: &Connection, export: &ExportRecord) -> AppResult<()> {
    connection.execute(
        "INSERT INTO export_jobs
            (id, project_id, clip_id, preset, output_path, status, progress,
             error_message, created_at, updated_at, completed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            export.id,
            export.project_id,
            export.clip_id,
            export.preset,
            export.output_path,
            export.status,
            export.progress,
            export.error_message,
            export.created_at,
            export.updated_at,
            export.completed_at,
        ],
    )?;
    Ok(())
}

pub fn get(connection: &Connection, export_id: &str) -> AppResult<Option<ExportRecord>> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_map([export_id], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub fn require(connection: &Connection, export_id: &str) -> AppResult<ExportRecord> {
    get(connection, export_id)?
        .ok_or_else(|| AppError::not_found(format!("Export {export_id} was not found.")))
}

pub fn list_by_project(connection: &Connection, project_id: &str) -> AppResult<Vec<ExportRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE project_id = ?1 ORDER BY created_at DESC, id DESC"
    ))?;
    let rows = statement
        .query_map([project_id], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn update_progress(
    connection: &Connection,
    export_id: &str,
    progress: f64,
    now: &str,
) -> AppResult<bool> {
    let clamped = progress.clamp(0.0, 1.0);
    let changed = connection.execute(
        "UPDATE export_jobs SET progress = ?1, updated_at = ?2
         WHERE id = ?3 AND status = 'running'",
        params![clamped, now, export_id],
    )?;
    Ok(changed > 0)
}

/// Finish an export exactly once. Returns false if it was already terminal.
pub fn finish(
    connection: &Connection,
    export_id: &str,
    status: &str,
    output_path: Option<&str>,
    error_message: Option<&str>,
    now: &str,
) -> AppResult<bool> {
    if !matches!(status, STATUS_COMPLETED | STATUS_FAILED | STATUS_CANCELLED) {
        return Err(AppError::validation(format!(
            "Invalid terminal export status: {status}"
        )));
    }

    let changed = connection.execute(
        "UPDATE export_jobs
         SET status = ?1,
             progress = CASE WHEN ?1 = 'completed' THEN 1.0 ELSE progress END,
             output_path = COALESCE(?2, output_path),
             error_message = ?3,
             completed_at = ?4,
             updated_at = ?4
         WHERE id = ?5 AND status IN ('queued', 'running')",
        params![status, output_path, error_message, now, export_id],
    )?;
    Ok(changed > 0)
}

/// Exports cannot survive a restart (no process is rendering them).
pub fn recover_interrupted(connection: &Connection, now: &str) -> AppResult<usize> {
    let changed = connection.execute(
        "UPDATE export_jobs
         SET status = 'failed',
             error_message = 'ClipForge stopped before this export finished. Start it again.',
             completed_at = ?1,
             updated_at = ?1
         WHERE status IN ('queued', 'running')",
        params![now],
    )?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::schema;

    fn connection() -> Connection {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        schema::migrate(&mut connection).expect("migrate");
        connection
            .execute(
                "INSERT INTO projects (id, name, description, directory, created_at, updated_at)
                 VALUES ('p1', 'Project', '', 'C:/Project', '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("project");
        connection
            .execute(
                "INSERT INTO media_files (id, project_id, path, file_name, size_bytes, created_at, updated_at)
                 VALUES ('m1', 'p1', 'C:/Media/a.mp4', 'a.mp4', 10, '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("media");
        connection
            .execute(
                "INSERT INTO clips (id, project_id, media_id, name, created_at, updated_at)
                 VALUES ('c1', 'p1', 'm1', 'Clip', '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("clip");
        connection
    }

    fn export(id: &str) -> ExportRecord {
        ExportRecord {
            id: id.to_string(),
            project_id: "p1".to_string(),
            clip_id: "c1".to_string(),
            preset: "mp4-h264".to_string(),
            output_path: None,
            status: STATUS_RUNNING.to_string(),
            progress: 0.0,
            error_message: None,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
            completed_at: None,
        }
    }

    #[test]
    fn tracks_progress_and_finishes_once() {
        let connection = connection();
        insert(&connection, &export("e1")).expect("insert");

        assert!(update_progress(&connection, "e1", 0.4, "t1").expect("progress"));
        assert!(finish(
            &connection,
            "e1",
            STATUS_COMPLETED,
            Some("C:/out.mp4"),
            None,
            "t2"
        )
        .expect("finish"));
        assert!(
            !finish(&connection, "e1", STATUS_FAILED, None, Some("late"), "t3")
                .expect("late finish")
        );
        assert!(!update_progress(&connection, "e1", 0.9, "t4").expect("late progress"));

        let stored = require(&connection, "e1").expect("stored");
        assert_eq!(stored.status, STATUS_COMPLETED);
        assert_eq!(stored.progress, 1.0);
        assert_eq!(stored.output_path.as_deref(), Some("C:/out.mp4"));
        assert_eq!(stored.completed_at.as_deref(), Some("t2"));
    }

    #[test]
    fn rejects_invalid_terminal_status() {
        let connection = connection();
        insert(&connection, &export("e1")).expect("insert");
        assert!(finish(&connection, "e1", STATUS_RUNNING, None, None, "t").is_err());
    }

    #[test]
    fn recovers_exports_left_running() {
        let connection = connection();
        insert(&connection, &export("e1")).expect("insert");
        insert(&connection, &export("e2")).expect("insert");
        finish(&connection, "e2", STATUS_CANCELLED, None, None, "t1").expect("cancel");

        assert_eq!(recover_interrupted(&connection, "t2").expect("recover"), 1);
        assert_eq!(
            require(&connection, "e1").expect("e1").status,
            STATUS_FAILED
        );
        assert_eq!(
            require(&connection, "e2").expect("e2").status,
            STATUS_CANCELLED
        );
    }
}
