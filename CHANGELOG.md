# Changelog

All notable changes are documented here. Format follows Keep a Changelog;
versions follow Semantic Versioning.

## [Unreleased]

### Added

- Milestone 1 foundation: Tauri 2 + React 19 + TypeScript shell.
- Milestone 2 media engine: pinned, checksum-verified LGPL FFmpeg/FFprobe;
  real FFprobe metadata, JPEG thumbnails, project media library and playback.
- Milestone 3 job engine: concurrent Python job runner with progress and
  cooperative cancellation, persisted job records, crash recovery, a real
  SHA-256/container fingerprint job, and a PyInstaller sidecar build.
- Milestone 4 audio + transcription: FFmpeg audio extraction, local
  faster-whisper transcription, timestamped segments stored in SQLite, and a
  click-to-seek transcript panel.
- Milestone 5 visual intelligence: PySceneDetect cut detection, sampled scene
  frames, persisted scenes and a click-to-seek scene strip.
- Milestone 6 highlight intelligence: explainable weighted scoring over speech,
  audio, wording and scene-cut signals with per-signal breakdowns and reasons.
- Milestone 7 editing engine: non-destructive multi-segment clips with validated
  fields, aspect ratio/crop settings, and a clip editor UI.
- Milestone 8 rendering: real FFmpeg export of multi-segment clips with
  aspect-ratio crop, live progress, cancellation and persisted export records.
- Rust core with SQLite project database, atomic `project.json`, project tree.
- Supervised Python AI engine over versioned JSONL IPC (`clipforge.ipc/1`).
- Dashboard, project workspace, project creation/listing, system capability and
  privacy screens.
- CPU/RAM/disk/GPU capability probe and backend health check.
- Rust and Python unit tests for migrations, path safety, protocol validation,
  file-database persistence, metadata parsing and real FFmpeg media import.
- `npm run check` aggregate verification and Cargo-locating `scripts/test-rust.ps1`.
- Architecture, dependency/licensing audit, privacy and security docs.

### Changed

- Database schema v2 adds `media_files.thumbnail_path` and rejects duplicate
  source paths per project (case-insensitive).
- Media playback uses Tauri's asset protocol with explicit allow-listing of
  database-derived source and thumbnail paths; the renderer cannot request
  arbitrary files.
- Import is a single blocking worker command with a hard FFprobe/FFmpeg timeout;
  the UI shows a real busy state and never a fake progress percentage.
- Database schema v3 adds `analysis_jobs.result_json`; job state transitions are
  guarded so late engine events cannot change a terminal job.
- Engine events are persisted by the Rust job manager before the UI is notified;
  Tauri-incompatible dotted event names are forwarded as `job/*`.

### Fixed

- `python -m clipforge.main` exited without serving because the module lacked an
  entry-point guard. Covered by a subprocess test of the exact command the Rust
  supervisor launches.
- Database schema check now refuses to open a database created by a newer
  ClipForge version instead of silently running against an unknown schema.

### Verified

- Window launch, Python handshake, real Tauri command round-trip for project
  creation, restart persistence and clean process shutdown on Windows 11.
- Real media import through the webview: a 20-second H.264/AAC MP4 produced
  1280×720 at 30 fps with a 20 000 ms duration, a real JPEG thumbnail, playback
  through `asset.localhost` (`readyState` 4) and persistence across a restart.
- Duplicate imports are rejected as conflicts; removing media deletes only the
  reference and generated thumbnail and leaves the source file untouched.
- Job engine on a 1 GiB file: cancellation at 3.2% stayed cancelled, a completed
  scan matched an independently computed SHA-256 and byte count, jobs survived a
  restart, and a force-killed scan was recovered as failed on the next launch.
- The frozen engine executable answered `ping` and `shutdown` over a real pipe.
- Real transcription of synthesized speech through the app: language `en`, two
  ordered timestamped segments and text matching the spoken content, with
  cancellation sticking and the transcript surviving a restart.
- Real scene detection on a 16 s video with four distinct segments: 4 ordered
  scenes with 4 sampled JPEG frames, rendered in the scene strip, and clicking a
  scene moved the player.
- Real highlight detection on a 24 s speech video: refused without a transcript,
  then 2 ranked candidates with all four signals, weights summing to 1,
  component points matching each confidence, and written reasons.
- Real clip editing through the UI: a clip grew from 1 to 2 segments (0:05 →
  0:15), persisted, then was deleted through the modal with the project count
  returning to 0. Invalid ranges and out-of-bounds segments were rejected.
- Real export through the app: a two-segment clip rendered to a 1080×1920
  H.264/AAC MP4 of exactly 12 s with increasing progress; a second export was
  cancelled mid-render and left no output file.

### Known limitations

- Media import, playback, jobs, transcription, scene detection, highlight
  scoring, clip editing and rendering are implemented (Milestones 2–8).
  Subtitles and installer packaging are not (Milestones 9–10). The UI does not
  pretend otherwise.
- Export requires an FFmpeg build with `h264_mf`; machines without it get an
  explicit refusal.
- There is one fixed export preset (H.264/AAC MP4, 8 Mbps, 1080p class).
- Highlight scoring is deterministic heuristics over real signals, not a
  semantic model; there is no embedding-based relevance yet.
- Scene thumbnails are capped at 200 per run and are approximate midpoint frames.
- Only the Whisper `tiny` model is wired and there is no in-app model download
  yet; without a locally installed model the Transcribe button is disabled with
  an explanation.
- Jobs run one at a time, so a long transcription delays queued jobs.
- The frozen engine is built but not yet bundled into the installer; FFmpeg is
  likewise downloaded for development only.
- No installer yet (Milestone 9).
- Python ML dependencies are installed for local transcription; models are
  data-only downloads and no model weights are committed or bundled.
