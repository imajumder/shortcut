use rusqlite::{params, Connection, Row};
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// One automated processing run for a media file. The row survives restarts;
/// a run interrupted by a crash is recovered as failed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineRecord {
    pub id: String,
    pub project_id: String,
    pub media_id: String,
    pub status: String,
    pub stage: String,
    pub auto_export: bool,
    pub draft_clips: i64,
    pub aspect_ratio: String,
    pub crop_mode: String,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
    /// Every stage this run actually entered, in order.
    pub stages: Vec<String>,
}

pub const STATUS_RUNNING: &str = "running";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_CANCELLED: &str = "cancelled";

const SELECT: &str = r#"
SELECT
    id, project_id, media_id, status, stage, auto_export, draft_clips,
    aspect_ratio, crop_mode, error_message, created_at, updated_at, finished_at,
    stages_json
FROM pipeline_runs
"#;

fn map_row(row: &Row<'_>) -> rusqlite::Result<PipelineRecord> {
    let stages_json: String = row.get("stages_json")?;
    Ok(PipelineRecord {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        media_id: row.get("media_id")?,
        status: row.get("status")?,
        stage: row.get("stage")?,
        auto_export: row.get("auto_export")?,
        draft_clips: row.get("draft_clips")?,
        aspect_ratio: row.get("aspect_ratio")?,
        crop_mode: row.get("crop_mode")?,
        error_message: row.get("error_message")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        finished_at: row.get("finished_at")?,
        stages: serde_json::from_str(&stages_json).unwrap_or_default(),
    })
}

pub fn insert(connection: &Connection, record: &PipelineRecord) -> AppResult<()> {
    connection.execute(
        "INSERT INTO pipeline_runs (
            id, project_id, media_id, status, stage, auto_export, draft_clips,
            aspect_ratio, crop_mode, error_message, created_at, updated_at, finished_at,
            stages_json
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            record.id,
            record.project_id,
            record.media_id,
            record.status,
            record.stage,
            record.auto_export,
            record.draft_clips,
            record.aspect_ratio,
            record.crop_mode,
            record.error_message,
            record.created_at,
            record.updated_at,
            record.finished_at,
            serde_json::to_string(&record.stages)?,
        ],
    )?;
    Ok(())
}

