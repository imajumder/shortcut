# Project status

Last updated: 2026-12-05 (Milestones 9–10 in progress, auto captions added)

## Milestones

| # | Milestone | Status | Notes |
| --- | --- | --- | --- |
| 1 | Application foundation | ✅ Complete | Shell, DB, project management, IPC and dashboard verified on Windows 11 |
| 2 | Media engine | ✅ Complete | FFmpeg pin/fetch, FFprobe metadata, thumbnails, playback, removal verified with real media |
| 3 | Python backend integration | ✅ Complete | Concurrent job manager with progress/cancel events, persisted jobs, crash recovery, frozen sidecar |
| 4 | Transcription + audio | ✅ Complete | FFmpeg audio extraction, faster-whisper transcription, timestamped segments, stored transcripts |
| 5 | Visual intelligence | ✅ Complete | PySceneDetect cut detection, sampled scene frames, scene strip UI |
| 6 | Highlight intelligence | ✅ Complete | Explainable weighted scoring over speech, audio, wording and scene-cut signals |
| 7 | Editing engine | ✅ Complete | Non-destructive multi-segment clips, aspect ratio/crop, validated edits |
| 8 | Rendering | ✅ Complete | Real FFmpeg render of multi-segment clips with progress, cancel and persisted export jobs |
| 9 | Production packaging | ✅ Complete | Model manager, bundled engine/FFmpeg resources, NSIS installer built and install/uninstall verified |
| 10 | Public release | ✅ Complete | CI, release workflow, notices, checklist and docs; no public release has been published |

## Milestone 1 — complete

Implemented:

- [x] Monorepo skeleton (`apps/desktop`, `services/ai-engine`, docs, scripts).
- [x] Tauri 2 Rust core, capability allow-list, per-user app data paths.
- [x] SQLite schema v1, forward migrations, newer-schema guard, WAL, foreign keys.
- [x] Project creation/list/reveal with atomic `project.json` and full folder tree.
- [x] Supervised Python engine (`ping`, `capabilities`, `shutdown`), auto-restart,
      crash reporting and graceful shutdown on app exit.
- [x] React dashboard, create-project flow, settings/capability screens.
- [x] Rust tests for schema migration, path safety, file-database persistence,
      project creation and protocol validation; Python protocol tests including a
      real subprocess test of the exact command Rust spawns.
- [x] ESLint/TypeScript checks, `npm run check` aggregate script and dev scripts
      that resolve Rust/Python without modifying the machine `PATH`.

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7, no CUDA device.

- `npm run typecheck` — pass.
- `npm run lint` — pass, no warnings.
- `cargo clippy --all-targets -- -D warnings` — pass.
- `npm run check` — 26 Rust tests and 9 Python tests pass.
- `npm run dev` — Vite at `localhost:1420`, window titled "Shortcut",
  Python engine handshake `engine 0.1.0`, backend state `online`.
- End-to-end through the real webview over Tauri IPC: `get_app_info`,
  `create_project`, `list_projects`, `get_backend_status`, `ping_backend` all
  returned real values. Project folder tree and `project.json` were written to
  `Documents\ClipForgeProjects`, and the SQLite row was created.
- Restart test: after stopping and relaunching the app, `list_projects` returned
  the created project with its original directory. Closing the app left no
  orphaned `clipforge.exe` or Python processes.
- The smoke-test project was removed after verification; the app data directory
  remains otherwise empty.

### Decisions made during verification

- Fixed a real defect found only by launching: `clipforge.main` lacked an
  entry-point guard, so `python -m clipforge.main` exited silently. A subprocess
  test now covers the exact command the Rust supervisor runs.
- Added a shared `scripts/test-rust.ps1` so `npm run check` works on machines
  where Cargo is installed but not on `PATH` (this machine).
- Python 3.12 installation is intentionally deferred to Milestone 3. The engine
  currently uses only the standard library plus Pydantic, which is fully
  supported on 3.14; pinning 3.12 matters when ML wheels and PyInstaller enter.

## Milestone 2 — complete

Implemented:

- [x] Pinned BtbN `win64-lgpl` FFmpeg 8.1 build with a fixed SHA-256,
      `scripts/fetch-ffmpeg.ps1`, and a build guard that rejects `--enable-gpl`
      or `--enable-libx264` and reports `h264_mf` availability.
- [x] `npm run setup` fetches/verifies the media tools by default; a separate
      `npm run setup:ffmpeg` and `-SkipMediaTools` path keep setup controllable.
