use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

/// Word-level timing inside one transcript segment. Used by styled captions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptWord {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub seq: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub confidence: Option<f64>,
    pub words: Vec<TranscriptWord>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptRecord {
    pub id: String,
    pub project_id: String,
    pub media_id: String,
    pub language: Option<String>,
    pub model_name: String,
    pub text: String,
    pub created_at: String,
    pub segments: Vec<TranscriptSegment>,
}

/// Everything needed to persist one transcript. A struct keeps the call site
/// readable and avoids an unwieldy argument list.
pub struct NewTranscript<'a> {
    pub id: &'a str,
    pub project_id: &'a str,
    pub media_id: &'a str,
    pub language: Option<&'a str>,
    pub model_name: &'a str,
    pub text: &'a str,
    /// (start, end, text, confidence, word timings as JSON)
    pub segments: &'a [(i64, i64, String, Option<f64>, Option<String>)],
    pub now: &'a str,
}

/// One transcript per media file. Saving a new transcript replaces the old one
/// (and its segments) in a single transaction, so a failed run cannot leave a
/// half-updated transcript behind.
pub fn replace_for_media(connection: &Connection, transcript: &NewTranscript<'_>) -> AppResult<()> {
    let transaction = connection.unchecked_transaction()?;

    transaction.execute(
        "DELETE FROM transcripts WHERE media_id = ?1",
        [transcript.media_id],
    )?;
    transaction.execute(
        "INSERT INTO transcripts (id, project_id, media_id, language, model_name, text, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            transcript.id,
            transcript.project_id,
            transcript.media_id,
            transcript.language,
            transcript.model_name,
            transcript.text,
            transcript.now
        ],
    )?;

    {
        let mut statement = transaction.prepare(
            "INSERT INTO transcript_segments
                (transcript_id, seq, start_ms, end_ms, text, confidence, words_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for (seq, (start_ms, end_ms, segment_text, confidence, words_json)) in
            transcript.segments.iter().enumerate()
        {
            statement.execute(params![
                transcript.id,
                seq as i64,
                start_ms,
                end_ms,
                segment_text,
                confidence,
                words_json
            ])?;
        }
    }

    transaction.commit()?;
    Ok(())
}

pub fn get_by_media(
    connection: &Connection,
    media_id: &str,
) -> AppResult<Option<TranscriptRecord>> {
    let mut statement = connection.prepare(
        "SELECT id, project_id, media_id, language, model_name, text, created_at
         FROM transcripts WHERE media_id = ?1",
    )?;
    let mut rows = statement.query_map([media_id], |row: &Row<'_>| {
        Ok(TranscriptRecord {
            id: row.get("id")?,
            project_id: row.get("project_id")?,
            media_id: row.get("media_id")?,
            language: row.get("language")?,
            model_name: row.get("model_name")?,
            text: row.get("text")?,
            created_at: row.get("created_at")?,
            segments: Vec::new(),
        })
    })?;

    let Some(mut record) = (match rows.next() {
        Some(row) => Some(row?),
        None => None,
    }) else {
        return Ok(None);
    };

    let mut segment_statement = connection.prepare(
        "SELECT seq, start_ms, end_ms, text, confidence, words_json
         FROM transcript_segments WHERE transcript_id = ?1 ORDER BY seq ASC",
    )?;
    record.segments = segment_statement
        .query_map([&record.id], |row| {
            let words_json: Option<String> = row.get("words_json")?;
            let words = words_json
                .and_then(|raw| serde_json::from_str::<Vec<TranscriptWord>>(&raw).ok())
                .unwrap_or_default();
            Ok(TranscriptSegment {
                seq: row.get("seq")?,
                start_ms: row.get("start_ms")?,
                end_ms: row.get("end_ms")?,
                text: row.get("text")?,
                confidence: row.get("confidence")?,
                words,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(Some(record))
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

    fn segments() -> Vec<(i64, i64, String, Option<f64>, Option<String>)> {
        vec![
            (
                0,
                1200,
                "Hello there.".to_string(),
                Some(0.9),
                Some(
                    "[{\"startMs\":0,\"endMs\":400,\"text\":\"Hello\"},{\"startMs\":400,\"endMs\":1200,\"text\":\"there.\"}]"
                        .to_string(),
                ),
            ),
            (1200, 3000, " General Kenobi.".to_string(), None, None),
        ]
    }

    #[test]
    fn stores_and_reads_a_transcript_with_segments() {
        let connection = connection();
        replace_for_media(
            &connection,
            &NewTranscript {
                id: "t1",
                project_id: "p1",
                media_id: "m1",
                language: Some("en"),
                model_name: "tiny",
                text: "Hello there. General Kenobi.",
                segments: &segments(),
                now: "2026-01-02T00:00:00.000Z",
            },
        )
        .expect("save");

        let stored = get_by_media(&connection, "m1")
            .expect("get")
            .expect("exists");
        assert_eq!(stored.language.as_deref(), Some("en"));
        assert_eq!(stored.model_name, "tiny");
        assert_eq!(stored.segments.len(), 2);
        assert_eq!(stored.segments[0].seq, 0);
        assert_eq!(stored.segments[1].start_ms, 1200);
        assert_eq!(stored.segments[0].confidence, Some(0.9));
        assert_eq!(stored.segments[0].words.len(), 2);
        assert_eq!(stored.segments[0].words[1].text, "there.");
        assert!(stored.segments[1].words.is_empty());
    }

    #[test]
    fn a_new_transcript_replaces_the_previous_one() {
        let connection = connection();
        replace_for_media(
            &connection,
            &NewTranscript {
                id: "t1",
                project_id: "p1",
                media_id: "m1",
                language: None,
                model_name: "tiny",
                text: "old",
                segments: &segments(),
                now: "2026-01-02T00:00:00.000Z",
            },
        )
        .expect("first");
        replace_for_media(
            &connection,
            &NewTranscript {
                id: "t2",
                project_id: "p1",
                media_id: "m1",
                language: Some("en"),
                model_name: "tiny",
                text: "new",
                segments: &[(0, 500, "new".to_string(), None, None)],
                now: "2026-01-03T00:00:00.000Z",
            },
        )
        .expect("second");

        let stored = get_by_media(&connection, "m1")
            .expect("get")
            .expect("exists");
        assert_eq!(stored.id, "t2");
        assert_eq!(stored.text, "new");
        assert_eq!(stored.segments.len(), 1);
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM transcript_segments", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(count, 1);
    }

    #[test]
    fn deleting_media_removes_its_transcript() {
        let connection = connection();
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .expect("foreign keys");
        replace_for_media(
            &connection,
            &NewTranscript {
                id: "t1",
                project_id: "p1",
                media_id: "m1",
                language: None,
                model_name: "tiny",
                text: "text",
                segments: &segments(),
                now: "2026-01-02T00:00:00.000Z",
            },
        )
        .expect("save");

        connection
            .execute("DELETE FROM media_files WHERE id = 'm1'", [])
            .expect("delete media");
        assert!(get_by_media(&connection, "m1").expect("get").is_none());
    }
}
