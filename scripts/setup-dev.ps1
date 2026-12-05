#requires -Version 5.1
<#
.SYNOPSIS
    One-time development setup for ClipForge AI.

.DESCRIPTION
    Installs desktop dependencies, creates the Python virtual environment and
    installs engine dependencies. Does not modify system PATH or registry.

    The pinned LGPL FFmpeg/FFprobe build is downloaded and checksum-verified by
    default. Pass -SkipMediaTools to skip it (media import will then report that
    FFmpeg is missing until `npm run setup:ffmpeg` is run).
#>
param(
    [switch]$SkipMediaTools
)
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$engineDir = Join-Path $root "services\ai-engine"
$desktopDir = Join-Path $root "apps\desktop"

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

if (-not (Get-Command node -ErrorAction SilentlyContinue)) {
    throw "Node.js 20+ is required for development. Install it from https://nodejs.org/."
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust (MSVC toolchain) is required. See docs/DEVELOPMENT.md."
}

function Resolve-Python {
    if ($env:CLIPFORGE_PYTHON) {
        if (-not (Test-Path $env:CLIPFORGE_PYTHON)) {
            throw "CLIPFORGE_PYTHON points to a missing file: $env:CLIPFORGE_PYTHON"
        }
        return $env:CLIPFORGE_PYTHON
    }

    $command = Get-Command python -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }

    $windowsApps = Join-Path $env:LOCALAPPDATA "Microsoft\WindowsApps\python.exe"
    if (Test-Path $windowsApps) { return $windowsApps }

    throw "Python 3.11+ was not found. Install it or set CLIPFORGE_PYTHON."
}

$python = Resolve-Python
$version = & $python --version
Write-Host "Using $version at $python" -ForegroundColor DarkGray

Write-Host "Installing desktop dependencies..." -ForegroundColor Cyan
npm install --prefix $desktopDir
if ($LASTEXITCODE -ne 0) { throw "npm install failed." }

$venvPython = Join-Path $engineDir ".venv\Scripts\python.exe"
if (-not (Test-Path $venvPython)) {
    Write-Host "Creating the Python virtual environment..." -ForegroundColor Cyan
    & $python -m venv (Join-Path $engineDir ".venv")
    if ($LASTEXITCODE -ne 0) { throw "Could not create the Python virtual environment." }
}

Write-Host "Installing AI engine dependencies..." -ForegroundColor Cyan
Push-Location $engineDir
try {
    & $venvPython -m pip install --upgrade pip
    if ($LASTEXITCODE -ne 0) { throw "pip upgrade failed." }

    & $venvPython -m pip install -e ".[dev]"
    if ($LASTEXITCODE -ne 0) { throw "AI engine dependency installation failed." }
}
finally {
    Pop-Location
}

if ($SkipMediaTools) {
    Write-Warning "Skipping FFmpeg. Run 'npm run setup:ffmpeg' before importing media."
}
else {
    Write-Host "Fetching and verifying FFmpeg/FFprobe..." -ForegroundColor Cyan
    & (Join-Path $PSScriptRoot "fetch-ffmpeg.ps1")
    if ($LASTEXITCODE -ne 0) {
        throw "FFmpeg setup failed. Re-run 'npm run setup:ffmpeg' after checking your connection."
    }
}

Write-Host ""
Write-Host "Setup complete. Start the app with: npm run dev" -ForegroundColor Green
Write-Host "Check everything with:            npm run check" -ForegroundColor Green
