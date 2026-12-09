use rusqlite::Connection;

use crate::error::AppResult;

pub const SCHEMA_VERSION: i64 = 10;

/// Forward-only migrations driven by SQLite's `user_version`.
/// Never edit a shipped migration; add the next numbered block instead.
pub fn migrate(connection: &mut Connection) -> AppResult<i64> {
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;

    let mut version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;

    if version > SCHEMA_VERSION {
        return Err(crate::error::AppError::conflict(format!(
            "This project database was created by a newer Shortcut version (schema {version}). Update Shortcut to open it."
        )));
    }

    if version < 1 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V1)?;
        transaction.pragma_update(None, "user_version", 1)?;
        transaction.commit()?;
        version = 1;
    }

    if version < 2 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V2)?;
        transaction.pragma_update(None, "user_version", 2)?;
        transaction.commit()?;
        version = 2;
    }

    if version < 3 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V3)?;
        transaction.pragma_update(None, "user_version", 3)?;
        transaction.commit()?;
        version = 3;
    }

    if version < 4 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V4)?;
        transaction.pragma_update(None, "user_version", 4)?;
        transaction.commit()?;
        version = 4;
    }

    if version < 5 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V5)?;
        transaction.pragma_update(None, "user_version", 5)?;
        transaction.commit()?;
        version = 5;
    }

    if version < 6 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V6)?;
        transaction.pragma_update(None, "user_version", 6)?;
        transaction.commit()?;
        version = 6;
    }

    if version < 7 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V7)?;
        transaction.pragma_update(None, "user_version", 7)?;
        transaction.commit()?;
        version = 7;
    }

    if version < 8 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V8)?;
        transaction.pragma_update(None, "user_version", 8)?;
        transaction.commit()?;
        version = 8;
    }

    if version < 9 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V9)?;
        transaction.pragma_update(None, "user_version", 9)?;
        transaction.commit()?;
        version = 9;
    }

    if version < 10 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V10)?;
        transaction.pragma_update(None, "user_version", 10)?;
        transaction.commit()?;
        version = 10;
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

/// v2 adds generated-thumbnail tracking and prevents the same source file from
/// being imported twice into one project. Windows paths are case-insensitive.
const SCHEMA_V2: &str = r#"
ALTER TABLE media_files ADD COLUMN thumbnail_path TEXT;

CREATE UNIQUE INDEX idx_media_project_path
    ON media_files(project_id, path COLLATE NOCASE);
"#;

/// v3 stores the structured result of a finished analysis job so it survives a
/// restart without a second file on disk.
const SCHEMA_V3: &str = r#"
ALTER TABLE analysis_jobs ADD COLUMN result_json TEXT;
"#;

/// v4 keeps the LLM's refined ranking beside the heuristic explanation. The
/// heuristic columns are never overwritten, so both can be shown.
const SCHEMA_V4: &str = r#"
ALTER TABLE highlight_candidates ADD COLUMN refined_title TEXT;
ALTER TABLE highlight_candidates ADD COLUMN refined_summary TEXT;
ALTER TABLE highlight_candidates ADD COLUMN refined_reason TEXT;
ALTER TABLE highlight_candidates ADD COLUMN refined_confidence REAL;
"#;

/// v5 records automated processing runs so they survive restarts and can be
/// shown, cancelled and recovered.
const SCHEMA_V5: &str = r#"
CREATE TABLE pipeline_runs (
    id            TEXT PRIMARY KEY,
    project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    media_id      TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    status        TEXT NOT NULL,
    stage         TEXT NOT NULL,
    auto_export   INTEGER NOT NULL DEFAULT 1,
    draft_clips   INTEGER NOT NULL DEFAULT 3,
    aspect_ratio  TEXT NOT NULL DEFAULT '9:16',
    crop_mode     TEXT NOT NULL DEFAULT 'center',
    error_message TEXT,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    finished_at   TEXT,
    stages_json   TEXT NOT NULL DEFAULT '[]',
    CHECK (status IN ('running','completed','failed','cancelled'))
);

CREATE INDEX idx_pipelines_project ON pipeline_runs(project_id, status);
CREATE INDEX idx_pipelines_media ON pipeline_runs(media_id, status);
"#;

/// v6 records every file found in the watch folder so a video is processed
/// exactly once, and its outcome (pipeline, delivery, error) survives restarts.
const SCHEMA_V6: &str = r#"
CREATE TABLE watched_files (
    id            TEXT PRIMARY KEY,
    path          TEXT NOT NULL UNIQUE,
    size_bytes    INTEGER NOT NULL DEFAULT 0,
    modified_at   TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending',
    pipeline_id   TEXT,
    project_id    TEXT,
    media_id      TEXT,
    clips_saved   INTEGER NOT NULL DEFAULT 0,
    error_message TEXT,
    discovered_at TEXT NOT NULL,
    processed_at  TEXT,
    CHECK (status IN ('pending','processing','completed','failed','skipped'))
);

CREATE INDEX idx_watched_status ON watched_files(status, discovered_at);
"#;

/// v7 adds word-level timings (styled captions) and stores user feedback on
/// highlights so the scorer can adapt per project. Feedback snapshots the
/// score breakdown because highlight rows are replaced on every run.
const SCHEMA_V7: &str = r#"
ALTER TABLE transcript_segments ADD COLUMN words_json TEXT;

