# Changelog

All notable changes are documented here. Format follows Keep a Changelog;
versions follow Semantic Versioning.

## [Unreleased]

### Added

- **Undo/redo** in the clip editor (buttons and Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z),
  with one history step per gesture.
- **Keyboard shortcuts**: Ctrl+N (new project), Ctrl+1..4 (Home, Projects,
  Automate, Settings), Ctrl+S (save the clip), Esc (close), listed in a
  Shortcuts dialog from the sidebar.
- **Job queue tab** in the workspace: every queued or running job for the
  project with a real percentage, stage and a cancel button, plus the recent
  history.
- **Update checker** in Settings → Updates: asks GitHub for the latest release
  only when clicked, compares versions and offers the release page.
- **Subject-aware scenes**: scene detection now samples several frames per
  scene, records the subject's horizontal position and confidence, labels the
  scene (subject / action / static) and uses the best frame as its thumbnail.
  Each scene also gets a three-frame filmstrip image, shown in its preview.
- **Continuous focus crop**: the reframe job stores the smoothed subject path
  per sample, and a smart export follows it with a piecewise-linear FFmpeg crop
  expression instead of one fixed center.
- **Scene merge and split**: join two scenes into one or split a scene at the
  player position (or its middle) directly from the scene card.
- **Project deletion is resilient**: the library entry is removed first, the
  folder is retried and then permanently deleted if the Recycle Bin refuses,
  and the result is reported instead of failing the whole action.

- **Text-based editing**: in the clip editor, transcript segments overlapping the clip can be selected and cut out of it; a cut in the middle splits a segment, with piece validation.
- **Word-level styled captions**: the speech model now stores real word timings, and exports can burn them as ASS with `bold-pop` or `karaoke` presets (the editable SRT stays the source of truth).
- **Smart vertical reframe**: an engine job samples frames per clip segment, tracks the largest face with OpenCV, and stores a subject center; exports with the `smart` crop mode follow the speaker, falling back to the frame center when no face is found.
- **Waveform timeline** in the clip editor: peaks read from the extracted audio with draggable segment edges.
- **Highlight feedback**: thumbs up/down on a highlight tunes the signal weights of the next detection run for that project, with the adjusted weights shown in the panel.
- **Automate page** (replaces Link Socials): a background watch folder that
  processes new videos through the pipeline, immediately or at any number of
  scheduled times, delivers finished clips to a local folder or uploads them to
  YouTube, and keeps everything grayed out until "Run in background" is on.
  Background mode lives in the tray and closing the window hides it there.
  YouTube uses the user's own OAuth client; Instagram is a documented
  placeholder.
- Project deletion from the project card, with the project folder optionally
  moved to the Windows Recycle Bin.
- Clip preview overlay that plays a clip's source segments in order.
- Scene preview overlay in the project workspace: clicking a scene thumbnail
  plays that source range in a translucent modal, with no clip render needed.
- Per-scene and per-highlight checkboxes with a select-all toggle (selected by
  default) and a "Create clips from selected" action.
- Link Socials page in the sidebar (empty placeholder).
- Library totals on the Projects page and a Files/Duration/Size summary at the
  bottom of the workspace media column.
- Uniform motion polish across cards, rows and nav items, disabled when the
  system asks for reduced motion.
- The splash screen crossfades into the main UI instead of being swapped out in
  one frame; the window opens maximized.
- The model catalog is loaded during the boot sequence so Settings → Models
  renders instantly.
- The sidebar logo opens https://github.com/imajumder/shortcut.
- Custom window chrome: the native title bar is gone and a slim in-app bar
  provides dragging, minimize, maximize/restore and close without overlaying
  any content.
- Playable preview proxies for media the embedded player cannot decode (HEVC,
  MKV, WMV...): a remux when the codecs are player-safe, otherwise a 720p
  H.264/AAC transcode stored beside the project and used only for playback.
- Wider import list (MXF, VOB, MKA, AIFF, AC-3, E-AC-3, DTS, 3G2, ASF, RM,
  APE, WV and more), still validated by FFprobe.

### Fixed

- Scene sampling and reframe share one subject detector that works with
  OpenCV 5 (which dropped the Haar cascade API) by falling back to a
  visual-activity estimate when no face detector exists.
- Exporting with the new default `blur` crop failed: the pinned FFmpeg build has
  no `boxblur` filter. The background now uses the available `gblur`, verified
  by rendering a real file.
- Opening a project could show a blank screen: the per-media selection reset
  compared `undefined` with `null` and re-rendered forever.
- Startup no longer spawns a visible PowerShell console for the hardware probe
  (GPU memory comes from DXGI; nvidia-smi runs windowless when needed), removing
  the brief freeze and the flashing terminal.
- Scrollbars are hidden and the main view no longer jumps upward when switching
  screens while scrolled: each view starts at the top with no overscroll chaining
  (the rubber-band bounce is disabled everywhere).
- The frozen engine omitted llama.cpp's native libraries, so LLM ranking died on
  import and could leave a pipeline stuck at "Ranking". The engine now bundles
  them (the build fails if `llama*.dll` is missing), `_prepare` tolerates a
  broken native lib, and the pipeline has a no-progress watchdog that stops a
  hung stage instead of waiting forever.
