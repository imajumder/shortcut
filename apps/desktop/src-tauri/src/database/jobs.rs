use rusqlite::{params, Connection, Row};
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// One persisted analysis job. The row is written before the engine starts
/// working, updated from real engine events, and left in a terminal state even
/// if the engine crashes (recovered on the next launch).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRecord {
    pub id: String,
    pub project_id: String,
    pub media_id: Option<String>,
    pub job_type: String,
    pub status: String,
    pub progress: f64,
    pub current_stage: Option<String>,
    pub error_message: Option<String>,
    pub result_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

pub const STATUS_QUEUED: &str = "queued";
pub const STATUS_RUNNING: &str = "running";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_FAILED: &str = "failed";
pub const STATUS_CANCELLED: &str = "cancelled";

const SELECT: &str = r#"
SELECT
    id, project_id, media_id, job_type, status, progress, current_stage,
    error_message, result_json, created_at, updated_at, started_at, finished_at
FROM analysis_jobs
"#;

fn map_row(row: &Row<'_>) -> rusqlite::Result<JobRecord> {
    Ok(JobRecord {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        media_id: row.get("media_id")?,
        job_type: row.get("job_type")?,
        status: row.get("status")?,
        progress: row.get("progress")?,
        current_stage: row.get("current_stage")?,
        error_message: row.get("error_message")?,
        result_json: row.get("result_json")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        started_at: row.get("started_at")?,
        finished_at: row.get("finished_at")?,
    })
}

