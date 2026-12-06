<#
.SYNOPSIS
    Builds PhotoFinder: the two web front ends, then the release `photofinder` binary.

.DESCRIPTION
    1. npm --prefix web ci           (clean install of the web dependencies)
    2. npm --prefix web run build    (writes web/guest/dist and web/admin/dist)
    3. cargo build --release -p photofinder
                                     (embeds both dist folders into the binary)
    4. copies heif.dll and libde265.dll (HEIC support) from the vcpkg install next to the exe,
       so target\release\photofinder.exe runs as is (the Playwright tests start it directly).

    The web build must come first: the binary embeds whatever is in the dist folders when
    it is compiled. Output: target\release\photofinder.exe (or $env:CARGO_TARGET_DIR\release).

    HEIC support needs libheif from vcpkg: run scripts\setup-libheif.ps1 once (it sets
    VCPKG_ROOT).

.PARAMETER NoHeic
    Build without HEIC support (cargo --no-default-features): no libheif, no extra DLLs.

.EXAMPLE
    pwsh scripts/build.ps1

.EXAMPLE
    pwsh scripts/build.ps1 -NoHeic
#>
[CmdletBinding()]
param(
    [switch]$NoHeic
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'heic-dlls.ps1')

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
# Fail before the long build, not at link time.
if (-not $NoHeic) { Get-HeicInstalledDir | Out-Null }

function Invoke-Step {
    param([string]$Name, [scriptblock]$Command)
    Write-Host "==> $Name" -ForegroundColor Cyan
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$Name failed (exit code $LASTEXITCODE)."
    }
}

$cargoArgs = @('build', '--release', '--locked', '-p', 'photofinder')
if ($NoHeic) { $cargoArgs += '--no-default-features' }

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$release = Join-Path $targetDir 'release'

Push-Location $root
try {
    Invoke-Step 'npm --prefix web ci' { npm --prefix web ci }
    Invoke-Step 'npm --prefix web run build' { npm --prefix web run build }
    Invoke-Step "cargo $($cargoArgs -join ' ')" { cargo @cargoArgs }
}
finally {
    Pop-Location
}

if ($NoHeic) {
    # Left over from an earlier HEIC build: package.ps1 ships every DLL in this folder.
    foreach ($name in $script:HeicDllNames) {
        Remove-Item -LiteralPath (Join-Path $release $name) -Force -ErrorAction SilentlyContinue
    }
}
else {
    Write-Host '==> Copying the HEIC DLLs' -ForegroundColor Cyan
    Copy-HeicDlls -Destination $release
}

Write-Host "Built $(Join-Path $release 'photofinder.exe')" -ForegroundColor Green
