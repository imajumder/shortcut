#requires -Version 5.1
<#
.SYNOPSIS
    Run the AI engine test suite inside its virtual environment.
#>
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$engineDir = Join-Path $root "services\ai-engine"
$venvPython = Join-Path $engineDir ".venv\Scripts\python.exe"

if (-not (Test-Path $venvPython)) {
    throw "The AI engine virtual environment is missing. Run 'npm run setup' first."
}

$env:PYTHONPATH = Join-Path $engineDir "src"

Push-Location $engineDir
try {
    & $venvPython -m pytest
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
finally {
    Pop-Location
}
