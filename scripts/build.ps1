<#
.SYNOPSIS
    Builds PhotoFinder: the two web front ends, then the release `photofinder` binary.

.DESCRIPTION
    1. npm --prefix web ci           (clean install of the web dependencies)
    2. npm --prefix web run build    (writes web/guest/dist and web/admin/dist)
    3. cargo build --release -p photofinder
                                     (embeds both dist folders into the binary)

    The web build must come first: the binary embeds whatever is in the dist folders when
    it is compiled. Output: target\release\photofinder.exe (or $env:CARGO_TARGET_DIR\release).

.EXAMPLE
    pwsh scripts/build.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot

# A shell opened before Rust was installed may not have cargo on PATH yet.
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue) -and (Test-Path $cargoBin)) {
    $env:Path = "$cargoBin;$env:Path"
}
foreach ($tool in 'npm', 'cargo') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "'$tool' was not found on PATH. Install Node.js 20.19+ (or 22) and Rust (rustup), then try again."
    }
}

function Invoke-Step {
    param([string]$Name, [scriptblock]$Command)
    Write-Host "==> $Name" -ForegroundColor Cyan
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$Name failed (exit code $LASTEXITCODE)."
    }
}

Push-Location $root
try {
    Invoke-Step 'npm --prefix web ci' { npm --prefix web ci }
    Invoke-Step 'npm --prefix web run build' { npm --prefix web run build }
    Invoke-Step 'cargo build --release -p photofinder' { cargo build --release --locked -p photofinder }
}
finally {
    Pop-Location
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
Write-Host "Built $(Join-Path $targetDir 'release\photofinder.exe')" -ForegroundColor Green
