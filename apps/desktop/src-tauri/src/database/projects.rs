use rusqlite::{params, Connection, Row};
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// Project summary returned to the renderer. Counts are computed by SQLite so
/// the UI never has to guess or fabricate activity numbers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub directory: String,
    pub created_at: String,
    pub updated_at: String,
    pub media_count: i64,
    pub analysis_job_count: i64,
    pub clip_count: i64,
}

const PROJECT_SELECT: &str = r#"
SELECT
    p.id,
    p.name,
    p.description,
    p.directory,
    p.created_at,
    p.updated_at,
    (SELECT COUNT(*) FROM media_files m WHERE m.project_id = p.id) AS media_count,
    (SELECT COUNT(*) FROM analysis_jobs j WHERE j.project_id = p.id) AS analysis_job_count,
    (SELECT COUNT(*) FROM clips c WHERE c.project_id = p.id) AS clip_count
FROM projects p
"#;

fn map_project(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        directory: row.get("directory")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        media_count: row.get("media_count")?,
        analysis_job_count: row.get("analysis_job_count")?,
        clip_count: row.get("clip_count")?,
    })
}

pub fn insert(connection: &Connection, project: &Project) -> AppResult<()> {
    connection.execute(
        r#"
        INSERT INTO projects
            (id, name, description, directory, project_json_version, created_at, updated_at, last_opened_at)
        VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, ?5)
        "#,
        params![
            project.id,
            project.name,
            project.description,
            project.directory,
            project.created_at,
            project.updated_at,
        ],
    )?;
    Ok(())
}

pub fn list(connection: &Connection) -> AppResult<Vec<Project>> {
    let mut statement = connection.prepare(&format!(
        "{PROJECT_SELECT} ORDER BY p.updated_at DESC, p.created_at DESC"
    ))?;
    let rows = statement
        .query_map([], map_project)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

#[allow(dead_code)] // Used by the project workspace introduced in Milestone 2.
pub fn get(connection: &Connection, project_id: &str) -> AppResult<Option<Project>> {
    let mut statement = connection.prepare(&format!("{PROJECT_SELECT} WHERE p.id = ?1"))?;
    let mut rows = statement.query_map([project_id], map_project)?;

    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub fn directory(connection: &Connection, project_id: &str) -> AppResult<String> {
    let directory: Option<String> = connection
        .query_row(
            "SELECT directory FROM projects WHERE id = ?1",
            [project_id],
            |row| row.get(0),
        )
        .ok();

    directory.ok_or_else(|| AppError::not_found(format!("Project {project_id} was not found.")))
}

/// Remove a project row. Every child table (media, jobs, clips, exports,
/// pipeline runs) cascades from `projects`, so one statement is enough. The
/// project folder on disk is handled by the caller.
pub fn delete(connection: &Connection, project_id: &str) -> AppResult<bool> {
    let deleted = connection.execute("DELETE FROM projects WHERE id = ?1", [project_id])?;
    Ok(deleted > 0)
}

pub fn touch(connection: &Connection, project_id: &str, timestamp: &str) -> AppResult<()> {
    connection.execute(
        "UPDATE projects SET last_opened_at = ?1 WHERE id = ?2",
        params![timestamp, project_id],
    )?;
    Ok(())
}

/// Record real project activity (media import, and later analysis/edits).
pub fn touch_updated(connection: &Connection, project_id: &str, timestamp: &str) -> AppResult<()> {
    connection.execute(
        "UPDATE projects SET updated_at = ?1, last_opened_at = ?1 WHERE id = ?2",
        params![timestamp, project_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::schema;

    fn project(id: &str, name: &str, directory: &str) -> Project {
        Project {
            id: id.to_string(),
            name: name.to_string(),
            description: "A test project".to_string(),
            directory: directory.to_string(),
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
            media_count: 0,
            analysis_job_count: 0,
            clip_count: 0,
        }
    }

    fn connection() -> Connection {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        schema::migrate(&mut connection).expect("migrate");
        connection
    }

    #[test]
    fn inserts_lists_and_reads_projects() {
        let connection = connection();
        let project = project("p1", "Episode 1", "C:/Projects/Episode 1");

        insert(&connection, &project).expect("insert");

        let projects = list(&connection).expect("list");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "Episode 1");
        assert_eq!(projects[0].media_count, 0);

        let loaded = get(&connection, "p1").expect("get").expect("exists");
        assert_eq!(loaded.directory, "C:/Projects/Episode 1");
    }

    #[test]
    fn missing_project_returns_none() {
        let connection = connection();
        assert!(get(&connection, "missing").expect("get").is_none());
    }

    #[test]
    fn duplicate_directory_is_rejected() {
        let connection = connection();
        insert(&connection, &project("p1", "One", "C:/Projects/Same")).expect("first");

        let duplicate = insert(&connection, &project("p2", "Two", "C:/Projects/Same"));
        assert!(duplicate.is_err());
    }

    #[test]
    fn directory_lookup_reports_missing_project() {
        let connection = connection();
        let error = directory(&connection, "missing").expect_err("missing project");
        assert!(matches!(error, AppError::NotFound(_)));
    }
}
