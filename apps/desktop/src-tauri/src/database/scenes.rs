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
    /// Three-frame strip image, relative to the project directory.
    pub filmstrip_path: Option<String>,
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
    pub filmstrip: Option<String>,
    pub subject_x: Option<f64>,
    pub face_confidence: Option<f64>,
    pub label: Option<String>,
}

const SELECT: &str = r#"
SELECT id, media_id, start_ms, end_ms, thumbnail_path, filmstrip_path, subject_x,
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
        filmstrip_path: row.get("filmstrip_path")?,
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
                 filmstrip_path, subject_x, face_confidence, label, created_at)
             VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        for scene in scenes {
            statement.execute(params![
                Uuid::new_v4().to_string(),
                media_id,
                scene.start_ms,
                scene.end_ms,
                scene.thumbnail,
                scene.filmstrip,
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

pub fn get(connection: &Connection, scene_id: &str) -> AppResult<Option<SceneRecord>> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_map([scene_id], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// Join two scenes of the same media into one covering both.
pub fn merge(
    connection: &Connection,
    first_id: &str,
    second_id: &str,
    now: &str,
) -> AppResult<SceneRecord> {
    let first = get(connection, first_id)?
        .ok_or_else(|| crate::error::AppError::not_found("That scene no longer exists."))?;
    let second = get(connection, second_id)?
        .ok_or_else(|| crate::error::AppError::not_found("That scene no longer exists."))?;
    if first.media_id != second.media_id {
        return Err(crate::error::AppError::validation(
            "Only scenes of the same file can be merged.",
        ));
    }

    let start = first.start_ms.min(second.start_ms);
    let end = first.end_ms.max(second.end_ms);
    if end <= start {
        return Err(crate::error::AppError::validation("Those scenes are empty."));
    }

    // Weight the subject by how long each part was on screen.
    let weights: Vec<(Option<f64>, i64)> = vec![
        (first.subject_x, (first.end_ms - first.start_ms).max(1)),
        (second.subject_x, (second.end_ms - second.start_ms).max(1)),
    ];
    let tracked: f64 = weights
        .iter()
        .filter_map(|(subject, length)| subject.map(|value| value * *length as f64))
        .sum();
    let cover: i64 = weights
        .iter()
        .filter(|(subject, _)| subject.is_some())
        .map(|(_, length)| *length)
        .sum();
    let subject_x = if cover > 0 {
        Some(tracked / cover as f64)
    } else {
        None
    };
    let label = if (first.end_ms - first.start_ms) >= (second.end_ms - second.start_ms) {
        first.label.clone()
    } else {
        second.label.clone()
    };

    let transaction = connection.unchecked_transaction()?;
    transaction.execute("DELETE FROM scenes WHERE id IN (?1, ?2)", params![first_id, second_id])?;
    transaction.execute(
        "INSERT INTO scenes
            (id, media_id, start_ms, end_ms, score, thumbnail_path, subject_x,
             face_confidence, label, created_at)
         VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, ?8, ?9)",
        params![
            Uuid::new_v4().to_string(),
            first.media_id,
            start,
            end,
            first.thumbnail_path,
            subject_x,
            first.face_confidence,
            label,
            now
        ],
    )?;
    let merged_id: String = transaction.query_row(
        "SELECT id FROM scenes WHERE media_id = ?1 AND start_ms = ?2 AND end_ms = ?3",
        params![first.media_id, start, end],
        |row| row.get(0),
    )?;
    transaction.commit()?;

    get(connection, &merged_id)?
        .ok_or_else(|| crate::error::AppError::internal("The merged scene could not be read."))
}

/// Split a scene at a timestamp. Both halves keep the subject and label.
pub fn split(
    connection: &Connection,
    scene_id: &str,
    at_ms: i64,
    now: &str,
) -> AppResult<Vec<SceneRecord>> {
    const MIN_PIECE: i64 = 300;
    let scene = get(connection, scene_id)?
        .ok_or_else(|| crate::error::AppError::not_found("That scene no longer exists."))?;
    if at_ms - scene.start_ms < MIN_PIECE || scene.end_ms - at_ms < MIN_PIECE {
        return Err(crate::error::AppError::validation(format!(
            "Both halves must be at least {MIN_PIECE} ms long."
        )));
    }

    let second_id = Uuid::new_v4().to_string();
    let transaction = connection.unchecked_transaction()?;
    transaction.execute(
        "UPDATE scenes SET end_ms = ?1 WHERE id = ?2",
        params![at_ms, scene_id],
    )?;
    transaction.execute(
        "INSERT INTO scenes
            (id, media_id, start_ms, end_ms, score, thumbnail_path, subject_x,
             face_confidence, label, created_at)
         VALUES (?1, ?2, ?3, ?4, NULL, NULL, ?5, ?6, ?7, ?8)",
        params![
            second_id,
            scene.media_id,
            at_ms,
            scene.end_ms,
            scene.subject_x,
            scene.face_confidence,
            scene.label,
            now
        ],
    )?;
    transaction.commit()?;

    let first = get(connection, scene_id)?
        .ok_or_else(|| crate::error::AppError::internal("The scene could not be read."))?;
    let second = get(connection, &second_id)?
        .ok_or_else(|| crate::error::AppError::internal("The scene could not be read."))?;
    Ok(vec![first, second])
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
                ..Default::default()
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

    #[test]
    fn merges_and_splits_scenes() {
        let connection = connection();
        let seeded = vec![
            NewScene {
                start_ms: 0,
                end_ms: 2_000,
                subject_x: Some(0.4),
                label: Some("subject".to_string()),
                ..Default::default()
            },
            NewScene {
                start_ms: 2_000,
                end_ms: 5_000,
                subject_x: Some(0.6),
                label: Some("action".to_string()),
                ..Default::default()
            },
        ];
        replace_for_media(&connection, "m1", &seeded, "t1").expect("seed");
        let listed = list_by_media(&connection, "m1").expect("list");

        let merged = merge(&connection, &listed[0].id, &listed[1].id, "t2").expect("merge");
        assert_eq!((merged.start_ms, merged.end_ms), (0, 5_000));
        // (0.4 * 2000 + 0.6 * 3000) / 5000
        assert!((merged.subject_x.expect("subject") - 0.52).abs() < 1e-9);
        assert_eq!(list_by_media(&connection, "m1").expect("list").len(), 1);

        let halves = split(&connection, &merged.id, 1_500, "t3").expect("split");
        assert_eq!(halves.len(), 2);
        assert_eq!((halves[0].start_ms, halves[0].end_ms), (0, 1_500));
        assert_eq!((halves[1].start_ms, halves[1].end_ms), (1_500, 5_000));

        // Too close to an edge is refused.
        assert!(split(&connection, &halves[1].id, 1_600, "t4").is_err());
    }
}
