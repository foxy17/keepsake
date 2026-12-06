<#
.SYNOPSIS
    Installs libheif and libde265 (DLLs) with vcpkg, for building Keepsake on Windows.

.DESCRIPTION
    The `heic` cargo feature links libheif dynamically. On MSVC the libheif-sys build script
    finds it through vcpkg (VCPKG_ROOT, triplet x64-windows, VCPKGRS_DYNAMIC=1 from
    .cargo/config.toml). This script:

    1. Clones vcpkg at a pinned release tag into -Root (unless it is already a vcpkg root)
       and bootstraps it.
    2. Installs "libheif[core]:x64-windows". libde265 (the HEVC decoder) is a fixed
       dependency of the port (libde265.dll, used by heif.dll). The port's default features include
       `hevc` (x265, GPL), so the feature list is always given explicitly.
    3. Checks that heif.dll and libde265.dll exist and that nothing named like x265, x264 or
       aom was installed.
    4. Sets VCPKG_ROOT for later shells (user environment variable, or $GITHUB_ENV in CI).

    Never run `cargo vcpkg build`: libheif-sys's vcpkg metadata asks for x265 and x264.

.EXAMPLE
    pwsh scripts/setup-libheif.ps1
#>
[CmdletBinding()]
param(
    [string]$Root = $(if ($env:VCPKG_ROOT) { $env:VCPKG_ROOT } else { Join-Path $env:LOCALAPPDATA 'keepsake\vcpkg' }),
    [string]$Tag = '2026.10.16'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-Native {
    param([string]$Name, [scriptblock]$Command)
    Write-Host "==> $Name" -ForegroundColor Cyan
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "$Name failed (exit code $LASTEXITCODE)." }
}

$Root = [System.IO.Path]::GetFullPath($Root)

if (-not (Test-Path (Join-Path $Root '.vcpkg-root'))) {
    if ((Test-Path $Root) -and (Get-ChildItem -Force $Root | Select-Object -First 1)) {
        throw "$Root exists, is not empty and is not a vcpkg root. Pass -Root with another folder."
    }
    Invoke-Native "git clone vcpkg $Tag" { git clone --depth 1 --branch $Tag https://github.com/microsoft/vcpkg $Root }
} else {
    # An existing root is used as it is; say so when it is not at the pinned tag.
    $current = git -C $Root describe --tags --exact-match 2>$null
    if ($LASTEXITCODE -ne 0 -or -not $current) { $current = $null }
    $global:LASTEXITCODE = 0
    if ($current -ne $Tag) {
        $found = if ($current) { "tag $current" } else { 'no release tag' }
        Write-Warning "$Root is at $found, not $Tag. The libheif version may differ from the tested one."
    }
}

$vcpkg = Join-Path $Root 'vcpkg.exe'
if (-not (Test-Path $vcpkg)) {
    Invoke-Native 'bootstrap vcpkg' { & (Join-Path $Root 'bootstrap-vcpkg.bat') -disableMetrics }
}

# Classic mode: the vcpkg crate (0.2.15) only looks in <VCPKG_ROOT>\installed\<triplet>.
Invoke-Native 'vcpkg install libheif[core]:x64-windows' {
    & $vcpkg install 'libheif[core]:x64-windows' --clean-after-build --classic
}

$bin = Join-Path $Root 'installed\x64-windows\bin'
foreach ($dll in 'heif.dll', 'libde265.dll') {
    if (-not (Test-Path (Join-Path $bin $dll))) { throw "$dll is missing from $bin." }
}
$gpl = Get-ChildItem -Recurse -File $bin | Where-Object { $_.Name -match 'x265|x264|aom' }
if ($gpl) {
    throw "Unexpected encoder libraries in ${bin}: $($gpl.Name -join ', '). Remove them (vcpkg remove) before building."
}
Get-ChildItem $bin -Filter *.dll | ForEach-Object { Write-Host ("    {0,-20} {1,10:N0} bytes" -f $_.Name, $_.Length) }

if ($env:GITHUB_ENV) {
    Add-Content -Path $env:GITHUB_ENV -Value "VCPKG_ROOT=$Root"
} elseif (-not [Environment]::GetEnvironmentVariable('VCPKG_ROOT', 'User')) {
    [Environment]::SetEnvironmentVariable('VCPKG_ROOT', $Root, 'User')
    Write-Host "Set VCPKG_ROOT=$Root for your user. Open a new shell before building."
}
$env:VCPKG_ROOT = $Root
Write-Host "libheif is ready in $Root" -ForegroundColor Green
