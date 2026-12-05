#requires -Version 5.1
<#
.SYNOPSIS
    Start ClipForge AI in development mode.

.DESCRIPTION
    Resolves the Rust and Python toolchains without modifying the machine PATH,
    then launches Tauri (which starts Vite). The Python override variables are
    development-only; release builds use the bundled sidecar.
#>
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$engineDir = Join-Path $root "services\ai-engine"
$desktopDir = Join-Path $root "apps\desktop"

# Rust is often installed without being on PATH in this environment.
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

function Resolve-Python {
    if ($env:CLIPFORGE_PYTHON) {
        if (-not (Test-Path $env:CLIPFORGE_PYTHON)) {
            throw "CLIPFORGE_PYTHON points to a missing file: $env:CLIPFORGE_PYTHON"
        }
        return $env:CLIPFORGE_PYTHON
    }

    $venvPython = Join-Path $engineDir ".venv\Scripts\python.exe"
    if (Test-Path $venvPython) {
        return $venvPython
    }

    $command = Get-Command python -ErrorAction SilentlyContinue
    if ($command) {
        return $command.Source
    }

    $windowsApps = Join-Path $env:LOCALAPPDATA "Microsoft\WindowsApps\python.exe"
    if (Test-Path $windowsApps) {
        return $windowsApps
    }

    throw "Python was not found. Run 'npm run setup' or set CLIPFORGE_PYTHON."
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust (cargo) was not found. Install the MSVC Rust toolchain and retry."
}

$python = Resolve-Python
$env:CLIPFORGE_AI_ENGINE_DIR = $engineDir
$env:CLIPFORGE_PYTHON = $python

$ffmpegExe = Join-Path $root "services\media-tools\ffmpeg\bin\ffmpeg.exe"
if (-not $env:CLIPFORGE_FFMPEG_DIR -and -not (Test-Path $ffmpegExe)) {
    Write-Warning "FFmpeg is missing. Media import will fail until you run: npm run setup:ffmpeg"
}

if (-not (Test-Path (Join-Path $desktopDir "node_modules"))) {
    Write-Host "Installing desktop dependencies..." -ForegroundColor Cyan
    npm install --prefix $desktopDir
    if ($LASTEXITCODE -ne 0) { throw "npm install failed." }
}

Write-Host "Engine : $engineDir" -ForegroundColor DarkGray
Write-Host "Python : $python" -ForegroundColor DarkGray
Write-Host "Starting ClipForge AI..." -ForegroundColor Green

Push-Location $desktopDir
try {
    npm run tauri -- dev
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
finally {
    Pop-Location
}
