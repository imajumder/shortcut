#requires -Version 5.1
<#
.SYNOPSIS
    Build the Windows installer end to end.

.DESCRIPTION
    1. Downloads and verifies the pinned LGPL FFmpeg build.
    2. Freezes the Python AI engine with PyInstaller.
    3. Runs the Tauri release build, which bundles the frontend, the engine
       sidecar and FFmpeg as resources and produces an NSIS installer.
    4. Copies the installer to Shortcut-Setup-x64.exe.

    Release builds compile out the development tool resolution and look for
    the engine and FFmpeg in the Tauri resource directory.

    This is a long build (release Rust profile with LTO). It requires network
    access for the FFmpeg download, PyInstaller/NPM packages and Tauri's NSIS
    tooling if they are not cached.
#>
param(
    [switch]$SkipMediaTools,
    [switch]$SkipEngine
)

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$desktopDir = Join-Path $root "apps\desktop"
$tauriDir = Join-Path $desktopDir "src-tauri"
$engineDist = Join-Path $root "services\ai-engine\dist\clipforge-engine"
$ffmpegDir = Join-Path $root "services\media-tools\ffmpeg"

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust (cargo) was not found. Install the MSVC Rust toolchain first."
}

if (-not $SkipMediaTools) {
    & (Join-Path $PSScriptRoot "fetch-ffmpeg.ps1")
    if ($LASTEXITCODE -ne 0) { throw "FFmpeg setup failed." }
}
if (-not (Test-Path (Join-Path $ffmpegDir "bin\ffmpeg.exe"))) {
    throw "FFmpeg is missing. Run without -SkipMediaTools or run 'npm run setup:ffmpeg'."
}

if (-not $SkipEngine) {
    & (Join-Path $PSScriptRoot "build-engine.ps1")
    if ($LASTEXITCODE -ne 0) { throw "Engine build failed." }
}
if (-not (Test-Path (Join-Path $engineDist "clipforge-engine.exe"))) {
    throw "The frozen engine is missing. Run 'npm run build:engine' first."
}

Write-Host "Building the Tauri release bundle (this takes several minutes)..." -ForegroundColor Cyan
Push-Location $desktopDir
try {
    npm run tauri -- build
    if ($LASTEXITCODE -ne 0) { throw "The Tauri release build failed." }
}
finally {
    Pop-Location
}

$nsisDir = Join-Path $tauriDir "target\release\bundle\nsis"
$final = Join-Path $nsisDir "Shortcut-Setup-x64.exe"

$installer = Get-ChildItem $nsisDir -Filter "Shortcut_*-setup.exe" -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1

if (-not $installer) {
    throw "The Tauri build finished but no NSIS installer was found in $nsisDir."
}

Copy-Item -Force $installer.FullName $final

# Drop the Tauri-named copy and any pre-rename ClipForge artifacts so the
# newest build can never be confused with a stale installer.
Get-ChildItem $nsisDir -Filter "*.exe" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -ne $final } |
    Remove-Item -Force -ErrorAction SilentlyContinue

$size = [math]::Round((Get-Item $final).Length / 1MB, 1)
Write-Host ""
Write-Host "Installer ready: $final ($size MB)" -ForegroundColor Green
