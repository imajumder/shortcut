use rusqlite::{params, Connection};

use crate::error::AppResult;

/// Typed access to the `application_settings` key/value table.
pub const LLM_RANKING_ENABLED: &str = "llm_ranking_enabled";
/// Selected speech (Whisper) model id.
pub const SPEECH_MODEL: &str = "model.speech";
/// Selected ranking model: a catalog id, or `ollama:<name>`.
pub const RANKER_MODEL: &str = "model.ranker";
/// Whether the user asked for GPU processing where it is supported.
pub const USE_GPU: &str = "model.use_gpu";

pub fn get(connection: &Connection, key: &str) -> AppResult<Option<String>> {
    let value = connection
        .query_row(
            "SELECT value FROM application_settings WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .ok();
    Ok(value)
}

pub fn set(connection: &Connection, key: &str, value: &str, now: &str) -> AppResult<()> {
    connection.execute(
        "INSERT INTO application_settings (key, value, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value,
             updated_at = excluded.updated_at",
        params![key, value, now],
    )?;
    Ok(())
}

pub fn get_bool(connection: &Connection, key: &str, default: bool) -> AppResult<bool> {
    Ok(match get(connection, key)?.as_deref() {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::schema;

    fn connection() -> Connection {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        schema::migrate(&mut connection).expect("migrate");
        connection
    }

    #[test]
    fn defaults_when_unset() {
        let connection = connection();
        assert_eq!(get(&connection, LLM_RANKING_ENABLED).expect("get"), None);
        assert!(get_bool(&connection, LLM_RANKING_ENABLED, true).expect("default"));
    }

    #[test]
    fn upserts_and_reads_values() {
        let connection = connection();
        set(&connection, LLM_RANKING_ENABLED, "false", "t1").expect("insert");
        assert!(!get_bool(&connection, LLM_RANKING_ENABLED, true).expect("read"));

        set(&connection, LLM_RANKING_ENABLED, "true", "t2").expect("update");
        assert!(get_bool(&connection, LLM_RANKING_ENABLED, false).expect("read"));

        let updated_at: String = connection
            .query_row(
                "SELECT updated_at FROM application_settings WHERE key = ?1",
                [LLM_RANKING_ENABLED],
                |row| row.get(0),
            )
            .expect("timestamp");
        assert_eq!(updated_at, "t2");
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM application_settings", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(count, 1);
    }
}
