use rusqlite::Connection;

use crate::error::AppResult;

pub const SCHEMA_VERSION: i64 = 1;

/// Forward-only migrations driven by SQLite's `user_version`.
/// Never edit a shipped migration; add the next numbered block instead.
pub fn migrate(connection: &mut Connection) -> AppResult<i64> {
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;

    let mut version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;

    if version > SCHEMA_VERSION {
        return Err(crate::error::AppError::conflict(format!(
            "This project database was created by a newer ClipForge version (schema {version}). Update ClipForge AI to open it."
        )));
    }

    if version < 1 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V1)?;
        transaction.pragma_update(None, "user_version", 1)?;
        transaction.commit()?;
        version = 1;
    }

    Ok(version)
}

const SCHEMA_V1: &str = r#"
CREATE TABLE projects (
    id                    TEXT PRIMARY KEY,
    name                  TEXT NOT NULL,
    description           TEXT NOT NULL DEFAULT '',
    directory             TEXT NOT NULL UNIQUE,
    project_json_version  INTEGER NOT NULL DEFAULT 1,
    created_at            TEXT NOT NULL,
    updated_at            TEXT NOT NULL,
    last_opened_at        TEXT
);

CREATE TABLE media_files (
    id            TEXT PRIMARY KEY,
    project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path          TEXT NOT NULL,
    file_name     TEXT NOT NULL,
    size_bytes    INTEGER NOT NULL DEFAULT 0,
    duration_ms   INTEGER,
    width         INTEGER,
    height        INTEGER,
    fps           REAL,
    video_codec   TEXT,
    audio_codec   TEXT,
    container     TEXT,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE analysis_jobs (
    id            TEXT PRIMARY KEY,
    project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    media_id      TEXT REFERENCES media_files(id) ON DELETE CASCADE,
    job_type      TEXT NOT NULL,
    status        TEXT NOT NULL,
    progress      REAL NOT NULL DEFAULT 0,
    current_stage TEXT,
    error_message TEXT,
    retry_count   INTEGER NOT NULL DEFAULT 0,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    started_at    TEXT,
    finished_at   TEXT,
    CHECK (status IN ('queued','running','completed','failed','cancelled','paused'))
);

CREATE TABLE transcripts (
    id          TEXT PRIMARY KEY,
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    media_id    TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    language    TEXT,
    model_name  TEXT NOT NULL,
    text        TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE TABLE transcript_segments (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    transcript_id TEXT NOT NULL REFERENCES transcripts(id) ON DELETE CASCADE,
    seq           INTEGER NOT NULL,
    start_ms      INTEGER NOT NULL,
    end_ms        INTEGER NOT NULL,
    text          TEXT NOT NULL,
    confidence    REAL,
    UNIQUE (transcript_id, seq)
);

CREATE TABLE scenes (
    id             TEXT PRIMARY KEY,
    media_id       TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    start_ms       INTEGER NOT NULL,
    end_ms         INTEGER NOT NULL,
    score          REAL,
    thumbnail_path TEXT,
    created_at     TEXT NOT NULL
);

CREATE TABLE highlight_candidates (
    id                 TEXT PRIMARY KEY,
    project_id         TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    media_id           TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    start_ms           INTEGER NOT NULL,
    end_ms             INTEGER NOT NULL,
    title              TEXT NOT NULL,
    summary            TEXT NOT NULL DEFAULT '',
    category           TEXT NOT NULL,
    transcript_excerpt TEXT NOT NULL DEFAULT '',
    confidence         REAL NOT NULL DEFAULT 0,
    scores_json        TEXT NOT NULL DEFAULT '{}',
    reason             TEXT NOT NULL DEFAULT '',
    rank               INTEGER,
    created_at         TEXT NOT NULL
);

CREATE TABLE clips (
    id          TEXT PRIMARY KEY,
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    media_id    TEXT REFERENCES media_files(id) ON DELETE SET NULL,
    name        TEXT NOT NULL,
    title       TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    aspect_ratio TEXT NOT NULL DEFAULT '9:16',
    crop_mode   TEXT NOT NULL DEFAULT 'center',
    crop_json   TEXT NOT NULL DEFAULT '{}',
    status      TEXT NOT NULL DEFAULT 'draft',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE clip_segments (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    clip_id         TEXT NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    seq             INTEGER NOT NULL,
    source_start_ms INTEGER NOT NULL,
    source_end_ms   INTEGER NOT NULL,
    UNIQUE (clip_id, seq)
);

CREATE TABLE subtitles (
    id         TEXT PRIMARY KEY,
    clip_id    TEXT NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    format     TEXT NOT NULL,
    content    TEXT NOT NULL,
    style_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);

CREATE TABLE export_jobs (
    id            TEXT PRIMARY KEY,
    project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    clip_id       TEXT NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    preset        TEXT NOT NULL,
    output_path   TEXT,
    status        TEXT NOT NULL,
    progress      REAL NOT NULL DEFAULT 0,
    error_message TEXT,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    completed_at  TEXT,
    CHECK (status IN ('queued','running','completed','failed','cancelled'))
);

CREATE TABLE model_registry (
    id              TEXT PRIMARY KEY,
    family          TEXT NOT NULL,
    name            TEXT NOT NULL,
    version         TEXT NOT NULL,
    path            TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL DEFAULT 0,
    checksum_sha256 TEXT,
    license         TEXT,
    source_url      TEXT,
    status          TEXT NOT NULL DEFAULT 'installed',
    installed_at    TEXT NOT NULL,
    UNIQUE (family, name, version)
);

CREATE TABLE application_settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX idx_media_project ON media_files(project_id);
CREATE INDEX idx_jobs_project ON analysis_jobs(project_id, status);
CREATE INDEX idx_jobs_media ON analysis_jobs(media_id);
CREATE INDEX idx_transcripts_media ON transcripts(media_id);
CREATE INDEX idx_segments_transcript ON transcript_segments(transcript_id, seq);
CREATE INDEX idx_scenes_media ON scenes(media_id, start_ms);
CREATE INDEX idx_highlights_project ON highlight_candidates(project_id, rank);
CREATE INDEX idx_clips_project ON clips(project_id);
CREATE INDEX idx_segments_clip ON clip_segments(clip_id, seq);
CREATE INDEX idx_exports_project ON export_jobs(project_id, status);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_to_current_version_once() {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        let version = migrate(&mut connection).expect("migrate");
        assert_eq!(version, SCHEMA_VERSION);

        // Running again must be a no-op.
        let version_again = migrate(&mut connection).expect("migrate again");
        assert_eq!(version_again, SCHEMA_VERSION);

        let projects: i64 = connection
            .query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))
            .expect("count projects");
        assert_eq!(projects, 0);
    }

    #[test]
    fn enables_foreign_keys() {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        migrate(&mut connection).expect("migrate");
        let enabled: i64 = connection
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .expect("foreign_keys pragma");
        assert_eq!(enabled, 1);
    }
}
