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
| FFmpeg | LGPL build | Required from Milestone 2 onward |

Rust and Python may be installed but not on `PATH`. The scripts in `scripts/`
resolve them explicitly. This repository does **not** modify your system `PATH`.

## First run

```powershell
npm install
npm run setup        # creates services/ai-engine/.venv and installs engine deps
npm run dev          # starts Vite + Tauri in development mode
```

`npm run setup` also installs the frontend workspace when needed. If Python is
not discoverable, set `CLIPFORGE_PYTHON` to the interpreter path for the session:

```powershell
$env:CLIPFORGE_PYTHON = "C:\Path\To\python.exe"
```

## Useful commands

| Command | Purpose |
| --- | --- |
| `npm run dev` | Desktop app with hot reload |
| `npm run typecheck` | TypeScript strict check |
| `npm run lint` | ESLint |
| `npm run test:rust` | Rust unit tests (DB, paths, protocol) |
| `npm run test:python` | Pytest for the AI engine |
| `npm run check` | Typecheck + lint + Rust + Python tests |
| `npm run build` | Production frontend bundle |
| `npm run tauri build` | Windows installer (after M9 packaging work) |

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

## Repository layout

See `docs/ARCHITECTURE.md` and the root tree. Only directories with real
functionality are created; no empty scaffolding.

## Style

- TypeScript `strict`; no `any` at API boundaries.
- Rust: `cargo fmt`, `thiserror` for errors, no `unwrap()` in commands.
- Python: type hints, small modules, structured logging to stderr.
- No dead buttons, mock scores or fabricated progress in any milestone.
