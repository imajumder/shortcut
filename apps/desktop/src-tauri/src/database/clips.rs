use rusqlite::{params, Connection, Row};
use serde::Serialize;
use uuid::Uuid;

use crate::error::{AppError, AppResult};

pub const ASPECT_RATIOS: &[&str] = &["9:16", "4:5", "1:1", "16:9"];
/// `top`/`bottom` anchor a vertical crop, `left`/`right` a horizontal one,
/// `smart` follows the subject tracked by the reframe planner, `fit` letterboxes
/// the whole frame and `blur` shows it over a blurred fill. The last two crop
/// nothing away, which is what a landscape recording needs in a vertical export.
pub const CROP_MODES: &[&str] = &[
    "blur", "fit", "center", "top", "bottom", "left", "right", "smart",
];
pub const MAX_SEGMENTS: usize = 50;

/// A clip is a non-destructive edit: it references ranges of a source file and
/// never copies or modifies the source itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSummary {
    pub id: String,
    pub project_id: String,
    pub media_id: Option<String>,
    pub name: String,
    pub title: String,
    pub description: String,
    pub aspect_ratio: String,
    pub crop_mode: String,
    pub status: String,
    pub segment_count: i64,
    pub total_duration_ms: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSegment {
    pub seq: i64,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipDetail {
    #[serde(flatten)]
    pub summary: ClipSummary,
    pub segments: Vec<ClipSegment>,
}

pub struct ClipFields<'a> {
    pub name: &'a str,
    pub title: &'a str,
    pub description: &'a str,
    pub aspect_ratio: &'a str,
    pub crop_mode: &'a str,
}

const SUMMARY_SELECT: &str = r#"
SELECT
    c.id, c.project_id, c.media_id, c.name, c.title, c.description,
    c.aspect_ratio, c.crop_mode, c.status, c.created_at, c.updated_at,
    COUNT(s.id) AS segment_count,
    COALESCE(SUM(s.source_end_ms - s.source_start_ms), 0) AS total_duration_ms
FROM clips c
LEFT JOIN clip_segments s ON s.clip_id = c.id
"#;