- [x] SQLite schema v2: `thumbnail_path`, unique `(project_id, path COLLATE
      NOCASE)` index, tested v1→v2 migration that preserves existing rows.
- [x] Rust media layer: tool resolution, argument-vector process runner with a
      hard timeout and drained pipes, FFprobe JSON parser (real metadata only),
      atomic JPEG thumbnail extraction, import/list/remove, capability report.
- [x] Duplicate imports rejected as conflicts; source files are only read, never
      copied, moved or modified; removal deletes only the reference/thumbnail.
- [x] Project workspace UI: import picker, real importing state, metadata panel,
      source/thumbnail list, embedded video/audio playback, explicit unsupported
      codec/missing-file notices, removal confirmation.
- [x] Tauri asset protocol enabled with a runtime allow-list populated only from
      database-derived paths; CSP already permits `asset:` in `img`/`media`.
- [x] Settings media-engine panel showing real FFmpeg/FFprobe versions, paths,
      LGPL verification status and `h264_mf` availability.

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7, no CUDA device.

- Pinned archive SHA-256 matched; `ffmpeg -buildconf` has no `--enable-gpl` and
  no `--enable-libx264`; `h264_mf` is listed.
- `npm run check` — pass: typecheck, ESLint, **50 Rust tests**, **9 Python tests**.
  The Rust suite includes a real FFmpeg-generated MP4 import with metadata and
  JPEG thumbnail assertions.
- `cargo clippy --all-targets -- -D warnings` — pass.
- CDP-driven real import through the running webview: a 20 s H.264/AAC MP4
  reported 20 000 ms, 1280×720, 30 fps, `h264`/`aac`, `.mp4`, and produced a
  loadable JPEG thumbnail.
- Playback loaded through `http://asset.localhost/...` with `readyState` 4,
  duration 20 s, correct poster and visible metadata; audio playback path uses
  the same allow-listed asset URL.
- Duplicate import returned `CONFLICT` / "This file is already part of the
  project."; an unknown project returned a not-found message.
- Restart persistence: after closing and relaunching, the project, media record,
  thumbnail and playback metadata were still present.
- Removal: media list and project media count returned to 0, the generated
  thumbnail was deleted, and the source file still existed.
- Smoke project, database rows, sample media and temp scripts were removed
  afterwards; no orphaned `clipforge.exe` or Python process remained.

### Decisions and trade-offs

- FFmpeg is an external LGPL binary invoked with an argv vector only. We avoid
  GPL `libx264`; H.264 export will use `h264_mf` in Milestone 8. The downloader
  fails closed on checksum or license-guard mismatch.
- `Database` is cloneable (`Arc<Mutex<Connection>>`) so import/probe work can run
  on a blocking worker without holding Tauri state across an await. A single
  connection serialises writes; this is sufficient for local single-user use.
- Thumbnails are files under `<project>/media/thumbnails`, not database blobs.
  They are written to a unique temp file and renamed, so a crash cannot leave a
  half-written image.
- Playback is intentionally not transcoded yet. If Chromium cannot decode a
  container/codec, the UI says so plainly instead of showing a broken player.
- Import is one command, but the UI exposes it as a busy state rather than a
  fake percentage because FFprobe/thumbnail time is not reliably knowable.

## Milestone 3 — complete

Implemented:

- [x] Python job runner on a worker pool while the protocol loop keeps reading
      stdin, so `job.cancel` is handled during work. Progress frames are coalesced
      and only ever report completed real work.
- [x] Cooperative cancellation between work units, with `job.started`,
      `job.progress`, `job.completed`, `job.failed` and `job.cancelled` events.
- [x] Real `media_fingerprint` job: streams the file, computes SHA-256, detects
      the container from magic bytes, reports byte-based progress and cancels
      between chunks. Expected failures are user-readable; crashes cannot kill
      the engine.
- [x] SQLite schema v3 (`analysis_jobs.result_json`) and typed job persistence:
      queued → running → terminal transitions, guarded so late events cannot
      change a finished job.
- [x] Rust `JobManager`: starts jobs, persists every engine event, forwards
      normalized `job://updated` records to the UI, cancels safely (including the
      start/cancel race), and recovers interrupted jobs on the next launch.
- [x] Project workspace job panel: real progress bar, stage, cancel, SHA-256 and
      container result, and honest failure text.
- [x] PyInstaller one-folder sidecar build (`scripts/build-engine.ps1`,
      `npm run build:engine`) and a real handshake against the frozen executable.
