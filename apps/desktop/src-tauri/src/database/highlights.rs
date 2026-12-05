use rusqlite::{params, Connection, Row};
use serde::Serialize;
use uuid::Uuid;

use crate::error::AppResult;

/// One explainable highlight. `scores_json` holds the per-signal breakdown the
/// engine produced, so the UI can justify the confidence instead of showing a
/// bare number.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightRecord {
    pub id: String,
    pub project_id: String,
    pub media_id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    pub summary: String,
    pub category: String,
    pub transcript_excerpt: String,
    pub confidence: f64,
    pub scores_json: String,
    pub reason: String,
    pub rank: Option<i64>,
    pub created_at: String,
}

pub struct NewHighlight<'a> {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: &'a str,
    pub summary: &'a str,
    pub category: &'a str,
    pub transcript_excerpt: &'a str,
    pub confidence: f64,
    pub scores_json: &'a str,
    pub reason: &'a str,
    pub rank: i64,
}

const SELECT: &str = r#"
SELECT
    id, project_id, media_id, start_ms, end_ms, title, summary, category,
    transcript_excerpt, confidence, scores_json, reason, rank, created_at
FROM highlight_candidates
"#;

fn map_row(row: &Row<'_>) -> rusqlite::Result<HighlightRecord> {
    Ok(HighlightRecord {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        media_id: row.get("media_id")?,
        start_ms: row.get("start_ms")?,
        end_ms: row.get("end_ms")?,
        title: row.get("title")?,
        summary: row.get("summary")?,
        category: row.get("category")?,
        transcript_excerpt: row.get("transcript_excerpt")?,
        confidence: row.get("confidence")?,
        scores_json: row.get("scores_json")?,
        reason: row.get("reason")?,
        rank: row.get("rank")?,
        created_at: row.get("created_at")?,
    })
}

pub fn list_by_media(connection: &Connection, media_id: &str) -> AppResult<Vec<HighlightRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE media_id = ?1 ORDER BY rank ASC, confidence DESC"
    ))?;
    let rows = statement
        .query_map([media_id], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Replace all candidates for a media file in one transaction.
pub fn replace_for_media(
    connection: &Connection,
    project_id: &str,
    media_id: &str,
    highlights: &[NewHighlight<'_>],
    now: &str,
) -> AppResult<usize> {
    let transaction = connection.unchecked_transaction()?;
    transaction.execute(
        "DELETE FROM highlight_candidates WHERE media_id = ?1",
        [media_id],
    )?;

    {
        let mut statement = transaction.prepare(
            "INSERT INTO highlight_candidates (
                id, project_id, media_id, start_ms, end_ms, title, summary,
                category, transcript_excerpt, confidence, scores_json, reason,
                rank, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )?;
        for highlight in highlights {
            statement.execute(params![
                Uuid::new_v4().to_string(),
                project_id,
                media_id,
                highlight.start_ms,
                highlight.end_ms,
                highlight.title,
                highlight.summary,
                highlight.category,
                highlight.transcript_excerpt,
                highlight.confidence,
                highlight.scores_json,
                highlight.reason,
                highlight.rank,
                now
            ])?;
        }
    }

    transaction.commit()?;
    Ok(highlights.len())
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

    fn highlight(title: &str, rank: i64) -> NewHighlight<'_> {
        NewHighlight {
            start_ms: 0,
            end_ms: 10_000,
            title,
            summary: "summary",
            category: "explanation",
            transcript_excerpt: "excerpt",
            confidence: 0.5,
            scores_json: "{\"components\":[]}",
            reason: "because",
            rank,
        }
    }

    #[test]
    fn replaces_and_lists_ranked_highlights() {
        let connection = connection();
        replace_for_media(
            &connection,
            "p1",
            "m1",
            &[highlight("First", 1)],
            "2026-01-02",
        )
        .expect("first");

        let second = [highlight("Second", 2), highlight("Best", 1)];
        replace_for_media(&connection, "p1", "m1", &second, "2026-01-03").expect("second");

        let stored = list_by_media(&connection, "m1").expect("list");
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].title, "Best");
        assert_eq!(stored[0].rank, Some(1));
        assert_eq!(stored[1].title, "Second");
        assert!(stored[0].scores_json.contains("components"));
    }
}
