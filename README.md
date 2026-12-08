**Local AI video intelligence and automatic clipping for Windows.**

Shortcut turns long-form recordings into short-form clips without uploading
your media anywhere. Analyze a podcast, lecture, tutorial or gameplay recording,
review explainable highlight suggestions, edit on an integrated timeline, add
subtitles, and export for vertical or landscape platforms.

<img width="955" height="541" alt="image" src="https://github.com/user-attachments/assets/72da8f03-95cb-4b24-94f3-7bf3a99e030e" />

**Status: early alpha.** 

- **Fully local.** No account, no cloud API, no telemetry. AI models run on your
  machine and are downloaded only when you ask.

  <img width="959" height="546" alt="image" src="https://github.com/user-attachments/assets/2572e052-704c-475e-a4c0-5f1ad599f5ff" />

- **CPU-first.** Works on ordinary laptops and desktops without an NVIDIA GPU.
  CUDA is optional acceleration, never a requirement.
- **Explainable highlights.** Weighted scoring over transcript, audio and visual
  signals, with a written reason per candidate — no random scores.

  <img width="472" height="437" alt="image" src="https://github.com/user-attachments/assets/af20e6f2-1514-4d66-8c15-c0d9b8316406" />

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

## Development

Prerequisites: Windows 10/11 x64, Node 24+, Rust 1.98 MSVC, VS 2022 C++ build
tools, Python 3.11+ (3.12 recommended for the release build). Models are
downloaded from **Settings → Models** into `%LOCALAPPDATA%\ClipForgeAI\models`:
five Whisper speech models and four ranking models, plus any model already served
by a local Ollama instance. Each row shows its size, memory needs and a hardware
fit score for the current machine.

<img width="784" height="520" alt="image" src="https://github.com/user-attachments/assets/9f8cacdc-d55d-4a75-913e-35b29a10f4b2" />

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

## Privacy and security

No media leaves your machine. See [`docs/PRIVACY.md`](docs/PRIVACY.md) and
[`docs/SECURITY.md`](docs/SECURITY.md).

## Licensing

Source: MIT. FFmpeg, AI models and fonts are separate components with their own
licenses; the release plan and audit are in [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).
