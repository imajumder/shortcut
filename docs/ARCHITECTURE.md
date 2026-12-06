# Shortcut — Architecture

Status: Milestones 1–10 implemented. This document describes the decisions that
are implemented today and the ones deliberately deferred, so future changes have
a fixed reference.

## 1. Product boundary

Shortcut is a **local-first Windows desktop application**. The mandatory
path is: install → create project → import local video → analyze on CPU →
review highlights → edit → export. No account, cloud API, telemetry, or
environment variable is required on a user machine.

The first release targets Windows 10/11 x64. The architecture keeps the AI
engine OS-neutral so macOS/Linux ports remain possible, but only Windows is
supported and tested for 1.0.

## 2. Component model

```
┌─────────────────────────────────────────────────────────────┐
│ Tauri window                                                │
│ React + TypeScript (Vite build, bundled static assets)      │
└───────────────────────────┬─────────────────────────────────┘
                            │ Tauri commands / events
┌───────────────────────────▼─────────────────────────────────┐
│ Rust native core (compiled into the .exe)                   │
│  · lifecycle & window          · SQLite (rusqlite, bundled)│
│  · project/file management     · background job manager     │
│  · path validation             · Python supervisor          │
│  · FFmpeg invocation (M2+)     · structured logging         │
└───────────────┬──────────────────────────────┬──────────────┘
                │ JSON Lines over stdin/stdout │ controlled argv
┌───────────────▼──────────────┐   ┌───────────▼──────────────┐
│ Python AI engine (sidecar)   │   │ FFmpeg / FFprobe binaries│
│  · transcription / VAD       │   │  trim, crop, subtitles,  │
│  · scene + audio analysis    │   │  encode, mux              │
│  · highlight scoring         │   └──────────────────────────┘
│  · render planning (M8)      │
└──────────────────────────────┘
```

Modular monolith. No local HTTP server, no database server, no message broker.
The Rust core owns the UI-facing API and persistence; the Python engine is a
replaceable compute process.

### Why this split

- React has the mature timeline/editor ecosystem.
- Rust gives a small native installer, safe process/file handling and SQLite.
- Python has the best CPU inference ecosystem (faster-whisper, PySceneDetect,
  librosa). It runs as a supervised child process so a model crash cannot take
  down the UI or corrupt a project.
- FFmpeg stays a separate executable, never a library loaded into the app.

## 3. IPC protocol (implemented)

**Transport:** child process stdin/stdout, UTF-8 JSON Lines (one JSON object per
line). stderr is diagnostics only. No TCP socket is opened.

**Envelope version:** `"protocol": "clipforge.ipc/1"`.

Request:

```json
{"protocol":"clipforge.ipc/1","type":"request","id":"<uuid>","method":"ping","params":{}}
```

Success response:

```json
{"protocol":"clipforge.ipc/1","type":"response","id":"<uuid>","ok":true,"result":{...}}
```

Error response:

```json
{"protocol":"clipforge.ipc/1","type":"response","id":"<uuid>","ok":false,
 "error":{"code":"METHOD_NOT_FOUND","message":"...", "details":null}}
```

Unsolicited event (job lifecycle and progress):

```json
{"protocol":"clipforge.ipc/1","type":"event","event":"job.progress",
 "job_id":"<uuid>","data":{"progress":0.42,"stage":"hashing"}}
```

Rules:

- Request IDs are UUID v4 and are echoed exactly.
- Unknown fields are rejected by the Python validator (forward-compat is
  handled by bumping the protocol version, not by silent acceptance).
- stdout is reserved for one JSON object per line; any stray print corrupts the
  protocol and is treated as a bug.
- The Rust supervisor restarts the engine on the next request after a crash,
  emits `backend://status`, and fails in-flight requests with a clear error.
- Job IDs are persisted in SQLite before work begins. The Rust job manager
  persists `job.started`/`job.progress`/terminal events before notifying the UI,
  and marks jobs left running by a crash as failed on the next launch.
- Jobs run on a worker thread so the main loop can still process `job.cancel`;
  cancellation is cooperative between units of work.

## 4. Rust core

### Modules