pub fn get(connection: &Connection, pipeline_id: &str) -> AppResult<Option<PipelineRecord>> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_map([pipeline_id], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub fn require(connection: &Connection, pipeline_id: &str) -> AppResult<PipelineRecord> {
    get(connection, pipeline_id)?
        .ok_or_else(|| AppError::not_found(format!("Pipeline run {pipeline_id} was not found.")))
}

pub fn list_by_project(
    connection: &Connection,
    project_id: &str,
) -> AppResult<Vec<PipelineRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE project_id = ?1 ORDER BY created_at DESC, id DESC"
    ))?;
    let rows = statement
        .query_map([project_id], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn set_stage(
    connection: &Connection,
    pipeline_id: &str,
    stage: &str,
    now: &str,
) -> AppResult<bool> {
    let existing: Option<String> = connection
        .query_row(
            "SELECT stages_json FROM pipeline_runs
             WHERE id = ?1 AND status = 'running'",
            [pipeline_id],
            |row| row.get(0),
        )
        .ok();
    let Some(stages_json) = existing else {
        return Ok(false);
    };

    let mut stages: Vec<String> = serde_json::from_str(&stages_json).unwrap_or_default();
    if stages.last().map(String::as_str) != Some(stage) {
        stages.push(stage.to_string());
    }

    connection.execute(
        "UPDATE pipeline_runs SET stage = ?1, stages_json = ?2, updated_at = ?3
         WHERE id = ?4 AND status = 'running'",
        params![stage, serde_json::to_string(&stages)?, now, pipeline_id],
    )?;
    Ok(true)
}

/// Finish exactly once; later calls do nothing.
pub fn finish(
    connection: &Connection,
    pipeline_id: &str,
    status: &str,
    error_message: Option<&str>,
    now: &str,
) -> AppResult<bool> {
    if !matches!(status, STATUS_COMPLETED | STATUS_FAILED | STATUS_CANCELLED) {
        return Err(AppError::validation(format!(
            "Invalid terminal pipeline status: {status}"
        )));
    }
    let changed = connection.execute(
        "UPDATE pipeline_runs
         SET status = ?1, error_message = ?2, finished_at = ?3, updated_at = ?3
         WHERE id = ?4 AND status = 'running'",
        params![status, error_message, now, pipeline_id],
    )?;
    Ok(changed > 0)
}

pub fn has_active_for_media(connection: &Connection, media_id: &str) -> AppResult<bool> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM pipeline_runs WHERE media_id = ?1 AND status = 'running'",
        [media_id],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

pub fn has_active_for_project(connection: &Connection, project_id: &str) -> AppResult<bool> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM pipeline_runs WHERE project_id = ?1 AND status = 'running'",
        [project_id],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

pub fn recover_interrupted(connection: &Connection, now: &str) -> AppResult<usize> {
    let changed = connection.execute(
        "UPDATE pipeline_runs
         SET status = 'failed',
             error_message = 'Shortcut stopped before this run finished. Start it again.',
             finished_at = ?1,
             updated_at = ?1
         WHERE status = 'running'",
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
    }

    fn pipeline(id: &str) -> PipelineRecord {
        PipelineRecord {
            id: id.to_string(),
            project_id: "p1".to_string(),
            media_id: "m1".to_string(),
            status: STATUS_RUNNING.to_string(),
            stage: "transcribe".to_string(),
            auto_export: true,
            draft_clips: 3,
            aspect_ratio: "9:16".to_string(),
            crop_mode: "center".to_string(),
            error_message: None,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
            finished_at: None,
            stages: vec!["transcribe".to_string()],
        }
    }

    #[test]
    fn tracks_a_run_through_its_stages() {
        let connection = connection();
        insert(&connection, &pipeline("r1")).expect("insert");
        assert!(has_active_for_media(&connection, "m1").expect("active"));

        assert!(set_stage(&connection, "r1", "highlights", "t1").expect("stage"));
        assert!(set_stage(&connection, "r1", "highlights", "t1").expect("repeat stage"));
        assert!(finish(&connection, "r1", STATUS_COMPLETED, None, "t2").expect("finish"));
        assert!(!finish(&connection, "r1", STATUS_FAILED, Some("late"), "t3").expect("late"));
        assert!(!set_stage(&connection, "r1", "clips", "t3").expect("late stage"));

        let stored = require(&connection, "r1").expect("stored");
        assert_eq!(stored.stage, "highlights");
        assert_eq!(stored.stages, vec!["transcribe", "highlights"]);
        assert_eq!(stored.status, STATUS_COMPLETED);
        assert_eq!(stored.finished_at.as_deref(), Some("t2"));
        assert!(!has_active_for_media(&connection, "m1").expect("active"));
    }

    #[test]
    fn recovers_interrupted_runs() {
        let connection = connection();
        insert(&connection, &pipeline("r1")).expect("insert");
        insert(&connection, &pipeline("r2")).expect("insert");
        finish(&connection, "r2", STATUS_CANCELLED, None, "t1").expect("cancel");

        assert_eq!(recover_interrupted(&connection, "t2").expect("recover"), 1);
        assert_eq!(
            require(&connection, "r1").expect("r1").status,
            STATUS_FAILED
        );
        assert_eq!(
            require(&connection, "r2").expect("r2").status,
            STATUS_CANCELLED
        );
    }

    #[test]
    fn rejects_invalid_terminal_status() {
        let connection = connection();
        insert(&connection, &pipeline("r1")).expect("insert");
        assert!(finish(&connection, "r1", STATUS_RUNNING, None, "t").is_err());
    }
}
