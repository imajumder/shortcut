# Dependency and licensing audit

Status: initial audit for Milestone 1. Re-run before every public release.
This is engineering guidance, not legal advice.

## 1. Project license

ClipForge AI source is **MIT**. MIT is compatible with all dependencies below
when they are aggregated as separate components. Copyleft components (FFmpeg
GPL builds, if ever used) must remain separable and their licenses/source offers
must be included. We intentionally avoid linking GPL libraries into the app.

## 2. Runtime components

| Component | Version (pinned at M1) | License | Distribution notes |
| --- | --- | --- | --- |
| Tauri | 2.x | MIT / Apache-2.0 | Rust crates compiled into app; notices required |
| React / React DOM | 19.3.x | MIT | Bundled JS |
| TypeScript | 5.9.x | Apache-2.0 | Build-time only |
| Vite | 7.3.x | MIT | Build-time only |
| Zustand | 5.1.x | MIT | Bundled JS |
| lucide-react | 1.x | ISC | Bundled SVG icons; ISC notice |
| rusqlite (`bundled`) | 0.43.x | MIT | SQLite itself is **public domain** |
| sysinfo | 0.40.x | MIT | Rust only |
| tokio | 1.x | MIT | Rust only |
| serde / serde_json | 1.x | MIT / Apache-2.0 | Rust only |
| uuid | 1.x | MIT / Apache-2.0 | Rust only |
| chrono | 0.4.x | MIT / Apache-2.0 | Rust only |
| thiserror | 2.x | MIT / Apache-2.0 | Rust only |
| dirs | 7.x | MIT / Apache-2.0 | Rust only |
| PyInstaller | 6.x | GPL-2.0 **with bootloader exception** | Bundling our MIT app is permitted; include license |
| pydantic | 2.x | MIT | Python |
| faster-whisper | 1.x | MIT | Python; model weights separate |
| llama-cpp-python | 0.3.x | MIT | Python; runs the GGUF ranking model on CPU |
| Qwen2.5-1.5B-Instruct GGUF | Q4_K_M | Apache-2.0 | Download-only model; license shown in the model manager |
| CTranslate2 | 4.x | MIT | Python; ships native libs |
| Silero VAD | 5.x | MIT | Model weights MIT as of audit date; verify release tag |
| PySceneDetect | 0.6.x | BSD-3-Clause | Python |
| OpenCV (`opencv-python-headless`) | 4.x | Apache-2.0 | Python; FFmpeg inside OpenCV is a separate build — avoid relying on it for rendering |
| librosa | 0.11.x | ISC | Python |
| sentence-transformers | 5.x | Apache-2.0 | Python; model licenses vary |
| PyAV | 14.x | BSD-3-Clause | Python; bundles FFmpeg libs — licensing of those libs must be checked |
| NumPy | 2.x | BSD-3-Clause | Python |
| soundfile | 0.13.x | BSD-3-Clause | Python |

## 3. FFmpeg — the critical decision

FFmpeg is **not MIT**. Builds are LGPL-2.1+ by default; enabling GPL components
(`libx264`, `libx265`, some filters) makes the whole binary GPL.

Plan for ClipForge 1.0:

- Ship an **LGPL** FFmpeg/FFprobe build (BtbN `win64-lgpl` or a self-built
  LGPL configuration).
- Do **not** enable `--enable-gpl`, `libx264`, `libx265` or GPL-only filters in
  the shipped binary.
- H.264 export uses `h264_mf` (Windows Media Foundation) where available, with
  VP9/AV1/MPEG-4 fallbacks; document the codec actually used per export.
- Ship `LICENSE`/`COPYING.LGPLv2.1`, the FFmpeg source offer/URL and our build
  configuration in `resources/licenses/ffmpeg/`.
- If user demand requires libx264, publish a **separate optional** GPL build
  with its own installer component, full corresponding-source offer, and a
  clear license notice. Never link it into the MIT application.

### Pinned development build (Milestone 2)

| Field | Value |
| --- | --- |
| Release | BtbN/FFmpeg-Builds `autobuild-2026-12-04-12-45` |
| Asset | `ffmpeg-n8.1.4-3-gdda796fddf-win64-lgpl-8.1.zip` |
| SHA-256 | `c4b0c8d8e1b90861be009c3596c9b6f14299ba4cf99c643e3198e5def5d4c1bb` |
| Size | 163.2 MB |
| URL | `https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-12-04-12-45/ffmpeg-n8.1.4-3-gdda796fddf-win64-lgpl-8.1.zip` |