- [x] Tests: Python job/fingerprint/cancellation/frame-concurrency suites, Rust
      job lifecycle/terminal-guard/recovery tests, and a v2→v3 migration test.

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7, no CUDA device.

- `npm run check` equivalent: typecheck, ESLint, **58 Rust tests**, **25 Python
  tests** pass; `cargo clippy --all-targets -- -D warnings` is clean.
- Frozen sidecar (`PyInstaller 6.22.3`, Python 3.14) answered a real `ping` and
  `shutdown` over stdin/stdout with valid protocol frames.
- CDP-driven end-to-end on a 1 GiB file: a running scan was cancelled at 3.2%
  and stayed cancelled; a second scan completed at 100% with a SHA-256 that
  matched an independently computed digest and the exact byte count.
- Persistence: completed and cancelled jobs survived a full app restart.
- Crash recovery: a scan at 40.6% was interrupted by force-killing the app; on
  restart it was marked failed with "ClipForge stopped before this job finished.
  Run it again." while finished jobs stayed intact.
- Smoke projects, database rows and the 1 GiB temp file were removed afterwards;
  no orphaned app or Python process remained.

### Decisions and trade-offs

- Jobs execute sequentially (`max_workers=1`) to protect the 13.6 GB target
  machine from parallel model memory spikes. Additional jobs queue in the
  executor; the UI shows them as dispatched with real progress once they start.
- Rust owns job state; Python only reports events. Every UI update is read back
  from SQLite, so the renderer cannot display progress that was not persisted.
- Progress is byte-based for the fingerprint job, not time-based. There is no
  ETA because throughput varies by disk and file.
- The event hook is a weak reference to avoid an Arc cycle between the backend
  manager and the job manager.
- Tauri event names cannot contain dots, so protocol `job.*` events are forwarded
  as `job/*`; the persisted `job://updated` record is what the UI consumes.

## Milestone 4 — complete

Implemented:

- [x] `transcribe` job: FFmpeg extracts canonical mono 16 kHz PCM WAV into the
      project's `analysis/audio`, then faster-whisper (CPU, int8, VAD) runs on the
      decoded float32 array. Progress is the last segment end over the duration.
- [x] Transcripts and ordered timestamped segments persisted in SQLite (one per
      media file, replaced atomically), with a real confidence score derived
      from the model's average log probability.
- [x] Rust pipeline: job plan per type, audio extraction with a duration-based
      timeout, structured-result persistence before a job is marked completed.
- [x] Project workspace transcript panel: availability notice when no model is
      installed, transcribe/cancel controls, progress, and click-to-seek segments.
- [x] Model status command reporting the installed Whisper model truthfully.

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7, no CUDA device, Whisper `tiny` model installed locally.

- `npm run check` equivalent: typecheck, ESLint, **63 Rust tests**, **32 Python
  tests** pass; `cargo clippy --all-targets -- -D warnings` is clean.
- Real end-to-end transcription through the running app of synthesized speech:
  language `en`, two ordered segments, and text matching the spoken content
  ("Welcome to clip forge… transcribe these words accurately"). Stages observed:
  extracting audio → loading model → transcribing → done, ending at 100%.
- Cancellation during a running transcription stuck at `cancelled`.
- After an app restart the transcript and both job records were still present.
- Smoke project, rows and temp media were removed afterwards; no orphaned
  process remained.

### Decisions and trade-offs

- Audio decoding uses the standard-library `wave` module and numpy instead of
  faster-whisper's PyAV path, which is broken with PyAV 19. This also removes a
  container-demuxer dependency from our own pipeline.
- Native ML libraries are imported on the protocol thread (`JobDefinition.prepare`)
  before the worker starts. A worker importing numpy while the main thread was
  blocked on stdin deadlocked on Windows; this was reproduced and is covered by
  tests.
- The `tiny` model is the only wired model for now. It is small and fast on CPU;
  larger models and user-selectable downloads belong to the model manager (M9).
- A transcript is saved before the job is marked completed. If saving fails the
  job is reported failed rather than completed without data.

## Milestone 5 — complete

Implemented:

- [x] `detect_scenes` job: PySceneDetect `ContentDetector` (threshold 27) decodes
      the video once with real frame-based progress; cancellation unwinds the
      detection pass.
- [x] Representative-frame sampling: the midpoint of each scene is seeked and
      written as a 320 px JPEG with fixed `scene-NNNN.jpg` names into a
      per-run folder resolved by Rust. Capped at 200 frames per run.