| Module | Responsibility |
| --- | --- |
| `commands/` | Narrow Tauri command surface; validates input, delegates |
| `database/` | Connection, migrations, typed project/media/job queries |
| `media/` | Tool discovery, FFprobe parsing, thumbnails, import/removal |
| `jobs/` | Job dispatch, event persistence, cancellation, crash recovery |
| `database/scenes.rs` | Scene rows and per-run thumbnail reference swapping |
| `database/highlights.rs` | Explainable highlight candidates with score JSON |
| `database/clips.rs` | Non-destructive clips, segments and edit validation |
| `database/subtitles.rs` | Per-clip caption rows |
| `captions/` | Transcript-to-clip cue mapping, SRT format/validation |
| `models/` | Pinned model manifest, verified downloads, install state |
| `pipelines/` | Event-driven auto pipeline with persisted runs |
| `render/` | FFmpeg clip rendering, progress parsing, cancellation |
| `process/` | Python lifecycle, JSONL encoder/decoder, pending requests |
| `filesystem/` | Atomic writes, filename sanitisation, project tree |
| `capabilities.rs` | CPU/RAM/disk/GPU probe (sysinfo + DXGI) |
| `state.rs` | Shared app state (`AppPaths`, DB, backend and job handles) |
| `error.rs` | One serialisable error type for every command |

### Path and security rules

- Imported paths are canonicalised and must exist and be regular files.
- Project directories are always resolved from the database, never accepted
  from the frontend as arbitrary paths.
- Generated names are sanitised (`[A-Za-z0-9._ -]`, reserved Windows names
  rejected, length capped) and de-duplicated with numeric suffixes.
- FFmpeg is invoked with `Command::arg(...)` argument vectors only. No shell
  strings, no `cmd /c`. Every probe/thumbnail call has a hard timeout and drained
  stdout/stderr pipes.
- Tauri capabilities are allow-listed per window. The frontend cannot read
  arbitrary files; it receives data through commands.
- Playback uses Tauri's asset protocol. The runtime scope is populated only with
  absolute paths read from the media database (and existing thumbnail files), so
  the renderer cannot turn a crafted URL into arbitrary file access.
- Transcripts and model output are untrusted input and are schema-validated
  before being stored or rendered.

### Persistence

SQLite lives at `%LOCALAPPDATA%\ClipForgeAI\database\clipforge.db` (overridable
with `CLIPFORGE_DATA_DIR` for tests). `PRAGMA user_version` drives forward-only
migrations. WAL mode, foreign keys on, busy timeout 5 s.

Large files never enter SQLite. Project rows store the project directory and
media rows store absolute source paths plus metadata. The project tree holds:

```
<ProjectsRoot>/<Project Name>/
  project.json          # atomic, human-readable manifest
  media/thumbnails/     # generated JPEG thumbnails (safe to delete/regenerate)
  analysis/{transcripts,scenes,highlights,metadata}/
  clips/{thumbnails,previews}/
  exports/
  backups/
```

Source media is referenced in place; it is never copied or modified. Removing a
media row deletes only the row and its generated thumbnail. Schema v2 enforces a
case-insensitive unique source path per project.

`project.json` is written atomically (temp file + `fsync` + rename) and is a
recovery fallback if the central database is lost.

## 5. Python AI engine

Package layout (`services/ai-engine/src/clipforge`):

```
main.py         protocol loop, stdout frame writer, shutdown
api/router.py   request dispatch (method registry)
core/           logging, capability probe
protocol/       envelope models + validation
jobs/           worker pool, progress events, cancellation
  fingerprint.py    streamed SHA-256 + container detection
  transcription.py  faster-whisper adapter
  scenes.py         PySceneDetect cuts + frame sampling
  highlights.py     segmentation + explainable scoring
  ranking.py        optional local LLM re-ranking
```

Model files are managed by the Rust core (`models/`), which owns the pinned
manifest, checksum-verified downloads and the install marker; the engine only
receives an absolute path to a model that is already installed.

Model selection (Settings → Models) is stored as two settings, `model.speech`
and `model.ranker`, plus `model.use_gpu`. The speech choice is a catalog id;
the ranker choice is either a catalog id (a locally installed GGUF) or
`ollama:<name>` for a model served by a local Ollama instance. Ranking is best
effort: if the chosen backend is missing, highlights keep the heuristic order
and the pipeline logs a warning instead of failing.

`hardware.rs` probes the CPU, RAM and GPU once per process and scores each
catalog model against the requirements published in the manifest (RAM,
threads, VRAM). The score drives the per-model fit badge and the GPU warning;
nothing is guessed from a vendor name. GPU transcription is requested only when
the user enabled it *and* a CUDA GPU was actually detected; otherwise the engine
receives `device: "cpu"`.

Highlight detection no longer requires a transcript. Without one it builds
windows from scene boundaries or a fixed 30 s grid over `durationMs` and scores
them on audio energy, marking speech, wording and visual signals as missing
rather than inventing values.

Rules:

- Every model adapter implements a common interface and is optional at import
  time; missing packages produce a capability report, not a startup crash.
- CPU paths are mandatory. CUDA is used only when the installed runtime and
  available VRAM pass an explicit check.
- The engine never downloads models implicitly. Model installation is an
  explicit, checksum-verified UI action (M9).
- Scoring is deterministic and explainable; semantic model output is used for
  interpretation only, never for timestamp math.

