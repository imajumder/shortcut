# Development setup

## Prerequisites (development machine only)

End users never need any of this. For contributors:

| Tool | Version used | Notes |
| --- | --- | --- |
| Windows | 10/11 x64 | Primary target |
| Node.js | 24.x | npm 11+ |
| Rust | 1.98 MSVC | `rustup default stable-x86_64-pc-windows-msvc` |
| MSVC Build Tools | VS 2022 + Windows SDK | C++ desktop workload |
| WebView2 Runtime | Evergreen | Preinstalled on Windows 11 |
| Python | 3.12 (packaging), 3.11+ (engine) | 3.14 works for the protocol layer only |
| FFmpeg | Pinned LGPL build | Fetched by `npm run setup`; do not install a GPL build |

Rust and Python may be installed but not on `PATH`. The scripts in `scripts/`
resolve them explicitly. This repository does **not** modify your system `PATH`.

## First run

```powershell
npm install
npm run setup        # deps, Python venv, pinned/verified LGPL FFmpeg
npm run dev          # starts Vite + Tauri in development mode
```

`npm run setup` installs the frontend workspace, creates the engine venv and
downloads FFmpeg from the pinned URL after verifying its SHA-256. To skip or
retry the media tools independently:

```powershell
npm run setup:ffmpeg
powershell -File scripts/setup-dev.ps1 -SkipMediaTools
```

FFmpeg/FFprobe are extracted to `services/media-tools/ffmpeg` and are
git-ignored. The fetch script refuses a build that enables GPL or `libx264`.
If Python is not discoverable, set `CLIPFORGE_PYTHON` to the interpreter path for
the session:

```powershell
$env:CLIPFORGE_PYTHON = "C:\Path\To\python.exe"
```

## Useful commands

| Command | Purpose |
| --- | --- |
| `npm run dev` | Desktop app with hot reload |
| `npm run setup:ffmpeg` | Download/verify the pinned FFmpeg/FFprobe build |
| `npm run typecheck` | TypeScript strict check |
| `npm run lint` | ESLint |
| `npm run test:rust` | Rust tests (DB, paths, protocol, real media import) |
| `npm run test:python` | Pytest for the AI engine |
| `npm run check` | Typecheck + lint + Rust + Python tests |
| `npm run build:engine` | Freeze the engine sidecar with PyInstaller |
| `npm run build` | Production frontend bundle |
| `npm run tauri build` | Windows installer (after M9 packaging work) |

## How the media tools are found in development

In debug builds the Rust core resolves, in order:

1. `CLIPFORGE_FFMPEG_DIR` (a directory containing `ffmpeg.exe`/`ffprobe.exe` or
   their `bin` child)
2. `<repo>/services/media-tools/ffmpeg`
3. the running executable's directory and its `ffmpeg` child
4. the Tauri resource directory and its `ffmpeg` child

Release builds bundle the whole FFmpeg folder as a Tauri resource; the dev
fallback is compiled out. The Settings screen shows the paths and versions that
were actually found, so a misconfigured machine is visible rather than silently
guessing.

## How the Python engine is found in development

In debug builds the Rust core resolves, in order:

1. `CLIPFORGE_AI_ENGINE_DIR`
2. `<repo>/services/ai-engine` relative to the compiled manifest directory
3. `./services/ai-engine` relative to the current directory

Interpreter resolution: `CLIPFORGE_PYTHON` → `services/ai-engine/.venv/Scripts/python.exe`
→ `python` on `PATH`. In release builds the PyInstaller sidecar is used and the
development fallbacks are compiled out.

The engine is launched as `python -m clipforge.main` with `PYTHONPATH` pointing
at `src`. stdout carries JSONL protocol frames only; stderr carries logs and is
written to the app log directory.

## Background jobs

Analysis work runs through the job engine rather than blocking the protocol loop:

1. Rust inserts a `analysis_jobs` row (`queued`) and sends `job.start`.
2. Python runs the handler on a worker thread and emits `job.started`,
   `job.progress`, then one terminal event (`job.completed`, `job.failed` or
   `job.cancelled`).
3. Rust persists each event before emitting `job://updated` to the UI.
4. `job.cancel` sets a cooperative flag; the handler checks it between units of
   work.

Jobs left `queued`/`running` by a crash are marked failed on the next launch.
Only job types with a real Python handler are offered in the UI.

### Transcription

`transcribe` first asks FFmpeg for mono 16 kHz PCM WAV in the project's
`analysis/audio`, then runs faster-whisper on the decoded samples (CPU, int8,
VAD). The Rust core stores the returned segments in `transcripts` and
`transcript_segments` before marking the job completed. The model lives under
`%LOCALAPPDATA%\ClipForgeAI\models\whisper\<name>`; if it is missing, the UI
disables transcription and explains why.

Native ML libraries are imported on the protocol thread before a worker starts.
Importing them inside a worker while the main thread blocks on stdin can deadlock
on Windows, so job definitions may carry a `prepare` hook.

### Scene detection

`detect_scenes` runs PySceneDetect's content detector over the video and then
samples one midpoint frame per scene as a 320 px JPEG. Thumbnails are written to
`<project>/analysis/scenes/<media>/<job>/` (a folder per run) with fixed
`scene-NNNN.jpg` names; Rust validates every name and file before storing it and
prunes older runs only after a successful one. The scene strip in the project
workspace seeks the player when a scene is clicked.

### Highlight scoring

`detect_highlights` needs an existing transcript; scene detection is optional.
Transcript segments are grouped into windows (breaking on pauses, scene cuts and
length) and each window is scored from available signals: speech pace, audio RMS
relative to the file, lexical cues and scene-cut density. Every component records
its normalised value, weight and points, and missing signals are listed rather
than guessed. The UI shows the breakdown and the written reason. Weights live in
`services/ai-engine/src/clipforge/jobs/highlights.py`.

## Editing model

A clip is an ordered list of source ranges, plus a name, title, description,
aspect ratio and crop mode. It never copies media: creating or editing a clip
writes only database rows, and deleting it removes the rows and nothing on disk.
Segments may overlap or repeat on purpose; the clip duration is their sum.
Rendering a clip into a file is Milestone 8.

## Rendering

Exporting a clip runs one FFmpeg process: every segment is trimmed with
`trim`/`atrim`, the segments are concatenated, and the result is cropped to the
clip's aspect ratio and scaled to 1080p class. H.264 uses Windows Media
Foundation (`h264_mf`) with AAC audio. Progress is parsed from
`-progress pipe:1` and measured against the clip duration, then persisted before
the UI is notified. Cancelling kills FFmpeg; the output is a `.part` file that
is only renamed on success, so a failed export never leaves a playable-looking
partial file.

## Frozen engine sidecar

`npm run build:engine` produces
`services/ai-engine/dist/clipforge-engine/clipforge-engine.exe` (one-folder). The
build is git-ignored. Release packaging copies the whole folder and Tauri looks
for `clipforge-engine.exe` beside the app or in its resources. PyInstaller is a
development-only dependency; the frozen bundle contains our MIT code and the
Python runtime.

## Repository layout

See `docs/ARCHITECTURE.md` and the root tree. Only directories with real
functionality are created; no empty scaffolding.

## Style

- TypeScript `strict`; no `any` at API boundaries.
- Rust: `cargo fmt`, `thiserror` for errors, no `unwrap()` in commands.
- Python: type hints, small modules, structured logging to stderr.
- No dead buttons, mock scores or fabricated progress in any milestone.