CREATE TABLE highlight_feedback (
    id          TEXT PRIMARY KEY,
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    highlight_id TEXT NOT NULL,
    verdict     TEXT NOT NULL,
    scores_json TEXT NOT NULL DEFAULT '{}',
    created_at  TEXT NOT NULL,
    CHECK (verdict IN ('up','down'))
);

CREATE INDEX idx_feedback_project ON highlight_feedback(project_id, created_at);
"#;

/// v8 stores the playable preview proxy of media the embedded player cannot
/// decode (HEVC, MKV, WMV...). The original file stays the analysis source.
const SCHEMA_V8: &str = r#"
ALTER TABLE media_files ADD COLUMN preview_path TEXT;
"#;

/// v9 records where the subject is in each scene (normalised horizontal
/// center), how confident the face detector was, and a coarse label.
const SCHEMA_V9: &str = r#"
ALTER TABLE scenes ADD COLUMN subject_x REAL;
ALTER TABLE scenes ADD COLUMN face_confidence REAL;
ALTER TABLE scenes ADD COLUMN label TEXT;
"#;

/// v10 keeps a small three-frame strip image per scene for a quick visual
/// summary without decoding the video again.
const SCHEMA_V10: &str = r#"
ALTER TABLE scenes ADD COLUMN filmstrip_path TEXT;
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
    fn upgrades_v1_database_and_preserves_media_rows() {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .expect("foreign keys");
        connection.execute_batch(SCHEMA_V1).expect("v1 schema");
        connection
            .pragma_update(None, "user_version", 1)
            .expect("set v1");

        connection
            .execute(
                "INSERT INTO projects
                    (id, name, description, directory, created_at, updated_at)
                 VALUES ('p1', 'Legacy', '', 'C:/Legacy', '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("project");
        connection
            .execute(
                "INSERT INTO media_files
                    (id, project_id, path, file_name, size_bytes, created_at, updated_at)
                 VALUES ('m1', 'p1', 'C:/Legacy/clip.mp4', 'clip.mp4', 100, '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("media");

        let version = migrate(&mut connection).expect("upgrade");
        assert_eq!(version, SCHEMA_VERSION);

        let (name, thumbnail): (String, Option<String>) = connection
            .query_row(
                "SELECT p.name, m.thumbnail_path FROM projects p
                 JOIN media_files m ON m.project_id = p.id WHERE m.id = 'm1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("preserved row");
        assert_eq!(name, "Legacy");
        assert!(thumbnail.is_none());

        let duplicate = connection.execute(
            "INSERT INTO media_files
                (id, project_id, path, file_name, size_bytes, created_at, updated_at)
             VALUES ('m2', 'p1', 'c:/legacy/CLIP.mp4', 'clip.mp4', 100, '2026-01-01', '2026-01-01')",
            [],
        );
        assert!(
            duplicate.is_err(),
            "duplicate path must be rejected case-insensitively"
        );
    }

    #[test]
    fn upgrades_v2_database_with_job_results() {
        let mut connection = Connection::open_in_memory().expect("in-memory db");
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .expect("foreign keys");
        connection.execute_batch(SCHEMA_V1).expect("v1 schema");
        connection.execute_batch(SCHEMA_V2).expect("v2 schema");
        connection
            .pragma_update(None, "user_version", 2)
            .expect("set v2");

        connection
            .execute(
                "INSERT INTO projects
                    (id, name, description, directory, created_at, updated_at)
                 VALUES ('p1', 'Jobs', '', 'C:/Jobs', '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("project");
        connection
            .execute(
                "INSERT INTO media_files
                    (id, project_id, path, file_name, size_bytes, created_at, updated_at)
                 VALUES ('m1', 'p1', 'C:/Jobs/a.mp4', 'a.mp4', 10, '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("media");
        connection
            .execute(
                "INSERT INTO analysis_jobs
                    (id, project_id, job_type, status, created_at, updated_at)
                 VALUES ('j1', 'p1', 'media_fingerprint', 'completed', '2026-01-01', '2026-01-01')",
                [],
            )
            .expect("job");

        assert_eq!(migrate(&mut connection).expect("upgrade"), SCHEMA_VERSION);
        connection
            .execute(
                "UPDATE analysis_jobs SET result_json = '{\"sha256\":\"abc\"}' WHERE id = 'j1'",
                [],
            )
            .expect("store result");
        let stored: String = connection
            .query_row(
                "SELECT result_json FROM analysis_jobs WHERE id = 'j1'",
                [],
                |row| row.get(0),
            )
            .expect("read result");
        assert_eq!(stored, "{\"sha256\":\"abc\"}");

        // The v3 database is then upgraded to the current version in place.
        assert_eq!(
            migrate(&mut connection).expect("upgrade again"),
            SCHEMA_VERSION
        );
        connection
            .execute(
                "INSERT INTO highlight_candidates
                    (id, project_id, media_id, start_ms, end_ms, title, category, created_at)
                 VALUES ('h1', 'p1', 'm1', 0, 1000, 'Old', 'explanation', '2026-01-01')",
                [],
            )
            .expect("old highlight");
        connection
            .execute(
                "UPDATE highlight_candidates SET refined_title = 'New' WHERE id = 'h1'",
                [],
            )
            .expect("refined column exists");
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