## 6. Frontend

- React 19 + TypeScript strict, Vite, no UI framework lock-in.
- Small custom design system (CSS variables, accessible primitives).
- `services/api.ts` is the only module that calls `invoke`; screens never talk
  to Tauri directly.
- Zustand stores UI state; durable state lives in SQLite.
- Project cards open a real workspace: media list, metadata, local playback and
  removal. A single command performs import so the busy state matches the work.
- Every command has loading, error and success states. No fake progress bars.

## 7. Packaging strategy

| Piece | Mechanism |
| --- | --- |
| Shell + Rust | compiled `clipforge.exe` |
| React | Vite static bundle inside the app |
| Python engine | PyInstaller one-folder build, shipped as a Tauri **sidecar** |
| FFmpeg/FFprobe | vendored binaries in the installer resources |
| SQLite | `rusqlite` with `bundled` (no DLL dependency) |
| Models | downloaded post-install to `%LOCALAPPDATA%`, checksum verified |
| Installer | Tauri NSIS, per-user install, no admin required |

Models are never committed or bundled in the small installer. The model manager
writes to a user-writable data directory so upgrades/uninstall preserve them.

`CLIPFORGE_PYTHON` / `CLIPFORGE_AI_ENGINE_DIR` are **development-only**
overrides. Release builds resolve the sidecar next to the executable and fail
with an actionable error if it is missing.

## 8. Decisions and trade-offs

1. **Sidecar over embedded Python:** embedding CPython in Rust is fragile with
   native ML wheels. A supervised process is simpler, crash-isolated, and
   PyInstaller is a proven path. Cost: ~100–200 ms startup and a second process.
2. **rusqlite over tauri-plugin-sql:** all durable writes stay in one audited
   Rust layer; migrations and transactions are explicit.
3. **JSONL over gRPC/HTTP:** no port, no auth surface, trivial to debug, works
   offline. Cost: manual backpressure/cancellation, added in M3.
4. **Own scoring engine over an LLM:** reproducible, explainable, CPU-friendly,
   no gigabytes of LLM weights or cloud dependency. Semantic embeddings augment
   it; they do not replace the weighted formula.
5. **FFmpeg executable over linked libs:** licensing isolation, simpler builds,
   process-level cancellation. Cost: must ship and validate binary provenance.
6. **CPU-first:** the target machine class (including the development machine)
   has no NVIDIA GPU. Every required feature has a CPU implementation; CUDA is
   an optional acceleration profile.
7. **No GPL FFmpeg features by default:** see `DEPENDENCIES.md`. Default builds
   avoid `libx264`; H.264 encoding uses Windows Media Foundation (`h264_mf`) or
   an LGPL-safe encoder. A GPL build can be offered as an opt-in download with
   source availability if quality requires it.

## 9. Open technical risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Python 3.14 lacks wheels for ML stack | Dev machine cannot run M4+ | Verification on 3.14 passed for the M4 stack; the release still builds on 3.12 |
| PyInstaller + faster-whisper/ctranslate2 bundling | Installer bloat, missing DLLs | Build a spike in M3, test on a clean VM, prefer one-folder mode |
| CPU-only transcription speed | Poor UX on long videos | Model size selection, VAD-trimmed audio, caching, honest ETA from measured throughput |
| FFmpeg licensing | Distribution/legal | LGPL build, no GPL filters by default, third-party notices + source offer |
| Model redistribution | Legal | Download-only model manager; checksum + license shown per model |
| WebView2 availability | App won't render | Tauri bootstrapper/installer handles WebView2; detect and explain |
| 13.6 GB RAM target machine | OOM with medium models | Sequential model execution, memory guard, tiny/base defaults |
| Long paths / non-ASCII paths | Render failures | Canonical paths, UTF-8 everywhere, quote-free argv, test fixtures |
| GPU detection on AMD/Intel | Misleading capabilities | Report adapters honestly; only enable CUDA when runtime probe passes |

## 10. Milestone gates

Milestone 1 is complete only when: the app launches from a clean `npm run dev`,
the dashboard loads, a project is created on disk + in SQLite, it survives a
restart, the Python engine answers `ping`, and Rust/Python unit tests pass.

Milestone 2 is complete only when: a real video imports with FFprobe metadata and
a generated thumbnail, duplicate imports are rejected, playback works through the
allow-listed asset protocol, removal leaves the source untouched, and the app
survives a restart with the media record intact.

Milestone 3 is complete only when: a real engine job reports persisted progress,
can be cancelled mid-run without a fabricated final state, survives a restart,
and an interrupted job is recovered as failed.

Later milestones may not build on unstable media/timestamp foundations
(Milestone 2 must land before the editor work in Milestone 7).
