use rusqlite::{params, Connection, Row};
use serde::Serialize;
use uuid::Uuid;

use crate::error::AppResult;

/// Captions for a clip. One row per clip: regenerating or saving replaces it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleRecord {
    pub id: String,
    pub clip_id: String,
    pub format: String,
    pub content: String,
    pub style_json: String,
    pub created_at: String,
}

const SELECT: &str = r#"
SELECT id, clip_id, format, content, style_json, created_at
FROM subtitles
"#;

fn map_row(row: &Row<'_>) -> rusqlite::Result<SubtitleRecord> {
    Ok(SubtitleRecord {
        id: row.get("id")?,
        clip_id: row.get("clip_id")?,
        format: row.get("format")?,
        content: row.get("content")?,
        style_json: row.get("style_json")?,
        created_at: row.get("created_at")?,
    })
}

pub fn get_by_clip(connection: &Connection, clip_id: &str) -> AppResult<Option<SubtitleRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE clip_id = ?1 ORDER BY created_at DESC"
    ))?;
    let mut rows = statement.query_map([clip_id], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

pub fn replace_for_clip(
    connection: &Connection,
    clip_id: &str,
    format: &str,
    content: &str,
    now: &str,
) -> AppResult<SubtitleRecord> {
    let id = Uuid::new_v4().to_string();
    let transaction = connection.unchecked_transaction()?;
    // Regenerating the text must not throw away the chosen caption style.
    let style: String = transaction
        .query_row(
            "SELECT style_json FROM subtitles WHERE clip_id = ?1 ORDER BY created_at DESC LIMIT 1",
            [clip_id],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| "{}".to_string());
    transaction.execute("DELETE FROM subtitles WHERE clip_id = ?1", [clip_id])?;
    transaction.execute(
        "INSERT INTO subtitles (id, clip_id, format, content, style_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, clip_id, format, content, style, now],
    )?;
    transaction.commit()?;

    get_by_clip(connection, clip_id)?
        .ok_or_else(|| crate::error::AppError::internal("The saved captions could not be read."))
}

pub fn delete_for_clip(connection: &Connection, clip_id: &str) -> AppResult<bool> {
    let deleted = connection.execute("DELETE FROM subtitles WHERE clip_id = ?1", [clip_id])?;
    Ok(deleted > 0)
}

/// Store the caption preset without touching the editable SRT text.
pub fn set_style(
    connection: &Connection,
    clip_id: &str,
    preset: &str,
    _now: &str,
) -> AppResult<SubtitleRecord> {
    let style = serde_json::json!({ "preset": crate::captions::normalize_preset(preset) })
        .to_string();
    let changed = connection.execute(
        "UPDATE subtitles SET style_json = ?1 WHERE clip_id = ?2",
        params![style, clip_id],
    )?;
    if changed == 0 {
        return Err(crate::error::AppError::not_found(
            "Generate the captions before choosing a style.",
        ));
    }
    get_by_clip(connection, clip_id)?
        .ok_or_else(|| crate::error::AppError::internal("The saved captions could not be read."))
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
                "INSERT INTO clips (id, project_id, name, created_at, updated_at)
                 VALUES ('c1', 'p1', 'Clip', '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("clip");
        connection
    }

    #[test]
    fn replaces_and_deletes_captions_per_clip() {
        let connection = connection();
        assert!(get_by_clip(&connection, "c1").expect("get").is_none());

        let first = replace_for_clip(
            &connection,
            "c1",
            "srt",
            "1\n00:00:00,000 --> 00:00:01,000\nOne\n",
            "2026-01-02",
        )
        .expect("first");
        let second = replace_for_clip(
            &connection,
            "c1",
            "srt",
            "1\n00:00:00,000 --> 00:00:02,000\nTwo\n",
            "2026-01-03",
        )
        .expect("second");

        assert_ne!(first.id, second.id);
        let stored = get_by_clip(&connection, "c1")
            .expect("get")
            .expect("exists");
        assert_eq!(stored.content, "1\n00:00:00,000 --> 00:00:02,000\nTwo\n");
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM subtitles", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1, "a clip has at most one caption row");

        assert!(delete_for_clip(&connection, "c1").expect("delete"));
        assert!(!delete_for_clip(&connection, "c1").expect("delete again"));
    }
}