- [x] Rust persistence: scenes are validated (ordered ranges, fixed file names,
      existing files inside the run folder) and stored in `scenes`; the
      previously stored run's folder is pruned only after success, and a
      failed/cancelled run's partial folder is removed.
- [x] `list_scenes` command resolves thumbnails from the project directory and
      allow-lists them for the asset protocol only when the file exists.
- [x] Scene strip in the project workspace: thumbnail, start time, click to
      seek the player; detect/cancel controls with real progress.
- [x] Removing media also deletes its derived scene previews and extracted
      audio (never the source).

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7, OpenCV 5.1.0, PySceneDetect 0.7.3.

- `npm run check` equivalent: typecheck, ESLint, **65 Rust tests**, **37 Python
  tests** pass; `cargo clippy --all-targets -- -D warnings` is clean.
- Real end-to-end detection on a 16 s video with four visually distinct
  segments: exactly 4 ordered scenes (0–4 s, 4–8 s, 8–12 s, 12–16 s), 4 sampled
  JPEG frames, and the scene strip rendered 4 cards whose images loaded. Clicking
  a scene moved the player position.
- The first synthetic video produced only 2 scenes; PySceneDetect independently
  detected the same single cut, so the threshold was left at its default rather
  than weakened to force a test to pass.
- Scene rows and thumbnails persisted in SQLite after the app closed.
- Smoke projects, database rows and temp media were removed afterwards; no
  orphaned process remained.

### Decisions and trade-offs

- The engine writes sampled JPEGs, but only into a directory chosen by Rust and
  only with fixed names validated again on receipt. This avoids hundreds of
  extra FFmpeg processes while keeping renderer input out of path decisions.
- Each run uses its own subfolder (`analysis/scenes/<media>/<job>`), so a
  cancelled run can never corrupt the last good thumbnails.
- The default content threshold is kept. If a video's cuts are not detected, the
  UI shows the real scene count instead of inventing boundaries.
- Scene thumbnails are capped at 200 per run; all boundaries are stored, and the
  UI reports how many scenes have sampled frames.

## Milestone 6 — complete

Implemented:

- [x] `detect_highlights` job: transcript segments are grouped into windows that
      break on pauses, scene cuts and target length; each window is scored from
      the signals that exist for the file.
- [x] Signals: speech pace (words per minute), audio RMS relative to the file's
      own 90th percentile, lexical cues (question, emphasis, numbers, phrase
      list) and scene cuts per minute when scenes exist. Missing signals are
      excluded and weights renormalised, never guessed.
- [x] Per-signal breakdown (`normalized`, `weight`, `points`) plus a written
      reason, category, title, excerpt and rank for each candidate.
- [x] Rust validation of candidate ranges, confidence, text lengths, rank and
      score components, then atomic replacement in `highlight_candidates`.
- [x] `list_highlights` command and a Highlights panel: confidence, signal bars,
      unavailable-signal note, reason, excerpt and play-from-here.
- [x] Highlights require a transcript and say so clearly; scenes are optional.

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7, Whisper `tiny`, PySceneDetect 0.7.3, OpenCV 5.1.0.

- `npm run check` equivalent: typecheck, ESLint, **66 Rust tests**, **45 Python
  tests** pass; `cargo clippy --all-targets -- -D warnings` is clean.
- Real end-to-end on a 24 s speech video with three visual scenes: highlights
  without a transcript were refused with `VALIDATION_ERROR` / "Transcribe this
  file before finding highlights."; after transcribe and scene detection, the
  highlight job completed and stored 2 ranked candidates.
- Every stored candidate had a valid range, all four signal components, weights
  summing to 1, component points summing to the stored confidence, and a reason.
  Example: "Speech at 182 words per minute; above-average audio energy; 2 scene
  cuts; uses emphasis wording." at 78% confidence.
- The UI rendered both cards with four signal bars each and Play moved the
  player. Smoke projects and rows were removed afterwards; no process remained.

### Decisions and trade-offs

- Scoring is deterministic and heuristic, not a neural model. This is honest
  about what runs today and needs no model download; semantic embeddings can be
  added later as another explained signal.
- Weights are fixed and documented (speech 0.35, audio 0.30, wording 0.20,
  visual 0.15) and renormalised when a signal is absent. A candidate's score is
  the weighted sum, so the UI can show exactly where it came from.
- Audio energy is relative within one file, so two recordings are not
  comparable; the reason text and bar labels say what was measured.
