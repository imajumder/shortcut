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
    & $python -m PyInstaller --noconfirm --clean --onedir --name clipforge-engine `
        --paths src --distpath dist --workpath build --specpath build `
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

Write-Host ""
Write-Host "Engine sidecar built: $exe" -ForegroundColor Green
Write-Host "Release packaging must copy the whole dist\clipforge-engine folder." -ForegroundColor DarkGray
