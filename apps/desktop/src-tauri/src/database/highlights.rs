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
    pub refined_title: Option<String>,
    pub refined_summary: Option<String>,
    pub refined_reason: Option<String>,
    pub refined_confidence: Option<f64>,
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
    transcript_excerpt, confidence, scores_json, reason, rank,
    refined_title, refined_summary, refined_reason, refined_confidence,
    created_at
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
        refined_title: row.get("refined_title")?,
        refined_summary: row.get("refined_summary")?,
        refined_reason: row.get("refined_reason")?,
        refined_confidence: row.get("refined_confidence")?,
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

/// Base signal weights. Kept in sync with `services/ai-engine/highlights.py`;
/// the engine renormalises whatever it receives.
pub const BASE_WEIGHTS: [(&str, f64); 4] = [
    ("speech", 0.35),
    ("audio", 0.30),
    ("lexical", 0.20),
    ("visual", 0.15),
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackSummary {
    pub up: i64,
    pub down: i64,
    /// Adjusted weights for the next highlight run (sum to 1).
    pub weights: std::collections::BTreeMap<String, f64>,
}

/// Replace this highlight's verdict. Feedback snapshots the score breakdown
/// because candidates are replaced on every run.
pub fn record_feedback(
    connection: &Connection,
    project_id: &str,
    highlight_id: &str,
    verdict: &str,
    scores_json: &str,
    now: &str,
) -> AppResult<()> {
    let transaction = connection.unchecked_transaction()?;
    transaction.execute(
        "DELETE FROM highlight_feedback WHERE highlight_id = ?1",
        [highlight_id],
    )?;
    transaction.execute(
        "INSERT INTO highlight_feedback
            (id, project_id, highlight_id, verdict, scores_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            Uuid::new_v4().to_string(),
            project_id,
            highlight_id,
            verdict,
            scores_json,
            now
        ],
    )?;
    transaction.commit()?;
    Ok(())
}

pub fn get(connection: &Connection, highlight_id: &str) -> AppResult<Option<HighlightRecord>> {
    let mut statement = connection.prepare(&format!("{SELECT} WHERE id = ?1"))?;
    let mut rows = statement.query_map([highlight_id], map_row)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

/// Turn thumbs up/down into adjusted signal weights for this project.
///
/// A liked highlight pushes up the signals that contributed to it; a disliked
/// one pushes them down. The adjustment is exponential and clamped, and the
/// result is renormalised, so a handful of votes shifts the ranking without
/// ever ignoring a signal completely.
pub fn feedback_summary(connection: &Connection, project_id: &str) -> AppResult<FeedbackSummary> {
    let mut statement = connection.prepare(
        "SELECT verdict, scores_json FROM highlight_feedback
         WHERE project_id = ?1 ORDER BY created_at DESC LIMIT 100",
    )?;
    let rows = statement.query_map([project_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;

    let mut up = 0i64;
    let mut down = 0i64;
    let mut adjustment: std::collections::BTreeMap<&str, f64> =
        BASE_WEIGHTS.iter().map(|(name, _)| (*name, 0.0)).collect();

    for row in rows {
        let (verdict, scores_json) = row?;
        let sign = if verdict == "up" {
            up += 1;
            1.0
        } else {
            down += 1;
            -1.0
        };
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&scores_json) {
            if let Some(components) = value.get("components").and_then(|list| list.as_array()) {
                for component in components {
                    let Some(signal) = component.get("signal").and_then(|item| item.as_str())
                    else {
                        continue;
                    };
                    let normalized = component
                        .get("normalized")
                        .and_then(|item| item.as_f64())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    if let Some(entry) = adjustment.get_mut(signal) {
                        *entry += sign * normalized;
                    }
                }
            }
        }
    }

    let mut raw: Vec<(&str, f64)> = Vec::new();
    let mut total = 0.0;
    for (name, base) in BASE_WEIGHTS {
        let delta = adjustment.get(name).copied().unwrap_or(0.0);
        let value = base * (0.35 * delta).exp().clamp(0.5, 2.0);
        total += value;
        raw.push((name, value));
    }

    let mut weights = std::collections::BTreeMap::new();
    for (name, value) in raw {
        weights.insert(name.to_string(), (value / total * 10_000.0).round() / 10_000.0);
    }

    Ok(FeedbackSummary { up, down, weights })
}

/// The deterministic shortlist sent to the LLM. The same ordering is used when
/// applying its answer, so indices map back safely.
pub fn list_top(
    connection: &Connection,
    media_id: &str,
    limit: usize,
) -> AppResult<Vec<HighlightRecord>> {
    let mut statement = connection.prepare(&format!(
        "{SELECT} WHERE media_id = ?1
         ORDER BY rank ASC, confidence DESC, id ASC LIMIT ?2"
    ))?;
    let rows = statement
        .query_map(params![media_id, limit as i64], map_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Store the LLM's refined title/summary/reason. Heuristic columns are kept.
pub fn update_refined(
    connection: &Connection,
    refined: &[(String, String, String, String, f64)],
) -> AppResult<usize> {
    let transaction = connection.unchecked_transaction()?;
    {
        let mut statement = transaction.prepare(
            "UPDATE highlight_candidates
             SET refined_title = ?1, refined_summary = ?2, refined_reason = ?3,
                 refined_confidence = ?4
             WHERE id = ?5",
        )?;
        for (id, title, summary, reason, confidence) in refined {
            statement.execute(params![title, summary, reason, confidence, id])?;
        }
    }
    transaction.commit()?;
    Ok(refined.len())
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

    #[test]
    fn refined_ranking_is_stored_without_touching_heuristics() {
        let connection = connection();
        replace_for_media(
            &connection,
            "p1",
            "m1",
            &[highlight("Heuristic A", 1), highlight("Heuristic B", 2)],
            "2026-01-02",
        )
        .expect("seed");

        let top = list_top(&connection, "m1", 10).expect("top");
        assert_eq!(
            top.iter()
                .map(|item| item.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Heuristic A", "Heuristic B"]
        );

        update_refined(
            &connection,
            &[(
                top[0].id.clone(),
                "AI title".to_string(),
                "AI summary".to_string(),
                "AI reason".to_string(),
                0.9,
            )],
        )
        .expect("refined");

        let stored = list_by_media(&connection, "m1").expect("list");
        assert_eq!(
            stored[0].title, "Heuristic A",
            "heuristic title is preserved"
        );
        assert_eq!(stored[0].refined_title.as_deref(), Some("AI title"));
        assert_eq!(stored[0].refined_confidence, Some(0.9));
        assert_eq!(stored[1].refined_title, None);
    }
}
