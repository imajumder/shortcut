# Shortcut

**Local-first AI video intelligence and automatic clipping for Windows.**

Shortcut turns long-form recordings into short-form clips without uploading
your media anywhere. Analyze a podcast, lecture, tutorial or gameplay recording,
review explainable highlight suggestions, edit on an integrated timeline, add
subtitles, and export for vertical or landscape platforms.

> **Status: early alpha.** All ten milestones are implemented and verified on
> Windows 11: the desktop shell and project system, local media handling, the
> job engine, transcription, scene detection, explainable highlight scoring,
> non-destructive editing, captions, MP4 rendering, LLM-assisted ranking, the
> one-click auto pipeline, packaging and release automation. The app never
> displays mock results; unfinished features are not exposed as buttons.

## Why Shortcut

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
- **One click.** **Run everything** in a project transcribes, detects scenes,
  scores and ranks highlights and drafts clips in a single pass, with the
  blocking requirement named up front instead of failing mid-run.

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
tools, Python 3.11+ (3.12 recommended for the release build). Models are
downloaded from **Settings → Models** into `%LOCALAPPDATA%\ClipForgeAI\models`:
five Whisper speech models and four ranking models, plus any model already served
by a local Ollama instance. Each row shows its size, memory needs and a hardware
fit score for the current machine.

```powershell
npm run setup         # deps, Python venv and the pinned LGPL FFmpeg build
npm run dev           # launches Vite + Tauri
npm run check         # typecheck, lint, Rust tests, Python tests
npm run build:engine  # freezes the Python engine sidecar with PyInstaller
npm run build:release # full NSIS installer (engine + FFmpeg bundled)
```

`npm run setup` downloads FFmpeg from a pinned URL and verifies its SHA-256 and
LGPL configuration. Use `npm run setup:ffmpeg` to fetch it separately, or
`scripts/setup-dev.ps1 -SkipMediaTools` to skip the download. FFmpeg binaries
are git-ignored and never committed. No system `PATH` changes and no environment
variables are required; the dev scripts locate the toolchains. See
[`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).

## Repository layout

```
apps/desktop/           Tauri 2 + React 19 + TypeScript
  src/                  dashboard, project workspace, design system, API client
  src-tauri/            Rust core, SQLite, media engine, process supervisor
services/ai-engine/     Python engine (JSONL protocol, AI pipeline)
services/media-tools/   Downloaded FFmpeg/FFprobe (git-ignored)
docs/                   architecture, privacy, security, dependencies
scripts/                dev / setup / FFmpeg fetch / build automation
PROJECT_STATUS.md       milestone tracking and known issues
```

## Privacy and security

No media leaves your machine. See [`docs/PRIVACY.md`](docs/PRIVACY.md) and
[`docs/SECURITY.md`](docs/SECURITY.md).

## Licensing

Source: MIT. FFmpeg, AI models and fonts are separate components with their own
licenses; the release plan and audit are in [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).

## Roadmap

Milestone tracking lives in [`PROJECT_STATUS.md`](PROJECT_STATUS.md). Release
steps are in [`docs/RELEASE.md`](docs/RELEASE.md). The intended 0.1.0 scope is:
create a project, import a video, transcribe and analyze it locally, review
highlights, trim a clip, add captions and export a finished vertical video.