- Only the top 10 candidates are kept per run, ranked by score.

## Milestone 7 — complete

Implemented:

- [x] Non-destructive clips (`clips` + `clip_segments`): a clip references
      source ranges and never copies or modifies the source file.
- [x] Multi-segment clips with per-project listing, aggregate duration and
      segment counts computed in SQL.
- [x] Validated fields: name, title, description, aspect ratio (9:16, 4:5, 1:1,
      16:9), crop mode (center, top, bottom), 1–50 segments, each ending after it
      starts and inside the source duration.
- [x] Transactional create/update/delete; updates replace all segments at once.
- [x] Commands for options, create/list/get/update/delete, each refreshing the
      project timestamp.
- [x] UI: “Clip” on any highlight creates a clip; a Clips panel lists them; an
      editor modal edits name/title/description/ratio/crop and segment times,
      adds a segment from the current player position and deletes with a
      two-step confirmation.

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7.

- `npm run check` equivalent: typecheck, ESLint, **70 Rust tests**, **45 Python
  tests** pass; `cargo clippy --all-targets -- -D warnings` is clean.
- Real UI run on a 20 s video: created a 5 s clip, opened it from the Clips
  panel, added a segment from the player, saved, and the row updated from
  “0:05 · 1 segment” to “0:15 · 2 segments”; deleting it through the modal
  removed the row and the project clip count returned to 0.
- Invalid input was rejected with real messages: reversed range →
  “Every segment must end after it starts.”; past the media end → “A segment
  extends past the end of the source file.”
- Smoke project, rows and temp media were removed afterwards; no process remained.

### Decisions and trade-offs

- Segments may overlap or repeat on purpose: editors often build a clip from
  disjoint moments. Total duration is the sum, not the union.
- The source duration check allows 500 ms of slack because FFprobe durations and
  frame timestamps can disagree by a frame.
- Crop is stored as a mode now; the actual crop math belongs to the renderer
  (M8), so the UI offers only modes the render step will implement.
- The editor keeps segments as editable seconds with validation on save, so a
  half-typed value never reaches the database.

## Milestone 8 — complete

Implemented:

- [x] One-process FFmpeg render per clip: each segment is trimmed, segments are
      concatenated, and the result is cropped to the clip aspect ratio (anchored
      by crop mode) and scaled to 1080p-class output.
- [x] H.264 via Windows Media Foundation (`h264_mf`) and AAC audio; the export is
      refused with a clear message if the encoder is unavailable.
- [x] Real progress parsed from `-progress pipe:1` (`out_time_us`) against the
      clip's duration; progress is persisted before the UI is notified.
- [x] In-flight process registry with cancellation that kills FFmpeg; output is
      written to a `.part` file and renamed only on success.
- [x] Persisted `export_jobs` lifecycle with single terminal transition, stderr
      tail stored on failure, and interrupted exports recovered as failed at the
      next launch.
- [x] Commands for start/cancel/list/reveal and an Exports panel with a live
      progress bar, cancel and a folder action; Export button on each clip.

### Verification performed (2026-12-05)

Environment: Windows 11 (build 26300), Node 24.21, Rust 1.98.1 MSVC,
Python 3.14.7, FFmpeg 8.1 LGPL with `h264_mf`.

- `npm run check` equivalent: typecheck, ESLint, **79 Rust tests**, **45 Python
  tests** pass; `cargo clippy --all-targets -- -D warnings` is clean.
- The Rust suite includes a real render test: a two-segment clip is encoded and
  re-probed as H.264, 1080×1080, ~2 s.
- Through the running app: a two-segment (6 s + 6 s) clip with aspect 9:16
  produced `exports/Rendered highlight-….mp4`, probed as **1080×1920, H.264,
  AAC, 12 s**, with 11 strictly increasing progress updates.
- A second export was cancelled at 17.4%: the row stayed `cancelled` and no
  output file was left behind.
- The Exports panel listed both records and offered the folder action for the
  completed one.
- Smoke projects, exports and temp media were removed afterwards; no process
  remained.

### Decisions and trade-offs

- Rendering always re-encodes: segments are trimmed, concatenated and cropped,
  so stream copy is impossible. The cost is encode time; `h264_mf` keeps it
  hardware-accelerated on this machine.
- The encode target is fixed (H.264/AAC MP4, 8 Mbps) and recorded as
  `mp4-h264-aac` in `export_jobs`; richer presets arrive with the export UI.
