#requires -Version 5.1
<#
.SYNOPSIS
    Download and verify the pinned LGPL FFmpeg/FFprobe build.

.DESCRIPTION
    ClipForge uses an LGPL-only FFmpeg build. H.264 encoding is provided by
    Windows Media Foundation (h264_mf), so the GPL libx264 encoder is not needed
    or permitted. The archive URL, release tag and SHA-256 are pinned; a changed
    upstream asset fails verification instead of being trusted.

    Development-only: release packaging (Milestone 9) bundles these binaries
    into the installer. Nothing here modifies PATH or the registry.
#>
param(
    [switch]$Force
)

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$toolsDir = Join-Path $root "services\media-tools"
$downloadDir = Join-Path $toolsDir "downloads"
$targetDir = Join-Path $toolsDir "ffmpeg"

# Pinned BtbN FFmpeg-Builds release (stable 8.1 branch, static LGPL build).
$releaseTag = "autobuild-2026-12-04-12-45"
$assetName = "ffmpeg-n8.1.4-3-gdda796fddf-win64-lgpl-8.1.zip"
$sha256 = "c4b0c8d8e1b90861be009c3596c9b6f14299ba4cf99c643e3198e5def5d4c1bb"
$url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/$releaseTag/$assetName"

$ffmpegExe = Join-Path $targetDir "bin\ffmpeg.exe"
$ffprobeExe = Join-Path $targetDir "bin\ffprobe.exe"
$present = (Test-Path $ffmpegExe) -and (Test-Path $ffprobeExe)

if (-not $present -or $Force) {
    New-Item -ItemType Directory -Force -Path $downloadDir | Out-Null
    $archivePath = Join-Path $downloadDir $assetName

    if (-not (Test-Path $archivePath) -or $Force) {
        Write-Host "Downloading FFmpeg 8.1 LGPL..." -ForegroundColor Cyan
        & curl.exe --fail --location --retry 3 --retry-delay 2 --silent --show-error `
            --output $archivePath $url
        if ($LASTEXITCODE -ne 0) {
            Remove-Item $archivePath -ErrorAction SilentlyContinue
            throw "FFmpeg download failed with exit code $LASTEXITCODE."
        }
    }

    Write-Host "Verifying SHA-256..." -ForegroundColor Cyan
    $actual = (Get-FileHash -Path $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $sha256) {
        Remove-Item $archivePath -ErrorAction SilentlyContinue
        throw "FFmpeg archive checksum mismatch.`nExpected: $sha256`nActual:   $actual`nThe download was deleted. Do not bypass this check."
    }

    $staging = Join-Path $toolsDir "ffmpeg-staging"
    if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
    New-Item -ItemType Directory -Force -Path $staging | Out-Null

    Write-Host "Extracting..." -ForegroundColor Cyan
    Expand-Archive -Path $archivePath -DestinationPath $staging -Force

    $extracted = Get-ChildItem $staging -Directory | Where-Object {
        Test-Path (Join-Path $_.FullName "bin\ffmpeg.exe")
    } | Select-Object -First 1

    if (-not $extracted) {
        Remove-Item -Recurse -Force $staging
        throw "The archive did not contain bin\ffmpeg.exe."
    }

    if (Test-Path $targetDir) { Remove-Item -Recurse -Force $targetDir }
    Move-Item -Path $extracted.FullName -Destination $targetDir
    Remove-Item -Recurse -Force $staging
}
else {
    Write-Host "FFmpeg already present; re-verifying..." -ForegroundColor DarkGray
}

if (-not (Test-Path $ffmpegExe) -or -not (Test-Path $ffprobeExe)) {
    throw "FFmpeg is missing ffmpeg.exe or ffprobe.exe."
}

# Verify the build really is LGPL and that Windows Media Foundation H.264 is
# available. Both facts matter for licensing and for our export plan.
$configuration = (& $ffmpegExe -hide_banner -buildconf 2>&1) -join "`n"
if ($configuration -match "--enable-gpl") {
    throw "Verification failed: this FFmpeg build enables GPL components."
}
if ($configuration -match "--enable-libx264") {
    throw "Verification failed: this FFmpeg build enables libx264 (GPL)."
}

$encoders = (& $ffmpegExe -hide_banner -encoders 2>&1) -join "`n"
$hasMediaFoundation = $encoders -match "\bh264_mf\b"

$versionLine = (& $ffmpegExe -hide_banner -version 2>&1 | Select-Object -First 1)

Write-Host ""
Write-Host "FFmpeg installed: $targetDir" -ForegroundColor Green
Write-Host "  $versionLine"
Write-Host "  LGPL build verified (no --enable-gpl, no --enable-libx264)."
if ($hasMediaFoundation) {
    Write-Host "  h264_mf encoder available (Windows Media Foundation)." -ForegroundColor Green
} else {
    Write-Warning "h264_mf was not listed. Export will report the available encoders instead of assuming H.264."
}

Write-Host ""
Write-Host "Rust finds these tools automatically in development." -ForegroundColor DarkGray