- Scene preview sought nowhere when metadata was already cached; it now seeks
  from `onLoadedMetadata` and handles already-loaded media.
- The default WebView2 context menu no longer appears on right click outside
  text fields.
- The project workspace stacks every analysis panel into one long page; the
  player and metadata stay visible and the panels are now tabs.
- The UI now uses the logo's purple as its accent, a grouped sidebar (Workspace /
  Automation / System), a bottom status bar and Overview stat cards.
- Videos without speech no longer stop the workflow: the empty transcript is
  kept, LLM ranking is skipped, and draft clips fall back to the strongest
  scenes (or evenly spaced windows) instead of failing the run.
- Burned captions are small and sit at the bottom: plain SRT is laid out by
  libass on a 384x288 canvas, so the old FontSize=42 rendered at ~280 px on a
  1080p video. The style and the word-level ASS presets were rescaled.
- New `fit` and `blur` crop modes keep the entire frame; `blur` (whole frame
  over a blurred fill) is now the default, so landscape recordings are no
  longer cut down to a narrow slice for vertical exports.
- Clip length is configurable in Settings (shortest/longest, in seconds). The
  scene job merges short scenes and splits long ones to respect it, and the
  highlight windowing uses the same limits.

- Packaged transcription failed with `ONNXRuntimeError NO_SUCHFILE` for
  faster-whisper's Silero VAD asset. The engine build now collects
  faster-whisper data, adds `onnxruntime` as a hidden import and fails the build
  if the VAD model is missing; the job also retries without VAD instead of
  failing when the asset is unavailable.
- Header-to-content spacing and settings card symmetry (uniform gap, padding
  and width across the settings pane).

- Milestone 1 foundation: Tauri 2 + React 19 + TypeScript shell.
- Milestone 2 media engine: pinned, checksum-verified LGPL FFmpeg/FFprobe;
  real FFprobe metadata, JPEG thumbnails, project media library and playback.
- Milestone 3 job engine: concurrent Python job runner with progress and
  cooperative cancellation, persisted job records, crash recovery, a real
  SHA-256/container fingerprint job, and a PyInstaller sidecar build.
- Milestone 4 audio + transcription: FFmpeg audio extraction, local
  faster-whisper transcription, timestamped segments stored in SQLite, and a
  click-to-seek transcript panel.
- Milestone 5 visual intelligence: PySceneDetect cut detection, sampled scene
  frames, persisted scenes and a click-to-seek scene strip.
- Milestone 6 highlight intelligence: explainable weighted scoring over speech,
  audio, wording and scene-cut signals with per-signal breakdowns and reasons.
- Milestone 7 editing engine: non-destructive multi-segment clips with validated
  fields, aspect ratio/crop settings, and a clip editor UI.
- Milestone 8 rendering: real FFmpeg export of multi-segment clips with
  aspect-ratio crop, live progress, cancellation and persisted export records.
- Milestone 9 packaging: checksum-verified model manager, bundled engine and
  FFmpeg resources, NSIS installer build script.
- Auto captions: SRT cues generated from the transcript on the clip timeline,
  editable and validated, burned into exports with libass.
- Milestone 10 release assets: CI and tagged-release workflows, third-party
  notices and a release checklist.
- LLM-assisted highlight ranking: a local Qwen2.5-1.5B-Instruct GGUF re-ranks
  the heuristic shortlist and writes clip titles/summaries, toggleable in
  Settings, with the heuristic explanation preserved.
- One-click auto pipeline: import-triggered or manual runs that chain analysis,
  ranking, captioned clip creation and optional export, with configurable
  automation settings and crash recovery.
- Rust core with SQLite project database, atomic `project.json`, project tree.
- Supervised Python AI engine over versioned JSONL IPC (`clipforge.ipc/1`).
- Dashboard, project workspace, project creation/listing, system capability and
  privacy screens.
- CPU/RAM/disk/GPU capability probe and backend health check.
- Rust and Python unit tests for migrations, path safety, protocol validation,
  file-database persistence, metadata parsing and real FFmpeg media import.
- `npm run check` aggregate verification and Cargo-locating `scripts/test-rust.ps1`.
- Architecture, dependency/licensing audit, privacy and security docs.

### Changed

- Database schema v2 adds `media_files.thumbnail_path` and rejects duplicate
  source paths per project (case-insensitive).
- Media playback uses Tauri's asset protocol with explicit allow-listing of
  database-derived source and thumbnail paths; the renderer cannot request
  arbitrary files.
- Import is a single blocking worker command with a hard FFprobe/FFmpeg timeout;
  the UI shows a real busy state and never a fake progress percentage.
- Database schema v3 adds `analysis_jobs.result_json`; job state transitions are
  guarded so late engine events cannot change a terminal job.
- Engine events are persisted by the Rust job manager before the UI is notified;
  Tauri-incompatible dotted event names are forwarded as `job/*`.