- Resolution is chosen from the aspect ratio (1080p class). CPU-first machines
  without `h264_mf` get an explicit refusal, not a silently different codec.
- Cancellation kills the process and cleans the partial file; the database row
  is terminal immediately and late worker updates are ignored.
- Progress is measured output time over clip duration, so it reflects encoded
  media rather than a timer.

## Milestone 9/10 + auto captions

Implemented:

- [x] Model manager: pinned Whisper `tiny` manifest (URL, size, SHA-256, MIT
      license), HTTPS download with real progress, cancellation, `.part` +
      rename activation, hash verification, `installed.json` marker, and removal.
- [x] Settings "Speech models" panel with install/cancel/remove, progress and
      license/source text; transcription becomes available without a restart.
- [x] Release packaging: FFmpeg and the frozen engine are declared as Tauri
      resources; the engine resolver looks in `resources/clipforge-engine/`;
      NSIS is configured for a per-user install; `scripts/build-release.ps1`
      (`npm run build:release`) builds everything and renames the installer to
      `ClipForge-AI-Setup-x64.exe`.
- [x] Auto captions: SRT cues generated from the transcript remapped onto a
      clip's edited timeline, stored per clip, editable and validated, and burned
      into exports through libass.
- [x] M10 repository deliverables: GitHub CI and tagged-release workflows,
      `THIRD_PARTY_NOTICES.md` and `docs/RELEASE.md`.
- [x] LLM-assisted ranking (toggleable, on by default when the model is
      installed): the heuristic scorer shortlists up to 10 candidates, a local
      Qwen2.5-1.5B-Instruct GGUF re-ranks them and writes title/summary/reason
      for the top 3, and the heuristic title and reason stay visible. Schema v4
      stores the refined text beside the heuristic columns.
- [x] One-click auto pipeline (schema v5 `pipeline_runs`): import can start a run
      that chains transcribe → scenes → highlights → LLM re-rank → N captioned
      clips → optional export. It is event-driven, cancellable, persists every
      stage and recovers interrupted runs. Settings cover auto-run on import,
      auto-export, draft-clip count (default 3), aspect ratio (default 9:16) and
      crop mode.

### Verification performed (2026-12-05)

- `npm run check` equivalent: typecheck, ESLint, **92 Rust tests**, **45 Python
  tests** pass; clippy with `-D warnings` is clean in debug and the release
  profile compiles without warnings.
- Model manager, end to end in a temporary data directory: a real 74.6 MB
  download was cancelled mid-transfer (not installed, stage `cancelled`), then
  installed through the Settings UI with progress, and removed afterwards.
  Checksums are verified by the downloader before activation.
- Auto captions on a real speech video: transcribe → clip → generate produced 3
  SRT cues aligned to the clip timeline; an invalid SRT was rejected with
  `VALIDATION_ERROR`; exporting the captioned clip completed and the temporary
  SRT was removed; the editor's Auto caption button filled the textarea.
- The Rust suite includes a real FFmpeg render with burned-in captions.
- LLM ranking, end to end: after a real transcript, scene pass and highlight
  run, the Rust job manager automatically chained `rank_highlights`; the stored
  highlight gained an AI title ("Finding the Best Moments") and summary at 85%
  while its heuristic reason was preserved. With the toggle off, a new
  detection produced no additional ranking job. The Settings toggle and the AI
  badge rendered in the UI. On this CPU the 1.5B model ranked 6 candidates in
  about 12 seconds.
- Auto pipeline, end to end: importing a video with automation enabled started
  a run within 220 ms. It chained transcribe → scenes → highlights → LLM
  ranking → clip creation → captions → export, finished at stage `done`, and
  honoured the configured 1:1/top crop and one draft clip. The created clip had
  4 caption cues and its export was a real MP4 on disk. The UI stage checklist
  showed all 7 stages done.
- The NSIS installer was verified for real: silent install of
  `ClipForge-AI-Setup-x64.exe` (228.7 MB), 791 MB installed including the
  engine sidecar and FFmpeg/FFprobe, the installed **release** app launched and
  its bundled engine completed the handshake, then the silent uninstall removed
  every installed file while `%LOCALAPPDATA%\ClipForgeAI` was preserved.
- Every release must rebuild the installer and repeat the
  `docs/RELEASE.md` checklist; a published installer is never reused.

### Decisions and trade-offs

- Model downloads are data-only and pinned per file. There is no resume yet: a
  cancelled download restarts, but already verified files are reused.
