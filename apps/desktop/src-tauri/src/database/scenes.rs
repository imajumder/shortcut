use rusqlite::{params, Connection, Row};
use serde::Serialize;
use uuid::Uuid;

use crate::error::AppResult;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneRecord {
    pub id: String,
    pub media_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub thumbnail_path: Option<String>,
    /// Horizontal center of the detected subject, 0..1.
    pub subject_x: Option<f64>,
    pub face_confidence: Option<f64>,
    /// "subject", "action" or "static".
    pub label: Option<String>,
    pub created_at: String,
}

/// One scene to store. `Default` keeps the call sites short.
#[derive(Debug, Clone, Default)]
pub struct NewScene {
    pub start_ms: i64,
    pub end_ms: i64,
    pub thumbnail: Option<String>,
    pub subject_x: Option<f64>,
    pub face_confidence: Option<f64>,
    pub label: Option<String>,
}

const SELECT: &str = r#"
SELECT id, media_id, start_ms, end_ms, thumbnail_path, subject_x,
       face_confidence, label, created_at
FROM scenes
"#;

fn map_row(row: &Row<'_>) -> rusqlite::Result<SceneRecord> {
    Ok(SceneRecord {
        id: row.get("id")?,
        media_id: row.get("media_id")?,
        start_ms: row.get("start_ms")?,
        end_ms: row.get("end_ms")?,
        thumbnail_path: row.get("thumbnail_path")?,
        subject_x: row.get("subject_x")?,
        face_confidence: row.get("face_confidence")?,
        label: row.get("label")?,
        created_at: row.get("created_at")?,
    })
}

pub fn list_by_media(connection: &Connection, media_id: &str) -> AppResult<Vec<SceneRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE media_id = ?1 ORDER BY start_ms ASC"
    ))?;
    let rows = statement
        .query_map([media_id], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Replace every scene for a media file in one transaction. `thumbnail_path`
/// is relative to the project directory.
pub fn replace_for_media(
    connection: &Connection,
    media_id: &str,
    scenes: &[NewScene],
    now: &str,
) -> AppResult<usize> {
    let transaction = connection.unchecked_transaction()?;
    transaction.execute("DELETE FROM scenes WHERE media_id = ?1", [media_id])?;

    {
        let mut statement = transaction.prepare(
            "INSERT INTO scenes
                (id, media_id, start_ms, end_ms, score, thumbnail_path,
                 subject_x, face_confidence, label, created_at)
             VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for scene in scenes {
            statement.execute(params![
                Uuid::new_v4().to_string(),
                media_id,
                scene.start_ms,
                scene.end_ms,
                scene.thumbnail,
                scene.subject_x,
                scene.face_confidence,
                scene.label,
                now
            ])?;
        }
    }

    transaction.commit()?;
    Ok(scenes.len())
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

    #[test]
    fn replaces_and_lists_scenes_in_time_order() {
        let connection = connection();
        let first = vec![
            NewScene {
                start_ms: 0,
                end_ms: 1000,
                thumbnail: Some("analysis/scenes/m1/j1/scene-0000.jpg".to_string()),
                subject_x: Some(0.42),
                face_confidence: Some(0.8),
                label: Some("subject".to_string()),
            },
            NewScene {
                start_ms: 1000,
                end_ms: 2500,
                ..Default::default()
            },
        ];
        assert_eq!(
            replace_for_media(&connection, "m1", &first, "2026-01-02").expect("first"),
            2
        );

        let stored = list_by_media(&connection, "m1").expect("list");
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].start_ms, 0);
        assert!(stored[0].thumbnail_path.is_some());
        assert_eq!(stored[0].subject_x, Some(0.42));
        assert_eq!(stored[0].label.as_deref(), Some("subject"));
        assert!(stored[1].thumbnail_path.is_none());

        let second = vec![NewScene {
            start_ms: 0,
            end_ms: 4000,
            ..Default::default()
        }];
        replace_for_media(&connection, "m1", &second, "2026-01-03").expect("second");
        let stored = list_by_media(&connection, "m1").expect("list");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].end_ms, 4000);
    }
}
