# Shortcut AI engine

The local compute process behind Shortcut. It speaks a versioned JSON Lines
protocol over stdin/stdout; stderr is diagnostics only.

Implemented methods:

- `ping` — engine and environment health, including which optional AI packages
  are installed.
- `capabilities` — capability report.
- `job.start` / `job.cancel` — background analysis work with progress events
  and cooperative cancellation.
- `shutdown` — graceful exit.

Implemented job types (`clipforge/jobs`):

- `media_fingerprint` — streamed SHA-256 and container detection.
- `transcribe` — faster-whisper on CPU with timestamped segments.
- `detect_scenes` — PySceneDetect cuts plus sampled preview frames.
- `detect_highlights` — explainable weighted scoring over the transcript,
  audio, wording and scene-cut signals.
- `rank_highlights` — optional local LLM re-ranking of the heuristic shortlist.

This package never fabricates analysis results.

## Development

```powershell
python -m venv .venv
.venv\Scripts\python -m pip install -e ".[dev]"
.venv\Scripts\python -m pytest
```

Run the engine manually (stdout carries protocol frames):

```powershell
$env:PYTHONPATH = "$PWD/src"
'{"protocol":"clipforge.ipc/1","type":"request","id":"1","method":"ping","params":{}}' | python -m clipforge.main
```
