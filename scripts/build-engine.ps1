#requires -Version 5.1
<#
.SYNOPSIS
    Build the frozen Python engine sidecar with PyInstaller.

.DESCRIPTION
    Produces services/ai-engine/dist/clipforge-engine/clipforge-engine.exe, the
    one-folder bundle Tauri ships as a sidecar in release builds. Development
    does not need this; `npm run dev` runs the engine from source.

    PyInstaller is a development-only tool. The frozen engine is our MIT code
    plus its bundled Python runtime; third-party notices are handled during
    release packaging (Milestone 9).
#>
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$engineDir = Join-Path $root "services\ai-engine"
$python = Join-Path $engineDir ".venv\Scripts\python.exe"

if (-not (Test-Path $python)) {
    throw "The engine virtual environment is missing. Run 'npm run setup' first."
}

Push-Location $engineDir
try {
    Write-Host "Freezing the AI engine with PyInstaller..." -ForegroundColor Cyan
    # faster-whisper loads its Silero VAD model from package data at runtime.
    # Without --collect-data the frozen engine fails every transcription with
    # ONNXRuntimeError NO_SUCHFILE (silero_vad*.onnx). onnxruntime is imported
    # lazily by faster-whisper, so it must be a hidden import as well.
    # llama_cpp loads its own DLLs from llama_cpp/lib at import time; without
    # --collect-all the frozen ranker dies with FileNotFoundError on that folder.
    & $python -m PyInstaller --noconfirm --clean --onedir --name clipforge-engine `
        --paths src --distpath dist --workpath build --specpath build `
        --collect-data faster_whisper `
        --collect-data cv2 `
        --hidden-import onnxruntime `
        --collect-all llama_cpp `
        packaging\engine_entry.py
    if ($LASTEXITCODE -ne 0) {
        throw "PyInstaller failed with exit code $LASTEXITCODE."
    }
}
finally {
    Pop-Location
}

$exe = Join-Path $engineDir "dist\clipforge-engine\clipforge-engine.exe"
if (-not (Test-Path $exe)) {
    throw "PyInstaller reported success but $exe is missing."
}

# The VAD model is data, not code: a bundle that silently omits it starts fine
# and only fails when a user runs transcription. Fail the build instead.
$vadAsset = Get-ChildItem -Path (Join-Path $engineDir "dist\clipforge-engine") -Recurse -File -Filter "silero_vad*.onnx" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $vadAsset) {
    throw "The frozen engine is missing faster-whisper's Silero VAD model (silero_vad*.onnx). Transcription would fail at runtime."
}

# llama_cpp loads these DLLs from its lib folder; a bundle without them starts
# fine and only fails when ranking runs.
$llamaDll = Get-ChildItem -Path (Join-Path $engineDir "dist\clipforge-engine") -Recurse -File -Filter "llama*.dll" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $llamaDll) {
    throw "The frozen engine is missing llama.cpp's native libraries (llama*.dll). Ranking would fail at runtime."
}

Write-Host ""
Write-Host "Engine sidecar built: $exe" -ForegroundColor Green
Write-Host "Silero VAD asset bundled: $($vadAsset.FullName)" -ForegroundColor Green
Write-Host "llama.cpp native library bundled: $($llamaDll.FullName)" -ForegroundColor Green
Write-Host "Release packaging must copy the whole dist\clipforge-engine folder." -ForegroundColor DarkGray
