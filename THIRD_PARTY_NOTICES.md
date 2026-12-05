# Third-party notices

ClipForge AI source is MIT licensed (see `LICENSE`). It includes or is
distributed with the components below. This file is a summary for the
repository; the release build must also ship the full license texts.

## Runtime application

| Component | License | Notes |
| --- | --- | --- |
| Tauri and its Rust crates | MIT / Apache-2.0 | Compiled into `clipforge.exe` |
| React, React DOM | MIT | Bundled in the frontend |
| Zustand | MIT | Bundled in the frontend |
| lucide-react (icons) | ISC | Bundled SVG icons |
| rusqlite / SQLite | MIT / public domain | SQLite is compiled in via `rusqlite` |
| serde, serde_json, uuid, chrono, thiserror, dirs, sysinfo, log | MIT / Apache-2.0 | Rust dependencies |
| ureq, sha2 | MIT / Apache-2.0 | Rust dependencies |
| tokio | MIT | Rust dependency |

## Media and AI engine

| Component | License | Notes |
| --- | --- | --- |
| FFmpeg / FFprobe | LGPL-2.1-or-later | Pinned BtbN LGPL build; no GPL components. License and source offer must ship with the installer. |
| Python runtime (frozen) | PSF-2.0 | Bundled by PyInstaller |
| PyInstaller bootloader | GPL-2.0 with bootloader exception | Only the exception-covered bootloader is distributed |
| pydantic | MIT | Python engine |
| faster-whisper | MIT | Python engine |
| llama-cpp-python | MIT | Python engine (local LLM runtime) |
| CTranslate2 | MIT | Python engine |
| onnxruntime | MIT | Python engine |
| PySceneDetect | BSD-3-Clause | Python engine |
| OpenCV (`opencv-python-headless`) | Apache-2.0 | Python engine |
| NumPy | BSD-3-Clause | Python engine |

## Models (not bundled)

Model weights are downloaded by the user and are not part of the installer.

| Model | Source | License |
| --- | --- | --- |
| Whisper `tiny` (faster-whisper conversion) | Systran/faster-whisper-tiny | MIT |
| Qwen2.5-1.5B-Instruct (GGUF Q4_K_M) | Qwen/Qwen2.5-1.5B-Instruct-GGUF | Apache-2.0 |

## Development-only tools

Node.js, the Rust toolchain, Python, NSIS and pytest are used to build or test
the project and are not redistributed as part of the application.

## Before a release

`docs/RELEASE.md` lists the checks required before publishing, including
collecting the full license texts and verifying that no GPL FFmpeg build is
bundled.