- Captions are stored as SRT text (one row per clip) so users can edit them;
  save validates the timing before it reaches the renderer.
- Burn-in runs FFmpeg with the exports folder as its working directory, so the
  subtitles filter receives a bare file name instead of an escaped Windows path.
- The only bundled model entry is Whisper `tiny`; the manifest is the single
  place to add more.
- LLM re-ranking is advisory: the heuristic score and reason are never
  overwritten, only refined text is added. The model's answer is validated
  (indices, unique entries, bounded text, 0–100 scores); on any failure the
  heuristic results stand and the ranking job is marked failed.
- The ranking model is a 1.5B Q4 GGUF (about 1.1 GB, Apache-2.0) run on CPU via
  llama.cpp. It is optional: without it, everything else works and the toggle is
  disabled with an explanation.
- Only the top 10 heuristic candidates reach the LLM, and only the top 3 are
  kept, so inference cost stays bounded regardless of video length.
- The pipeline orchestrator is a thread per run that reacts to terminal job and
  export events; it never polls. Each run records the settings it started with,
  so changing settings later does not alter an in-flight run.
- Ranking is best effort inside the pipeline: if the LLM stage fails, the run
  continues with heuristic highlights instead of throwing away the analysis.

## Known issues / risks

- FFmpeg and the frozen engine are bundled by the release build; the packaging
  guard still fails if the GPL check trips or a resource is missing.
- Preview is limited to Chromium-supported containers/codecs. MKV/AVI/MPEG-4
  visual codecs currently show an explicit "no preview" note; preview transcoding
  is a later milestone.
- Import blocks a worker thread while FFprobe/thumbnail run; a single huge or
  unreachable file can occupy that worker for up to the 60 s/120 s timeouts.
- Dev machine has Python **3.14**; the full ML stack (faster-whisper,
  CTranslate2, onnxruntime) installs and runs there, but the release still pins
  Python 3.12.
- The `scenedetect` package pulls in the GUI `opencv-python` in addition to the
  headless build. Release packaging should exclude the GUI copy; it is not
  imported by the engine.
- Scene thumbnails are capped at 200 per run, and a scene thumbnail is only an
  approximate midpoint frame (OpenCV seeks to the nearest decodable frame).
- The model catalog covers five Whisper speech models and four GGUF ranking
  models, plus any model already pulled into a local Ollama server. Transcription
  needs the selected Whisper model to be installed from Settings → Models; until
  then the Transcribe button and "Run everything" explain what to install.
- The frozen engine ships inside the installer resources; release builds fail
  with an actionable error if `clipforge-engine.exe` is missing.
- Jobs run one at a time; a long model job will delay queued jobs. A visible
  queue is planned with the analysis UI.
- GPU is AMD Radeon 860M (no CUDA). This is intentional: CPU-first development.
- The NSIS installer is built and was verified by a silent install/uninstall;
  it must be rebuilt and re-verified for every release.

## Architectural decisions (ADR summary)

1. Rust owns persistence and all filesystem/process access (see `docs/ARCHITECTURE.md`).
2. Python AI engine is a supervised sidecar over JSONL — no HTTP/localhost.
3. SQLite via `rusqlite` (bundled); no large blobs; `project.json` as recovery manifest.
4. FFmpeg invoked as an external LGPL binary with argument vectors only.
5. CPU-first processing; CUDA is optional and capability-gated.
6. No fake analysis or progress anywhere; unavailable features are not shown.

## Next development steps

1. Broaden the model manager beyond Whisper `tiny` (base/small and a CPU/GPU
   choice) and add download resume.
2. Add export presets beyond the fixed H.264/AAC 1080p-class target.
3. Add preview transcoding for containers/codecs Chromium cannot decode.

## Post-release pass — product rename, model selection, UI simplification

Requested after 0.1.0 shipped: fewer surfaces, a neutral professional theme,
working highlights/transcription, a one-click run, and a real model chooser.

### Product

- Renamed the product to **Shortcut** in the window title, sidebar, installer
  (`Shortcut-Setup-x64.exe`) and docs. Installed identity is unchanged on
  purpose: bundle identifier `ai.clipforge.desktop`, data in
  `%LOCALAPPDATA%\ClipForgeAI`, projects in `Documents\ClipForgeProjects`,
  the sidecar `clipforge-engine.exe`, the `clipforge.ipc/1` protocol and the
  `CLIPFORGE_*` overrides keep existing installs and projects upgradeable.

### Interface

