# Security policy

## Reporting a vulnerability

Open a private security advisory on GitHub rather than a public issue. Include
the version, Windows build, reproduction steps and any relevant log excerpt.

## Threat model

ClipForge processes untrusted media files and untrusted text (transcripts,
embedded metadata, model output). It runs with the privileges of the logged-in
user; it does not require administrator rights.

Controls in place or planned:

- File inputs are canonicalised, type-checked and size-checked; paths from the
  frontend are never trusted as project locations.
- Generated filenames are sanitised against traversal and Windows reserved
  names.
- FFmpeg is called with argument vectors, never via a shell. User text is passed
  through `--`-safe argument positions and never concatenated into a command.
- The Python sidecar communicates over stdin/stdout only. No listening socket.
- Every IPC frame is schema-validated; stdout noise fails closed.
- Tauri capabilities are allow-listed; the renderer has no shell or arbitrary
  filesystem plugin access.
- Media playback uses Tauri's asset protocol with a runtime scope populated only
  from database-derived paths; no renderer-supplied path is allow-listed.
- Job types are allow-listed in Rust; the renderer cannot ask the engine to run
  an arbitrary handler, and job paths come from the media database.
- Transcripts and model output are rendered as text, never as HTML.
- Downloads (models) require HTTPS, pinned checksums and atomic activation.
- No auto-execution of project files or downloaded content.
- Project writes are atomic with backups; original media is opened read-only.

## Out of scope (for now)

- Multi-user or remote-access scenarios.
- Malicious local administrators.
- Vulnerabilities in third-party AI model weights themselves (reported upstream);
  we still treat malformed model output as untrusted input.

## Dependency hygiene

Before release: `cargo deny`, `npm audit --omit=dev`, `pip-audit`, and a manual
review of newly added native binaries. See `DEPENDENCIES.md`.
