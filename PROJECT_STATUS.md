# Project status

Last updated: 2026-12-05 (Milestone 2 complete)

## Milestones

| # | Milestone | Status | Notes |
| --- | --- | --- | --- |
| 1 | Application foundation | ✅ Complete | Shell, DB, project management, IPC and dashboard verified on Windows 11 |
| 2 | Media engine | ✅ Complete | FFmpeg pin/fetch, FFprobe metadata, thumbnails, playback, removal verified with real media |
| 3 | Python backend integration | 🟨 Partial | JSONL IPC + process supervisor done; PyInstaller sidecar and job manager pending |
| 4 | Transcription + audio | ⬜ Not started | Requires Python 3.12 toolchain and model downloader |
| 5 | Visual intelligence | ⬜ Not started | PySceneDetect + frame sampling |
| 6 | Highlight intelligence | ⬜ Not started | Segmentation, scoring, explanations |
| 7 | Editing engine | ⬜ Not started | Gated on M2 timestamp/media stability |
| 8 | Rendering | ⬜ Not started | FFmpeg pipeline + export presets |
| 9 | Production packaging | ⬜ Not started | PyInstaller, FFmpeg bundle, NSIS, model manager |
| 10 | Public release | ⬜ Not started | Docs, CI, release automation, demo assets |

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
- `npm run dev` — Vite at `localhost:1420`, window titled "ClipForge AI",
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

## Known issues / risks

- FFmpeg is verified on the dev machine but is not yet copied into the Tauri
  resource bundle. Milestone 9 must bundle it, include its license/source offer,
  and fail packaging if the GPL guard trips.
- Preview is limited to Chromium-supported containers/codecs. MKV/AVI/MPEG-4
  visual codecs currently show an explicit "no preview" note; preview transcoding
  is a later milestone.
- Import blocks a worker thread while FFprobe/thumbnail run; a single huge or
  unreachable file can occupy that worker for up to the 60 s/120 s timeouts.
- Dev machine has Python **3.14**; faster-whisper/CTranslate2/PyAV wheels are not
  guaranteed. Pin 3.12 before the M3 packaging spike.
- GPU is AMD Radeon 860M (no CUDA). This is intentional: CPU-first development.
- The bundled-model and installer pipeline (M9) is unproven; PyInstaller and
  NSIS still need a spike.

## Architectural decisions (ADR summary)

1. Rust owns persistence and all filesystem/process access (see `docs/ARCHITECTURE.md`).
2. Python AI engine is a supervised sidecar over JSONL — no HTTP/localhost.
3. SQLite via `rusqlite` (bundled); no large blobs; `project.json` as recovery manifest.
4. FFmpeg invoked as an external LGPL binary with argument vectors only.
5. CPU-first processing; CUDA is optional and capability-gated.
6. No fake analysis or progress anywhere; unavailable features are not shown.

## Next development steps

1. Start M3: Python 3.12 toolchain and PyInstaller sidecar spike, then a job
   manager with real progress/cancellation events.
2. Add transcript/audio extraction and model downloader with checksum-verified
   activation; keep unavailable models and signals hidden.
3. Keep the media layer stable while adding timestamped analysis: no editor work
   before M2 metadata/timestamps have integration coverage.
