# ClipForge AI engine

The local compute process behind ClipForge AI. It speaks a versioned JSON Lines
protocol over stdin/stdout; stderr is diagnostics only.

Current milestone: foundation. Implemented methods:

- `ping` — engine and environment health, including which optional AI packages
  are installed.
- `capabilities` — capability report.
- `shutdown` — graceful exit.

Media analysis, transcription, scene detection and highlight scoring arrive in
later milestones. This package never fabricates analysis results.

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