- Product rename to **Shortcut** (window, sidebar, installer, docs); bundle
  identifier, data directory and sidecar names are unchanged so existing
  installs and projects keep working.
- Flat, neutral dark UI: the gradient hero and stat cards were replaced by a
  System check card on Overview, and the engine chip was removed.
- Model chooser in Settings → Models: five Whisper speech models and four GGUF
  rankers, plus any model served by a local Ollama server, each with a
  hardware fit score and requirement-based warning.
- Hardware scoring and an honest Use GPU switch: CUDA is only requested when a
  CUDA device was detected, otherwise the app explains why it stays on CPU.
- Run everything: one button starts the full analysis, ranking and clip
  pipeline from the project workspace, with the blocking reason spelled out.

### Fixed

- Create-project dialog lost focus to the close button on every keystroke.
- Highlight detection failed without a transcript; it now falls back to scene
  spans or a 30 s grid and renormalises the available signals.
- Transcription errors were opaque; the device is chosen explicitly and the
  missing-model message names the model to install.
- `python -m clipforge.main` exited without serving because the module lacked an
  entry-point guard. Covered by a subprocess test of the exact command the Rust
  supervisor launches.
- Database schema check now refuses to open a database created by a newer
  Shortcut version instead of silently running against an unknown schema.
- Window opened larger than a 150% 1920x1200 desktop; launch now clamps it to
  the monitor work area and recentres.
- Model fit scores were all 100 on a CPU-only machine; size now costs points
  when there is no CUDA GPU, so large models read as "will be slow".

### Verified

- Window launch, Python handshake, real Tauri command round-trip for project
  creation, restart persistence and clean process shutdown on Windows 11.
- Real media import through the webview: a 20-second H.264/AAC MP4 produced
  1280×720 at 30 fps with a 20 000 ms duration, a real JPEG thumbnail, playback
  through `asset.localhost` (`readyState` 4) and persistence across a restart.
- Duplicate imports are rejected as conflicts; removing media deletes only the
  reference and generated thumbnail and leaves the source file untouched.
- Job engine on a 1 GiB file: cancellation at 3.2% stayed cancelled, a completed
  scan matched an independently computed SHA-256 and byte count, jobs survived a
  restart, and a force-killed scan was recovered as failed on the next launch.
- The frozen engine executable answered `ping` and `shutdown` over a real pipe.
- Real transcription of synthesized speech through the app: language `en`, two
  ordered timestamped segments and text matching the spoken content, with
  cancellation sticking and the transcript surviving a restart.
- Real scene detection on a 16 s video with four distinct segments: 4 ordered
  scenes with 4 sampled JPEG frames, rendered in the scene strip, and clicking a
  scene moved the player.
- Real highlight detection on a 24 s speech video: refused without a transcript,
  then 2 ranked candidates with all four signals, weights summing to 1,
  component points matching each confidence, and written reasons.
- Real clip editing through the UI: a clip grew from 1 to 2 segments (0:05 →
  0:15), persisted, then was deleted through the modal with the project count
  returning to 0. Invalid ranges and out-of-bounds segments were rejected.
- Real export through the app: a two-segment clip rendered to a 1080×1920
  H.264/AAC MP4 of exactly 12 s with increasing progress; a second export was
  cancelled mid-render and left no output file.
- Model download/cancel/install/remove through the Settings UI, with SHA-256
  verification before activation.
- Auto captions: transcript-derived SRT cues, rejection of malformed SRT, a
  captioned export, and the Auto caption button in the clip editor.
- LLM ranking: automatic chaining after highlight detection, an AI title and
  summary at 85% confidence with the heuristic reason kept, no extra ranking
  when the toggle is off, and the Settings toggle plus AI badge in the UI.
- Auto pipeline on a real import: a run started automatically and chained
  transcription, scenes, highlights, LLM ranking, captioned clip creation and
  export with the configured aspect ratio/crop, finishing with all stages done.

### Known limitations

- Media import, playback, jobs, transcription, scene detection, highlight
  scoring, clip editing, rendering, captions, packaging and release automation
  are implemented (Milestones 2–10). No public release has been published yet.
- Captions come from the transcript; without one, auto caption is unavailable.
- Export requires an FFmpeg build with `h264_mf`; machines without it get an
  explicit refusal.
- There is one fixed export preset (H.264/AAC MP4, 8 Mbps, 1080p class).
- Model downloads have no resume support.
- Highlight scoring is deterministic heuristics over real signals, and the LLM
  re-rank is advisory; there is no embedding-based relevance yet. LLM output is
  only as good as a 1.5B model, and it runs on CPU (about 12 s for a shortlist).
- Scene thumbnails are capped at 200 per run and are approximate midpoint frames.
- Only the Whisper `tiny` model is wired and there is no in-app model download
  yet; without a locally installed model the Transcribe button is disabled with
  an explanation.
- Jobs run one at a time, so a long transcription delays queued jobs.
- The frozen engine is built but not yet bundled into the installer; FFmpeg is
  likewise downloaded for development only.
- No installer yet (Milestone 9).
- Python ML dependencies are installed for local transcription; models are
  data-only downloads and no model weights are committed or bundled.