fn map_summary(row: &Row<'_>) -> rusqlite::Result<ClipSummary> {
    Ok(ClipSummary {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        media_id: row.get("media_id")?,
        name: row.get("name")?,
        title: row.get("title")?,
        description: row.get("description")?,
        aspect_ratio: row.get("aspect_ratio")?,
        crop_mode: row.get("crop_mode")?,
        status: row.get("status")?,
        segment_count: row.get("segment_count")?,
        total_duration_ms: row.get("total_duration_ms")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub fn validate_fields(fields: &ClipFields<'_>) -> AppResult<()> {
    let name = fields.name.trim();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(AppError::validation(
            "A clip name is required (at most 120 characters).",
        ));
    }
    if fields.title.chars().count() > 200 {
        return Err(AppError::validation("The clip title is too long."));
    }
    if fields.description.chars().count() > 2_000 {
        return Err(AppError::validation("The clip description is too long."));
    }
    if !ASPECT_RATIOS.contains(&fields.aspect_ratio) {
        return Err(AppError::validation(format!(
            "Unsupported aspect ratio: {}",
            fields.aspect_ratio
        )));
    }
    if !CROP_MODES.contains(&fields.crop_mode) {
        return Err(AppError::validation(format!(
            "Unsupported crop mode: {}",
            fields.crop_mode
        )));
    }
    Ok(())
}

pub fn validate_segments(segments: &[(i64, i64)], duration_ms: Option<i64>) -> AppResult<()> {
    if segments.is_empty() {
        return Err(AppError::validation("A clip needs at least one segment."));
    }
    if segments.len() > MAX_SEGMENTS {
        return Err(AppError::validation(format!(
            "A clip can have at most {MAX_SEGMENTS} segments."
        )));
    }
    for (start, end) in segments {
        if *start < 0 || *end <= *start {
            return Err(AppError::validation(
                "Every segment must end after it starts.",
            ));
        }
        if let Some(duration) = duration_ms {
            if *end > duration + 500 {
                return Err(AppError::validation(
                    "A segment extends past the end of the source file.",
                ));
            }
        }
    }
    Ok(())
}

fn insert_segments(
    connection: &Connection,
    clip_id: &str,
    segments: &[(i64, i64)],
) -> AppResult<()> {
    let mut statement = connection.prepare(
        "INSERT INTO clip_segments (clip_id, seq, source_start_ms, source_end_ms)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (seq, (start, end)) in segments.iter().enumerate() {
        statement.execute(params![clip_id, seq as i64, start, end])?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn create(
    connection: &Connection,
    project_id: &str,
    media_id: &str,
    fields: &ClipFields<'_>,
    segments: &[(i64, i64)],
    now: &str,
) -> AppResult<String> {
    validate_fields(fields)?;
    let duration =
        crate::database::media::get(connection, media_id)?.and_then(|media| media.duration_ms);
    validate_segments(segments, duration)?;

    let id = Uuid::new_v4().to_string();
    let transaction = connection.unchecked_transaction()?;
    transaction.execute(
        "INSERT INTO clips
            (id, project_id, media_id, name, title, description, aspect_ratio,
             crop_mode, crop_json, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '{}', 'draft', ?9, ?9)",
        params![
            id,
            project_id,
            media_id,
            fields.name.trim(),
            fields.title.trim(),
            fields.description.trim(),
            fields.aspect_ratio,
            fields.crop_mode,
            now
        ],
    )?;
    insert_segments(&transaction, &id, segments)?;
    transaction.commit()?;
    Ok(id)
}

pub fn list(connection: &Connection, project_id: &str) -> AppResult<Vec<ClipSummary>> {
    let mut statement = connection.prepare(&format!(
        "{SUMMARY_SELECT} WHERE c.project_id = ?1 GROUP BY c.id
         ORDER BY c.updated_at DESC, c.created_at DESC"
    ))?;
    let rows = statement
        .query_map([project_id], map_summary)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Store the reframe plan (subject centers) for a clip. The plan lives beside
/// the crop mode so rendering can use it without another job.
pub fn set_crop_plan(
    connection: &Connection,
    clip_id: &str,
    crop_json: &str,
    now: &str,
) -> AppResult<()> {
    let changed = connection.execute(
        "UPDATE clips SET crop_json = ?1, crop_mode = 'smart', updated_at = ?2 WHERE id = ?3",
        params![crop_json, now, clip_id],
    )?;
    if changed == 0 {
        return Err(AppError::not_found("That clip no longer exists."));
    }
    Ok(())
}

/// The stored reframe plan, if any.
pub fn crop_plan(connection: &Connection, clip_id: &str) -> AppResult<serde_json::Value> {
    let raw: Option<String> = connection
        .query_row(
            "SELECT crop_json FROM clips WHERE id = ?1",
            [clip_id],
            |row| row.get(0),
        )
        .ok();
    Ok(raw
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({})))
}

pub fn get(connection: &Connection, clip_id: &str) -> AppResult<Option<ClipDetail>> {
    let mut statement =
        connection.prepare(&format!("{SUMMARY_SELECT} WHERE c.id = ?1 GROUP BY c.id"))?;
    let mut rows = statement.query_map([clip_id], map_summary)?;
    let Some(summary) = (match rows.next() {
        Some(row) => Some(row?),
        None => None,
    }) else {
        return Ok(None);
    };

    let mut segment_statement = connection.prepare(
        "SELECT seq, source_start_ms, source_end_ms
         FROM clip_segments WHERE clip_id = ?1 ORDER BY seq ASC",
    )?;
    let segments = segment_statement
        .query_map([clip_id], |row| {
            Ok(ClipSegment {
                seq: row.get("seq")?,
                start_ms: row.get("source_start_ms")?,
                end_ms: row.get("source_end_ms")?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(Some(ClipDetail { summary, segments }))
}

pub fn require(connection: &Connection, clip_id: &str) -> AppResult<ClipDetail> {
    get(connection, clip_id)?
        .ok_or_else(|| AppError::not_found(format!("Clip {clip_id} was not found.")))
}

/// Replace the editable fields and every segment in one transaction.
pub fn update(
    connection: &Connection,
    clip_id: &str,
    fields: &ClipFields<'_>,
    segments: &[(i64, i64)],
    now: &str,
) -> AppResult<ClipDetail> {
    validate_fields(fields)?;
    let existing = require(connection, clip_id)?;
    let duration = match existing.summary.media_id.as_deref() {
        Some(media_id) => {
            crate::database::media::get(connection, media_id)?.and_then(|media| media.duration_ms)
        }
        None => None,
    };
    validate_segments(segments, duration)?;

    let transaction = connection.unchecked_transaction()?;
    transaction.execute(
        "UPDATE clips
         SET name = ?1, title = ?2, description = ?3, aspect_ratio = ?4,
             crop_mode = ?5, updated_at = ?6
         WHERE id = ?7",
        params![
            fields.name.trim(),
            fields.title.trim(),
            fields.description.trim(),
            fields.aspect_ratio,
            fields.crop_mode,
            now,
            clip_id
        ],
    )?;
    transaction.execute("DELETE FROM clip_segments WHERE clip_id = ?1", [clip_id])?;
    insert_segments(&transaction, clip_id, segments)?;
    transaction.commit()?;

    require(connection, clip_id)
}

pub fn delete(connection: &Connection, clip_id: &str) -> AppResult<bool> {
    let deleted = connection.execute("DELETE FROM clips WHERE id = ?1", [clip_id])?;
    Ok(deleted > 0)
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
                "INSERT INTO media_files
                    (id, project_id, path, file_name, size_bytes, duration_ms, created_at, updated_at)
                 VALUES ('m1', 'p1', 'C:/Media/a.mp4', 'a.mp4', 10, 60000, '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("media");
        connection
    }

    fn fields() -> ClipFields<'static> {
        ClipFields {
            name: "  My Clip  ",
            title: "A title",
            description: "",
            aspect_ratio: "9:16",
            crop_mode: "center",
        }
    }

    #[test]
    fn creates_reads_and_lists_a_clip() {
        let connection = connection();
        let id = create(
            &connection,
            "p1",
            "m1",
            &fields(),
            &[(0, 5_000), (8_000, 12_000)],
            "2026-01-02",
        )
        .expect("create");

        let detail = require(&connection, &id).expect("get");
        assert_eq!(detail.summary.name, "My Clip", "name is trimmed");
        assert_eq!(detail.summary.aspect_ratio, "9:16");
        assert_eq!(detail.summary.segment_count, 2);
        assert_eq!(detail.summary.total_duration_ms, 9_000);
        assert_eq!(detail.segments[1].start_ms, 8_000);

        let listed = list(&connection, "p1").expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, id);
    }

    #[test]
    fn update_replaces_segments_transactionally() {
        let connection = connection();
        let id = create(
            &connection,
            "p1",
            "m1",
            &fields(),
            &[(0, 1_000)],
            "2026-01-02",
        )
        .expect("create");

        let updated_fields = ClipFields {
            name: "Renamed",
            title: "",
            description: "Notes",
            aspect_ratio: "1:1",
            crop_mode: "top",
        };
        let detail = update(
            &connection,
            &id,
            &updated_fields,
            &[(1_000, 2_000), (3_000, 4_000)],
            "2026-01-03",
        )
        .expect("update");

        assert_eq!(detail.summary.name, "Renamed");
        assert_eq!(detail.summary.aspect_ratio, "1:1");
        assert_eq!(detail.summary.crop_mode, "top");
        assert_eq!(detail.segments.len(), 2);
        assert_eq!(detail.segments[0].seq, 0);
        assert_eq!(detail.summary.total_duration_ms, 2_000);
        assert_eq!(detail.summary.updated_at, "2026-01-03");
    }

    #[test]
    fn rejects_invalid_fields_and_segments() {
        let connection = connection();

        let invalid_name = ClipFields {
            name: "   ",
            ..fields()
        };
        assert!(create(&connection, "p1", "m1", &invalid_name, &[(0, 1)], "t").is_err());

        let bad_ratio = ClipFields {
            aspect_ratio: "3:2",
            ..fields()
        };
        assert!(create(&connection, "p1", "m1", &bad_ratio, &[(0, 1)], "t").is_err());

        assert!(create(&connection, "p1", "m1", &fields(), &[], "t").is_err());
        assert!(create(&connection, "p1", "m1", &fields(), &[(5, 5)], "t").is_err());
        assert!(create(&connection, "p1", "m1", &fields(), &[(0, 61_000)], "t").is_err());
    }

    #[test]
    fn delete_removes_the_clip_and_segments() {
        let connection = connection();
        let id = create(&connection, "p1", "m1", &fields(), &[(0, 1_000)], "t").expect("create");

        assert!(delete(&connection, &id).expect("delete"));
        assert!(!delete(&connection, &id).expect("delete again"));
        assert!(get(&connection, &id).expect("get").is_none());
        let segments: i64 = connection
            .query_row("SELECT COUNT(*) FROM clip_segments", [], |row| row.get(0))
            .expect("count");
        assert_eq!(segments, 0);
    }
}