- Replaced the gradient hero/stat/engine-chip dashboard with one flat dark
  theme (neutral greys, one accent, 3–6 px corners, no glows or gradients).
  The whole stylesheet was rebuilt from the token block; dead hero/stat/
  engine-chip rules were deleted.
- Overview now opens on a **System check** card: AI engine, media tools,
  speech model, highlight ranking, graphics and memory, each read from the
  same backend calls the jobs use, with an action when something is missing.
  The duplicate "AI engine" card and the bottom-left "ENGINE ONLINE" chip are
  gone.
- Project workspace has a **Run everything** band: it starts the full
  pipeline, becomes Stop while it runs, and explains the blocker (no media,
  missing speech model) instead of failing inside the engine.
- Create-project modal keeps focus in the name field: the focus trap only
  re-runs when the dialog opens, so typing can no longer bounce focus to the
  close button.

### Models, hardware and GPU

- Settings → Models lists the catalog by category (speech, ranking), smallest
  first, with size, RAM/VRAM requirements, licence and a per-model fit badge.
  Speech and ranker choices are stored separately and drive the jobs.
- Any model already pulled into a local Ollama server can be used for ranking
  as `ollama:<name>`; it is only reported as available when the server
  actually serves it.
- `hardware.rs` probes CPU, RAM and GPU and scores each model against the
  published requirements (RAM points, core points, GPU bonus). The badge shows
  insufficient/marginal/good/excellent with the score, and a warning lists the
  first failing requirement.
- The Use GPU switch is honest: on this machine (AMD Radeon 860M, no CUDA) it
  warns that there is no CUDA device and keeps processing on the CPU unless the
  user insists; the engine also falls back to CPU if CUDA is requested without
  the runtime.

### Analysis fixes

- `detect_highlights` no longer requires a transcript. Transcript segments are
  optional, scene cuts are optional, and windows fall back to a 30 s grid over
  `durationMs`. Missing signals are reported as missing instead of scoring
  zero, and the weights renormalise over what exists.
- Transcription takes an explicit `device` (`cpu` or `cuda`) and a silent CPU
  retry, and the disabled state now names the model to install.

### Verification

- `npm run typecheck`, `npm run lint`, `vite build` — pass.
- `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` — pass.
- `cargo test` — 106 passed.
- `pytest` — 53 passed.
- The engine was driven over the real JSONL protocol with an audio-only file
  (no transcript, no models installed) and returned ranked candidates.
- Model fit scores now discount large models on CPU-only machines, so the
  rating orders the list instead of showing 100/100 everywhere.
- The Media engine panel shows compact versions (`8.1.4`) and drops the raw
  binary paths and FFmpeg copyright banner.
- Window sizing: the configured size is now an upper bound. On launch the app
  clamps itself to 92% of the monitor and recentres, so a 1440x900 request on a
  150% 1920x1200 desktop no longer opens with its edges off-screen.
- Installer rebuilt and verified again with a silent install, launch and
  silent uninstall: 294 files installed for the temp folder, the app opened on
  the Shortcut Overview with the engine online and FFmpeg detected, and the
  uninstall removed every installed file while `%LOCALAPPDATA%\ClipForgeAI`
  and the projects folder were preserved.

## 0.2.0 feature pass

Requested follow-ups after the rename pass, all implemented in the 0.2.0 tree:

- Transcription in the packaged app failed with `ONNXRuntimeError NO_SUCHFILE`
  for faster-whisper's Silero VAD model. `scripts/build-engine.ps1` now collects
  faster-whisper data, adds `onnxruntime` as a hidden import and fails the build
  if `silero_vad*.onnx` is missing; `transcription.py` also retries without VAD
  when the asset cannot be loaded. Covered by a pytest.
- Scene preview overlay: clicking a scene plays that source range in a
  translucent modal instead of only seeking the main player.
- Scene and highlight lists have per-item checkboxes, a select-all toggle (on by
  default) and a "Create clips from selected" bulk action.
- Link Socials page added to the sidebar as an empty placeholder.
- Spacing, settings-card symmetry and motion polish across the UI; all
  animation is disabled under `prefers-reduced-motion`.
- Projects page library totals and a Files/Duration/Size summary in the
  workspace media column.

Verified: typecheck, ESLint, Vite build, 107 Rust tests, 54 Python tests, the
frozen engine rebuilt with the VAD asset and answering `ping`/`shutdown` over
the real protocol, and the NSIS installer rebuilt as `Shortcut-Setup-x64.exe`.
