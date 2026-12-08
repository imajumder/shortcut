# Shortcut

**Turn long recordings into short clips. Entirely on your own PC.**

Shortcut is a local-first AI video clipping app for Windows. Drop in a podcast,
lecture, tutorial or gameplay recording, let it find the interesting moments,
trim them into clips, add captions, and export ready-to-post videos - without
your footage ever leaving your computer.

No account. No subscription. No upload. No "free tier" that quietly stops being
free.

<img width="959" height="546" alt="Shortcut overview" src="https://github.com/user-attachments/assets/2572e052-704c-475e-a4c0-5f1ad599f5ff" />

---

## Why local matters

Most video tools work the same way: you upload your file to someone else's
server, their GPUs process it, and you download the result. It's convenient, but
it means your video - your voice, your face, your client's confidential meeting,
your unreleased content - is sitting on a machine you don't control.

Shortcut takes the other path:

- **Your media never leaves your machine.** Files are opened read-only from
  where they already live. Nothing is copied to a server, because there is no
  server.
- **No account, no sign-in, no API key.** There is nothing to leak, because
  there is nothing to sign into.
- **No telemetry.** The app doesn't phone home, count your clicks or send crash
  reports behind your back.
- **It works offline.** Once a model is downloaded, you can unplug the internet
  and keep working. Planes, basements, secure networks - it doesn't care.
- **You keep the output.** Exports are ordinary MP4 files, captions are standard
  SRT, projects are folders on your disk. Nothing is locked in a cloud library
  that can disappear.

And the independence that comes with it:

- No company can raise the price, change the terms, shut down the service or
  ban your account and take your workflow with it.
- No outage can stop you mid-edit.
- The AI models are downloaded once and stay on your disk. You choose which ones
  to install, and you can delete them whenever you want.

The honest caveats: Shortcut uses the internet for exactly two things - when
*you* ask it to download an AI model, and if *you* connect YouTube to upload
finished clips. Everything else is local. See [docs/PRIVACY.md](docs/PRIVACY.md)
for the full story.

---

## What it can do

- **Import anything common** - MP4, MOV, MKV, WebM, AVI, MXF and most audio
  formats, with real metadata and thumbnails read locally by FFprobe.
- **Transcribe speech** with Whisper models running on your CPU (CUDA is
  optional acceleration, never a requirement).
- **Detect scenes** and sample a frame from each one, so you can jump around a
  long recording.
- **Find highlights with explainable scoring** - speech pace, audio energy,
  wording and scene changes, each with a written reason. No magic numbers.
- **Re-rank with a local LLM** (optional) that rewrites the best candidates'
  titles and summaries - without ever overwriting the heuristic reasoning.
- **Edit clips non-destructively** - clips are ranges of the source, so nothing
  is ever cut out of your original file.
- **Text-edit clips**: cut speech straight out of a clip from its transcript.
- **Auto-caption** clips from the transcript, editable as plain SRT, with
  styled word-level presets burned into the export.
- **Export MP4** (H.264/AAC) in vertical or landscape ratios, with live progress
  and cancellation.
- **Run everything in one click** - transcribe, detect scenes, score, rank,
  create captioned clips and export in a single pass.
- **Automate it** - watch a folder, process new videos immediately or at set
  times, deliver clips to a local folder or YouTube, and let it run in the
  system tray while you do something else.

## Install

1. Grab the latest installer from
   [Releases](https://github.com/imajumder/shortcut/releases): `Shortcut-Setup-x64.exe`.
2. Run it. It installs for your user - no administrator rights needed.
3. Launch Shortcut and create your first project.

Requirements: Windows 10/11 (64-bit), the WebView2 runtime (already on Windows
11), and a reasonably modern CPU. A GPU is nice, not required.

## Getting started

1. **Create a project** - it gets its own folder for analysis data and exports.
2. **Import a video** - the original stays exactly where it is.
3. **Install a speech model** in Settings → Models (Whisper `tiny` is a good
   start on a laptop).
4. **Press Run everything** - or run each step yourself: Transcribe, Detect
   scenes, Find highlights.
5. **Review the highlights**, create clips, tweak them in the editor, add
   captions.
6. **Export** - your MP4 lands in the project's `exports` folder.

## How it works

```mermaid
flowchart TD
  UI[React + TypeScript] -->|Tauri commands/events| Rust[Rust native core]
  Rust --> DB[(SQLite)]
  Rust -->|JSONL stdin/stdout| Py[Bundled Python AI engine]
  Rust -->|argv only| FF[FFmpeg / FFprobe]
  Py --> Models[Local AI models]
```

Three local pieces: a React interface, a Rust core that owns the files, the
database and the processes, and a Python AI engine that does the machine
learning. They talk over a private pipe - not a web server, not a port, not the
cloud. FFmpeg handles the media, and every one of them runs on your PC.

Built with Tauri 2, React 19, TypeScript, Rust, SQLite, Python (faster-whisper,
PySceneDetect, llama.cpp) and an LGPL FFmpeg build.

## Project status

Early alpha, currently **0.2.x**. Everything described above is implemented and
exercised on Windows 11, but expect rough edges - and please report them. Known
limitations are tracked in [PROJECT_STATUS.md](PROJECT_STATUS.md).

## Development

Want to build it yourself? You'll need Node 24+, Rust 1.98 (MSVC), the VS 2022
C++ build tools and Python 3.11+.

<img width="784" height="520" alt="Model selection" src="https://github.com/user-attachments/assets/9f8cacdc-d55d-4a75-913e-35b29a10f4b2" />

```powershell
npm run setup         # deps, Python venv and the pinned LGPL FFmpeg build
npm run dev           # Vite + Tauri in development mode
npm run check         # typecheck, lint, Rust tests, Python tests
npm run build:release # full NSIS installer
```

More detail in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Privacy and security

Your media stays on your computer. Read [docs/PRIVACY.md](docs/PRIVACY.md) and
[docs/SECURITY.md](docs/SECURITY.md) - they're short, and they spell out exactly
what the app does and doesn't do.

## License

Source code: MIT. FFmpeg, the AI models and fonts are separate components with
their own licenses - see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

---

*If a tool ever asks you to upload your video to "improve the service", remember
that's the opposite of what Shortcut does.*