`scripts/fetch-ffmpeg.ps1` downloads this archive, verifies the SHA-256 and
extracts it to `services/media-tools/ffmpeg/` (git-ignored). It then asserts that
`ffmpeg -buildconf` contains neither `--enable-gpl` nor `--enable-libx264`, and
records whether `h264_mf` is available. The verified binaries are
`ffmpeg n8.1.4-3-gdda796fddf-20261204`, built with GCC 16.2.0.

The binaries are resolved at runtime from `CLIPFORGE_FFMPEG_DIR` (override), the
development path `services/media-tools/ffmpeg/bin`, the executable directory, or
the bundled Tauri resource directory. Release packaging (M9) must copy the whole
`ffmpeg` folder into `resources/` and include the FFmpeg license files.

OpenCV note: `opencv-python` wheels bundle an FFmpeg build. Use OpenCV for
frame analysis only. All encoding/muxing goes through our audited FFmpeg binary.

## 4. AI models — download, don't bundle
Model weights are large and separately licensed. The installer does not contain
them. The model manager (M9) displays and stores a license + checksum per model.

| Model family | Source | License (verify per release) | Redistribution |
| --- | --- | --- | --- |
| Whisper (tiny/base/small/medium) | OpenAI / faster-whisper conversion | MIT (weights) | Download-only |
| Qwen2.5-1.5B-Instruct (GGUF) | Qwen | Apache-2.0 | Download-only; used for highlight re-ranking and titles |
| Silero VAD | snakers4/silero-vad | MIT | Download-only |
| all-MiniLM-L6-v2 | sentence-transformers | Apache-2.0 | Download-only |
| Optional future models | — | Must be audited | Only with explicit permission |

Rules:

- HTTPS only, pinned URL + SHA-256 per file.
- Verify after download and before activation.
- Support resume and atomic activation.
- Never execute downloaded code; weights are data only.
- Surface the license and source URL in the UI.

## 5. Fonts

Bundle only OFL/Apache fonts with their license files. Planned: Inter (OFL-1.1),
JetBrains Mono (OFL-1.1), plus a bold display face such as Archivo Black
(OFL-1.1). Do not ship system fonts. Subtitle burn-in must reference bundled
fonts by path so output is deterministic.

## 6. Build-time tools (not redistributed)

| Tool | License | Notes |
| --- | --- | --- |
| Node.js / npm | MIT | Build machine only |
| Rust toolchain | MIT / Apache-2.0 | Build machine only |
| Python | PSF-2.0 | Build machine only; runtime is packaged |
| NSIS | zlib/libpng | Installer generator; notice in installer |
| WiX (if MSI later) | MS-RL | Not planned for 1.0 |

## 7. Third-party notices checklist

Before publishing `v0.1.0`:

- [ ] `resources/licenses/` contains every runtime license text.
- [ ] FFmpeg license + configure line + source offer included.
- [ ] Python package licenses collected (`pip-licenses`).
- [ ] JS licenses collected (`license-checker`).
- [ ] Rust licenses collected (`cargo-about` or `cargo-deny`).
- [ ] Font OFL files included next to fonts.
- [ ] `THIRD_PARTY_NOTICES.md` generated and attached to the release.
- [ ] No GPL binary is linked into the MIT application.
- [ ] Model licenses shown in the in-app model manager.

## 8. Current gaps

- Python 3.14 is installed on the dev machine. PyInstaller 6.22.3 successfully
  froze and ran the engine there (verified with a real `ping`/`shutdown` pipe in
  Milestone 3), and the Milestone 4 ML stack (faster-whisper 1.2.1, CTranslate2
  4.9.2, onnxruntime, numpy 2.5.5) installs and transcribes there too. The engine
  still targets **Python 3.12** for the packaged release.
- faster-whisper 1.2.1 calls PyAV's container opener with a `metadata_errors`
  argument that PyAV 19 removed. ClipForge never uses that path: FFmpeg extracts
  the audio and faster-whisper receives a float32 array. If a future dependency
  needs faster-whisper's own file decoding, PyAV must be pinned below 19.
- FFmpeg is pinned and verified for development in `services/media-tools/ffmpeg`
  but is not yet copied into the Tauri resource bundle. Milestone 9 must ship the
  folder plus its license/source offer; the installer must fail the build if the
  binary reports GPL components.
- The frozen engine sidecar exists (`npm run build:engine`) but is not yet
  bundled by Tauri or the installer; the release resolver already looks for it
  beside the app executable or in resources.
- The H.264 path assumes Windows Media Foundation (`h264_mf`). It is present in
  the pinned build on this machine, but export code that consumes it does not
  exist until Milestone 8; no export preset is exposed yet.
- `lucide-react` 1.x is a new major; verify tree-shaking and icon names during
  Milestone 1 build.
