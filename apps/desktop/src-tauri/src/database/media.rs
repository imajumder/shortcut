use rusqlite::{params, Connection, Row};
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// One imported source file. Media bytes are never copied into the database;
/// `path` points at the user's original file and `thumbnail_path` is relative
/// to the project directory so a project folder stays self-describing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRecord {
    pub id: String,
    pub project_id: String,
    pub path: String,
    pub file_name: String,
    pub size_bytes: i64,
    pub duration_ms: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub container: Option<String>,
    pub thumbnail_path: Option<String>,
    /// Playable proxy, relative to the project directory, when the embedded
    /// player cannot decode the source. Analysis and export keep using `path`.
    pub preview_path: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

const SELECT: &str = r#"
SELECT
    id, project_id, path, file_name, size_bytes, duration_ms, width, height,
    fps, video_codec, audio_codec, container, thumbnail_path, preview_path,
    created_at, updated_at
FROM media_files
"#;

fn map_row(row: &Row<'_>) -> rusqlite::Result<MediaRecord> {
    Ok(MediaRecord {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        path: row.get("path")?,
        file_name: row.get("file_name")?,
        size_bytes: row.get("size_bytes")?,
        duration_ms: row.get("duration_ms")?,
        width: row.get("width")?,
        height: row.get("height")?,
        fps: row.get("fps")?,
        video_codec: row.get("video_codec")?,
        audio_codec: row.get("audio_codec")?,
        container: row.get("container")?,
        thumbnail_path: row.get("thumbnail_path")?,
        preview_path: row.get("preview_path")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn insert(connection: &Connection, media: &MediaRecord) -> AppResult<()> {
    connection.execute(
        r#"
        INSERT INTO media_files (
            id, project_id, path, file_name, size_bytes, duration_ms, width,
            height, fps, video_codec, audio_codec, container, thumbnail_path,
            preview_path, created_at, updated_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
        "#,
        params![
            media.id,
            media.project_id,
            media.path,
            media.file_name,
            media.size_bytes,
            media.duration_ms,
            media.width,
            media.height,
            media.fps,
            media.video_codec,
            media.audio_codec,
            media.container,
            media.thumbnail_path,
            media.preview_path,
            media.created_at,
            media.updated_at,
        ],
    )?;
    Ok(())
}

pub fn set_preview_path(
    connection: &Connection,
    media_id: &str,
    preview_path: &str,
) -> AppResult<()> {
    connection.execute(
        "UPDATE media_files SET preview_path = ?1 WHERE id = ?2",
        params![preview_path, media_id],
    )?;
    Ok(())
}

pub fn list(connection: &Connection, project_id: &str) -> AppResult<Vec<MediaRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE project_id = ?1 ORDER BY created_at ASC, id ASC"
    ))?;
    let rows = statement
        .query_map([project_id], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get(connection: &Connection, media_id: &str) -> AppResult<Option<MediaRecord>> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_map([media_id], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub fn find_by_path(
    connection: &Connection,
    project_id: &str,
    path: &str,
) -> AppResult<Option<MediaRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE project_id = ?1 AND path = ?2 COLLATE NOCASE"
    ))?;
    let mut rows = statement.query_map(params![project_id, path], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// Delete the reference only. The user's source file is never touched.
pub fn delete(connection: &Connection, media_id: &str) -> AppResult<bool> {
    let deleted = connection.execute("DELETE FROM media_files WHERE id = ?1", [media_id])?;
    Ok(deleted > 0)
}

pub fn require(connection: &Connection, media_id: &str) -> AppResult<MediaRecord> {
    get(connection, media_id)?
        .ok_or_else(|| AppError::not_found(format!("Media {media_id} was not found.")))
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

    fn media(id: &str, path: &str) -> MediaRecord {
        MediaRecord {
            id: id.to_string(),
            project_id: "p1".to_string(),
            path: path.to_string(),
            file_name: "clip.mp4".to_string(),
            size_bytes: 2048,
            duration_ms: Some(60_000),
            width: Some(1920),
            height: Some(1080),
            fps: Some(29.97),
            video_codec: Some("h264".to_string()),
            audio_codec: Some("aac".to_string()),
            container: Some("mov,mp4,m4a".to_string()),
            thumbnail_path: Some(format!("media/thumbnails/{id}.jpg")),
            preview_path: None,
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            updated_at: "2026-01-01T00:00:00.000Z".to_string(),
        }
    }

    #[test]
    fn inserts_lists_and_reads_media() {
        let connection = connection();
        let first = media("m1", "C:/Media/one.mp4");
        insert(&connection, &first).expect("insert");

        let listed = list(&connection, "p1").expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "m1");
        assert_eq!(listed[0].fps, Some(29.97));
        assert_eq!(
            listed[0].thumbnail_path.as_deref(),
            Some("media/thumbnails/m1.jpg")
        );

        let loaded = get(&connection, "m1").expect("get").expect("exists");
        assert_eq!(loaded.file_name, "clip.mp4");
        assert!(find_by_path(&connection, "p1", "c:/media/ONE.mp4")
            .expect("find")
            .is_some());
    }

    #[test]
    fn rejects_duplicate_path_case_insensitively() {
        let connection = connection();
        insert(&connection, &media("m1", "C:/Media/one.mp4")).expect("insert");
        let duplicate = insert(&connection, &media("m2", "c:/media/one.MP4"));
        assert!(duplicate.is_err());
    }

    #[test]
    fn delete_removes_only_the_reference() {
        let connection = connection();
        insert(&connection, &media("m1", "C:/Media/one.mp4")).expect("insert");

        assert!(delete(&connection, "m1").expect("delete"));
        assert!(!delete(&connection, "m1").expect("delete again"));
        assert!(list(&connection, "p1").expect("list").is_empty());
    }

    #[test]
    fn require_reports_missing_media() {
        let connection = connection();
        let error = require(&connection, "missing").expect_err("missing");
        assert!(matches!(error, AppError::NotFound(_)));
    }
}
