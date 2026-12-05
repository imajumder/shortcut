#requires -Version 5.1
<#
.SYNOPSIS
    Run the Rust test suite with the local Cargo toolchain.
#>
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot

# Rust is often installed without being on PATH in this environment.
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust (cargo) was not found. Install the MSVC Rust toolchain and retry."
}

Push-Location $root
try {
    cargo test --manifest-path "apps\desktop\src-tauri\Cargo.toml"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
finally {
    Pop-Location
}
