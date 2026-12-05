# Project status

Last updated: 2026-12-05 (Milestone 1 complete)

## Milestones

| # | Milestone | Status | Notes |
| --- | --- | --- | --- |
| 1 | Application foundation | ✅ Complete | Shell, DB, project management, IPC and dashboard verified on Windows 11 |
| 2 | Media engine | ⬜ Not started | FFmpeg import/metadata/thumbnails/playback |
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

## Known issues / risks

- Dev machine has Python **3.14**; faster-whisper/CTranslate2/PyAV wheels are not
  guaranteed. Pin 3.12 before the M3 packaging spike.
- No FFmpeg binary on the dev machine; M2 must obtain an LGPL build and record
  its checksum in `docs/DEPENDENCIES.md`.
- GPU is AMD Radeon 860M (no CUDA). This is intentional: CPU-first development.
- The bundled-model and installer pipeline (M9) is unproven; PyInstaller and
  NSIS still need a spike.
- `lucide-react` 1.x icons render correctly in the dashboard but the full icon
  set has not been reviewed visually.

## Architectural decisions (ADR summary)

1. Rust owns persistence and all filesystem/process access (see `docs/ARCHITECTURE.md`).
2. Python AI engine is a supervised sidecar over JSONL — no HTTP/localhost.
3. SQLite via `rusqlite` (bundled); no large blobs; `project.json` as recovery manifest.
4. FFmpeg invoked as an external LGPL binary with argument vectors only.
5. CPU-first processing; CUDA is optional and capability-gated.
6. No fake analysis or progress anywhere; unavailable features are not shown.

## Next development steps

1. Start M2: pin an FFmpeg/FFprobe LGPL build, add checksum-verified download,
   import dialog, `ffprobe` metadata, thumbnails, `media_files` persistence.
2. Add media playback through Tauri's asset protocol with allow-listed paths.
3. Then M3: job manager with progress/cancellation events + PyInstaller spike on
   Python 3.12.