pub fn insert(connection: &Connection, job: &JobRecord) -> AppResult<()> {
    connection.execute(
        r#"
        INSERT INTO analysis_jobs (
            id, project_id, media_id, job_type, status, progress,
            current_stage, error_message, result_json, created_at, updated_at,
            started_at, finished_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
        "#,
        params![
            job.id,
            job.project_id,
            job.media_id,
            job.job_type,
            job.status,
            job.progress,
            job.current_stage,
            job.error_message,
            job.result_json,
            job.created_at,
            job.updated_at,
            job.started_at,
            job.finished_at,
        ],
    )?;
    Ok(())
}

pub fn get(connection: &Connection, job_id: &str) -> AppResult<Option<JobRecord>> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_map([job_id], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub fn list_by_project(connection: &Connection, project_id: &str) -> AppResult<Vec<JobRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE project_id = ?1 ORDER BY created_at DESC, id DESC"
    ))?;
    let rows = statement
        .query_map([project_id], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Transition queued → running. Returns false if the job was cancelled first.
pub fn mark_running(connection: &Connection, job_id: &str, now: &str) -> AppResult<bool> {
    let changed = connection.execute(
        "UPDATE analysis_jobs
         SET status = 'running', started_at = COALESCE(started_at, ?1),
             updated_at = ?1
         WHERE id = ?2 AND status = 'queued'",
        params![now, job_id],
    )?;
    Ok(changed > 0)
}

/// Progress is only accepted while running, so a late event cannot revive a
/// terminal job.
pub fn update_progress(
    connection: &Connection,
    job_id: &str,
    progress: f64,
    stage: Option<&str>,
    now: &str,
) -> AppResult<bool> {
    let clamped = progress.clamp(0.0, 1.0);
    let changed = connection.execute(
        "UPDATE analysis_jobs
         SET progress = ?1, current_stage = COALESCE(?2, current_stage), updated_at = ?3
         WHERE id = ?4 AND status = 'running'",
        params![clamped, stage, now, job_id],
    )?;
    Ok(changed > 0)
}

/// Update the human-readable stage without changing progress. Accepted while
/// the job is still queued or running.
pub fn set_stage(connection: &Connection, job_id: &str, stage: &str, now: &str) -> AppResult<bool> {
    let changed = connection.execute(
        "UPDATE analysis_jobs SET current_stage = ?1, updated_at = ?2
         WHERE id = ?3 AND status IN ('queued', 'running')",
        params![stage, now, job_id],
    )?;
    Ok(changed > 0)
}

/// Finish a job exactly once. Terminal statuses are never overwritten.
pub fn finish(
    connection: &Connection,
    job_id: &str,
    status: &str,
    result_json: Option<&str>,
    error_message: Option<&str>,
    now: &str,
) -> AppResult<bool> {
    if !matches!(status, STATUS_COMPLETED | STATUS_FAILED | STATUS_CANCELLED) {
        return Err(AppError::validation(format!(
            "Invalid terminal job status: {status}"
        )));
    }

    let changed = connection.execute(
        "UPDATE analysis_jobs
         SET status = ?1,
             progress = CASE WHEN ?1 = 'completed' THEN 1.0 ELSE progress END,
             result_json = COALESCE(?2, result_json),
             error_message = ?3,
             finished_at = ?4,
             updated_at = ?4
         WHERE id = ?5 AND status IN ('queued', 'running')",
        params![status, result_json, error_message, now, job_id],
    )?;
    Ok(changed > 0)
}

/// A job can only be interrupted by an engine or app crash; on the next launch
/// nothing is running, so such rows must not stay "running" forever.
pub fn recover_interrupted(connection: &Connection, now: &str) -> AppResult<usize> {
    let changed = connection.execute(
        "UPDATE analysis_jobs
         SET status = 'failed',
             error_message = 'Shortcut stopped before this job finished. Run it again.',
             finished_at = ?1,
             updated_at = ?1
         WHERE status IN ('queued', 'running')",
        params![now],
    )?;
    Ok(changed)
}

/// True while any job of this project is queued or running, which blocks
/// deleting the project out from under a worker.
pub fn has_active_for_project(connection: &Connection, project_id: &str) -> AppResult<bool> {
    let count: i64 = connection.query_row(
        "SELECT COUNT(*) FROM analysis_jobs
         WHERE project_id = ?1 AND status IN ('queued', 'running')",
        [project_id],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

pub fn require(connection: &Connection, job_id: &str) -> AppResult<JobRecord> {
    get(connection, job_id)?
        .ok_or_else(|| AppError::not_found(format!("Job {job_id} was not found.")))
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
    }

    fn job(id: &str) -> JobRecord {
        JobRecord {
            id: id.to_string(),
            project_id: "p1".to_string(),
            media_id: None,
            job_type: "media_fingerprint".to_string(),
            status: STATUS_QUEUED.to_string(),
            progress: 0.0,
            current_stage: None,
            error_message: None,
            result_json: None,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
            started_at: None,
            finished_at: None,
        }
    }

    #[test]
    fn runs_a_job_through_its_lifecycle() {
        let connection = connection();
        insert(&connection, &job("j1")).expect("insert");

        assert!(mark_running(&connection, "j1", "t1").expect("running"));
        assert!(!mark_running(&connection, "j1", "t1").expect("already running"));

        assert!(update_progress(&connection, "j1", 0.5, Some("hashing"), "t2").expect("progress"));
        assert!(finish(
            &connection,
            "j1",
            STATUS_COMPLETED,
            Some("{\"sha256\":\"abc\"}"),
            None,
            "t3"
        )
        .expect("finish"));

        let stored = require(&connection, "j1").expect("stored");
        assert_eq!(stored.status, STATUS_COMPLETED);
        assert_eq!(stored.progress, 1.0);
        assert_eq!(stored.current_stage.as_deref(), Some("hashing"));
        assert_eq!(stored.result_json.as_deref(), Some("{\"sha256\":\"abc\"}"));
        assert_eq!(stored.finished_at.as_deref(), Some("t3"));
    }

    #[test]
    fn late_events_cannot_change_a_terminal_job() {
        let connection = connection();
        insert(&connection, &job("j1")).expect("insert");
        mark_running(&connection, "j1", "t1").expect("running");
        finish(&connection, "j1", STATUS_CANCELLED, None, None, "t2").expect("cancel");

        assert!(!update_progress(&connection, "j1", 0.9, Some("hashing"), "t3").expect("late"));
        assert!(!finish(&connection, "j1", STATUS_COMPLETED, None, None, "t3").expect("late"));

        let stored = require(&connection, "j1").expect("stored");
        assert_eq!(stored.status, STATUS_CANCELLED);
        assert_eq!(stored.progress, 0.0);
    }

    #[test]
    fn rejects_invalid_terminal_status() {
        let connection = connection();
        insert(&connection, &job("j1")).expect("insert");
        assert!(finish(&connection, "j1", STATUS_RUNNING, None, None, "t1").is_err());
    }

    #[test]
    fn recovers_jobs_left_running_by_a_crash() {
        let connection = connection();
        insert(&connection, &job("queued")).expect("insert queued");
        insert(&connection, &job("running")).expect("insert running");
        mark_running(&connection, "running", "t1").expect("running");
        insert(&connection, &job("done")).expect("insert done");
        finish(&connection, "done", STATUS_COMPLETED, None, None, "t1").expect("done");

        assert_eq!(recover_interrupted(&connection, "t2").expect("recover"), 2);
        assert_eq!(
            require(&connection, "queued").expect("queued").status,
            STATUS_FAILED
        );
        assert_eq!(
            require(&connection, "running").expect("running").status,
            STATUS_FAILED
        );
        assert_eq!(
            require(&connection, "done").expect("done").status,
            STATUS_COMPLETED
        );
    }

    #[test]
    fn lists_jobs_newest_first_per_project() {
        let connection = connection();
        let mut first = job("j1");
        first.created_at = "2026-01-01T00:00:00.000Z".to_string();
        let mut second = job("j2");
        second.created_at = "2026-01-02T00:00:00.000Z".to_string();
        insert(&connection, &first).expect("first");
        insert(&connection, &second).expect("second");

        let listed = list_by_project(&connection, "p1").expect("list");
        assert_eq!(
            listed
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["j2", "j1"]
        );
    }
}
