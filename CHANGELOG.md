# Changelog

All notable changes are documented here. Format follows Keep a Changelog;
versions follow Semantic Versioning.

## [Unreleased]

### Added

- Milestone 1 foundation: Tauri 2 + React 19 + TypeScript shell.
- Rust core with SQLite project database, atomic `project.json`, project tree.
- Supervised Python AI engine over versioned JSONL IPC (`clipforge.ipc/1`).
- Dashboard, project creation/listing, system capability and privacy screens.
- CPU/RAM/disk/GPU capability probe and backend health check.
- Rust and Python unit tests for migrations, path safety, protocol validation and
  file-database persistence across restarts.
- `npm run check` aggregate verification and Cargo-locating `scripts/test-rust.ps1`.
- Architecture, dependency/licensing audit, privacy and security docs.

### Fixed

- `python -m clipforge.main` exited without serving because the module lacked an
  entry-point guard. Covered by a subprocess test of the exact command the Rust
  supervisor launches.
- Database schema check now refuses to open a database created by a newer
  ClipForge version instead of silently running against an unknown schema.

### Verified

- Window launch, Python handshake, real Tauri command round-trip for project
  creation, restart persistence and clean process shutdown on Windows 11.

### Known limitations

- Media import, transcription, highlight detection, editor and export are not
  implemented yet (Milestones 2–8). The UI does not pretend otherwise.
- No installer yet (Milestone 9).
- Python ML dependencies are not installed; the engine reports their absence
  truthfully.
