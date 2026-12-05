# ClipForge AI

**Local-first AI video intelligence and automatic clipping for Windows.**

ClipForge AI turns long-form recordings into short-form clips without uploading
your media anywhere. Analyze a podcast, lecture, tutorial or gameplay recording,
review explainable highlight suggestions, edit on an integrated timeline, add
subtitles, and export for vertical or landscape platforms.

> **Status: early alpha.** Milestone 1 (desktop shell, SQLite project system and
> Python IPC foundation) is implemented and verified on Windows 11. Media import,
> AI analysis, the editor and export are the next milestones. The app never
> displays mock results; unfinished features are not exposed as buttons.

## Why ClipForge

- **Fully local.** No account, no cloud API, no telemetry. AI models run on your
  machine and are downloaded only when you ask.
- **CPU-first.** Works on ordinary laptops and desktops without an NVIDIA GPU.
  CUDA is optional acceleration, never a requirement.
- **Explainable highlights.** Weighted scoring over transcript, audio and visual
  signals, with a written reason per candidate — no random scores.
- **Non-destructive editing.** Source files are never modified. Clips reference
  source timestamps; exports are new files.
- **One installer.** The release bundles the app, AI engine, FFmpeg and SQLite.
  Users install nothing else.

## Architecture

```mermaid
flowchart TD
  UI[React + TypeScript] -->|Tauri commands/events| Rust[Rust native core]
  Rust --> DB[(SQLite)]
  Rust -->|JSONL stdin/stdout| Py[Bundled Python AI engine]
  Rust -->|argv only| FF[FFmpeg / FFprobe]
  Py --> Models[Local AI models]
```

Details and trade-offs: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Development

Prerequisites: Windows 10/11 x64, Node 24+, Rust 1.98 MSVC, VS 2022 C++ build
tools, Python 3.11+ (3.12 recommended for the full AI stack).

```powershell
npm run setup   # installs desktop deps and creates the Python venv
npm run dev     # launches Vite + Tauri
npm run check   # typecheck, lint, Rust tests, Python tests
```

No system `PATH` changes and no environment variables are required. The dev
scripts locate the toolchains. See [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).

## Repository layout

```
apps/desktop/           Tauri 2 + React 19 + TypeScript
  src/                  dashboard, design system, API client
  src-tauri/            Rust core, SQLite, process supervisor
services/ai-engine/     Python engine (JSONL protocol, AI pipeline)
docs/                   architecture, privacy, security, dependencies
scripts/                dev / setup / build automation
PROJECT_STATUS.md       milestone tracking and known issues
```

## Privacy and security

No media leaves your machine. See [`docs/PRIVACY.md`](docs/PRIVACY.md) and
[`docs/SECURITY.md`](docs/SECURITY.md).

## Licensing

Source: MIT. FFmpeg, AI models and fonts are separate components with their own
licenses; the release plan and audit are in [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).

## Roadmap

Milestone tracking lives in [`PROJECT_STATUS.md`](PROJECT_STATUS.md). The
intended 0.1.0 scope is: create a project, import a video, transcribe and
analyze it locally, review highlights, trim a clip, add subtitles and export a
finished vertical video.
