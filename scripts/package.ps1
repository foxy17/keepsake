<#
.SYNOPSIS
    Builds Keepsake and assembles the Windows download: dist\Keepsake-windows-x64\
    (plus dist\Keepsake-windows-x64.zip).

.DESCRIPTION
    Runs scripts\build.ps1, then copies into dist\Keepsake-windows-x64\:
      - Keepsake.exe (the web front ends are embedded in it)
      - heif.dll and libde265.dll (HEIC support, LGPL-3.0, shipped as separate DLLs so they
        can be replaced), from the vcpkg install made by scripts\setup-libheif.ps1. They are
        copied from vcpkg here as well as by build.ps1, so -SkipBuild works after a plain
        cargo build.
      - every *.dll the build placed next to it in target\release. Today that is
        DirectML.dll: ONNX Runtime is linked statically, but imports DirectML.dll, so the exe
        does not start without it. In target\release it is a symlink into the ort download
        cache; the real file is copied.
      - the Microsoft C++ runtime DLLs imported by any shipped binary (the exe, heif.dll and
        libde265.dll are all C++): MSVCP140*.dll, VCRUNTIME140*.dll, app-local from the
        Visual Studio redist folder, so the exe also starts on a PC that never installed the
        "Microsoft Visual C++ Redistributable". Windows 10/11 already include the universal
        CRT (api-ms-win-crt-*).
      - licenses\libheif.txt and licenses\libde265.txt (the vcpkg copyright files),
        THIRD-PARTY-NOTICES.md
    Then it checks that:
      - every DLL a shipped binary needs is either shipped or part of Windows,
      - no shipped file is named like x265, x264 or aom (GPL or unneeded codecs),
      - `Keepsake.exe formats`, run from the package folder with PATH set to System32
        only, exits 0 and prints "HEIC: yes" ("HEIC: no (not included ...)" with -NoHeic),
    and zips the folder.

.PARAMETER SkipBuild
    Package the existing build instead of running build.ps1 first.

.PARAMETER NoHeic
    Package a build without HEIC support (build.ps1 -NoHeic): no libheif DLLs or licences.

.EXAMPLE
    pwsh scripts/package.ps1
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$NoHeic
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'heic-dlls.ps1')
$name = 'Keepsake-windows-x64'
$dist = Join-Path $root 'dist'
$out = Join-Path $dist $name
$zip = Join-Path $dist "$name.zip"
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$release = Join-Path $targetDir 'release'

if (-not $SkipBuild) {
    & (Join-Path $PSScriptRoot 'build.ps1') -NoHeic:$NoHeic
}

$exe = Join-Path $release 'Keepsake.exe'
if (-not (Test-Path $exe)) {
    throw "$exe not found. Run scripts\build.ps1 first."
}

# Copies a file's contents; for a symlink, the target's contents (File.Copy follows links).
function Copy-RealFile {
    param([string]$Source, [string]$DestinationDir)
    $dest = Join-Path $DestinationDir (Split-Path -Leaf $Source)
    [System.IO.File]::Copy($Source, $dest, $true)
    $item = Get-Item -LiteralPath $dest
    if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
        throw "$dest is still a link, not a real file."
    }
    Write-Host "  $($item.Name) ($([math]::Round($item.Length / 1MB, 1)) MB)"
}

# Visual Studio's dumpbin (to list the DLLs a binary imports) and C++ runtime redist folder.
function Find-VisualStudio {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { throw "vswhere.exe not found: is Visual Studio (C++ tools) installed?" }
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vs) { throw 'Visual Studio with the C++ x64 tools was not found.' }
    $isVersion = '^\d+(\.\d+)+$'
    $dumpbin = Get-ChildItem (Join-Path $vs 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe') |
        Where-Object { $_.Directory.Parent.Parent.Parent.Name -match $isVersion } |
        Sort-Object { [version]$_.Directory.Parent.Parent.Parent.Name } -Descending | Select-Object -First 1
    # Newest redist: it must be at least as new as the toolset that linked the exe.
    $crt = Get-ChildItem (Join-Path $vs 'VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT') -Directory |
        Where-Object { $_.Parent.Parent.Name -match $isVersion } |
        Sort-Object { [version]$_.Parent.Parent.Name } -Descending | Select-Object -First 1
    if (-not $dumpbin) { throw "dumpbin.exe not found under $vs." }
    if (-not $crt) { throw "The C++ runtime redist folder (VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT) was not found under $vs." }
    [pscustomobject]@{ Dumpbin = $dumpbin.FullName; Crt = $crt.FullName }
}

function Get-ImportedDlls {
    param([string]$Dumpbin, [string]$Binary)
    $lines = & $Dumpbin /nologo /dependents $Binary
    if ($LASTEXITCODE -ne 0) { throw "dumpbin failed on $Binary" }
    $lines | ForEach-Object { $_.Trim() } | Where-Object { $_ -match '^[\w.-]+\.dll$' }
}

Write-Host "==> Assembling $out" -ForegroundColor Cyan
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
if (Test-Path $zip) { Remove-Item -Force $zip }
New-Item -ItemType Directory -Force $out | Out-Null

Copy-RealFile $exe $out
Copy-RealFile (Join-Path $PSScriptRoot 'reset-admin.ps1') $out
if (-not $NoHeic) {
    Copy-HeicDlls -Destination $out
}
foreach ($dll in Get-ChildItem -Path $release -Filter '*.dll' -File) {
    # The HEIC DLLs come from vcpkg above; a -NoHeic package must not pick up stale copies.
    if ($script:HeicDllNames -contains $dll.Name.ToLowerInvariant()) { continue }
    Copy-RealFile $dll.FullName $out
}

# The C++ runtime DLLs any shipped binary imports.
$vs = Find-VisualStudio
$crtNames = Get-ChildItem -Path $vs.Crt -Filter '*.dll' | ForEach-Object { $_.Name.ToLowerInvariant() }
$crtNeeded = @()
foreach ($binary in Get-ChildItem -Path $out -Include '*.exe', '*.dll' -File -Recurse) {
    foreach ($dll in Get-ImportedDlls $vs.Dumpbin $binary.FullName) {
        if ($crtNames -contains $dll.ToLowerInvariant()) { $crtNeeded += $dll.ToLowerInvariant() }
    }
}
foreach ($dll in $crtNeeded | Sort-Object -Unique) {
    Copy-RealFile (Join-Path $vs.Crt $dll) $out
}

Copy-Item (Join-Path $root 'THIRD-PARTY-NOTICES.md') $out
Write-Host '  THIRD-PARTY-NOTICES.md'
if (-not $NoHeic) {
    $licenses = Join-Path $out 'licenses'
    New-Item -ItemType Directory -Force $licenses | Out-Null
    foreach ($port in 'libheif', 'libde265') {
        $src = Join-Path (Get-HeicInstalledDir) "share\$port\copyright"
        if (-not (Test-Path -LiteralPath $src)) { throw "$src not found (licence text for $port)." }
        Copy-Item -LiteralPath $src (Join-Path $licenses "$port.txt")
        Write-Host "  licenses\$port.txt"
    }
}

# Every imported DLL must be shipped or come with Windows.
Write-Host '==> Checking imported DLLs' -ForegroundColor Cyan
$shipped = Get-ChildItem -Path $out -Filter '*.dll' | ForEach-Object { $_.Name.ToLowerInvariant() }
$missing = @()
foreach ($binary in Get-ChildItem -Path $out -Include '*.exe', '*.dll' -File -Recurse) {
    foreach ($dll in Get-ImportedDlls $vs.Dumpbin $binary.FullName) {
        $lower = $dll.ToLowerInvariant()
        $fromWindows = $lower.StartsWith('api-ms-win-') -or
            (Test-Path (Join-Path $env:SystemRoot "System32\$dll"))
        # The C++ runtime is often installed system-wide on a dev PC; don't count on that.
        $isCrt = $crtNames -contains $lower
        if (-not ($shipped -contains $lower) -and ($isCrt -or -not $fromWindows)) {
            $missing += "$($binary.Name) -> $dll"
        }
    }
}
if ($missing) {
    throw "These DLLs are needed but not in the package:`n  $($missing -join "`n  ")"
}
Write-Host '  OK'

# No GPL HEVC/H.264 encoders (x265, x264) and no AV1 codec (aom) may ship.
Write-Host '==> Checking for unwanted codecs' -ForegroundColor Cyan
$codecs = Get-ChildItem -Path $out -File -Recurse | Where-Object { $_.Name -match 'x265|x264|aom' }
if ($codecs) {
    throw "The package must not contain these files:`n  $(($codecs | ForEach-Object FullName) -join "`n  ")"
}
Write-Host '  OK'

# The package must run on its own: only Windows' own folder on PATH, nothing from vcpkg,
# Visual Studio or the build folder.
Write-Host '==> Keepsake.exe formats (PATH = System32 only)' -ForegroundColor Cyan
$expected = if ($NoHeic) { 'HEIC: no (not included in this build)' } else { 'HEIC: yes' }
$savedPath = $env:Path
try {
    $env:Path = Join-Path $env:SystemRoot 'System32'
    $formats = & (Join-Path $out 'Keepsake.exe') formats 2>&1 | Out-String
    $code = $LASTEXITCODE
}
finally {
    $env:Path = $savedPath
}
$formats.TrimEnd() -split "`r?`n" | ForEach-Object { Write-Host "  $_" }
if ($code -ne 0 -or -not $formats.Contains($expected)) {
    throw "Keepsake.exe formats failed (exit code $code); expected `"$expected`"."
}

Compress-Archive -Path $out -DestinationPath $zip -CompressionLevel Optimal
Write-Host "Packaged $out" -ForegroundColor Green
Write-Host "Zipped   $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)" -ForegroundColor Green

# The .NET Framework compiler and runtime ship with Windows 10/11.
$single = Join-Path $dist 'Keepsake.exe'
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$icon = Join-Path $root 'web\admin\public\assets\ribbon-v1\favicon.ico'
& $csc /nologo /target:winexe /platform:x64 /optimize+ "/win32icon:$icon" "/out:$single" "/resource:$zip,Keepsake.zip" /reference:System.IO.Compression.dll /reference:System.IO.Compression.FileSystem.dll (Join-Path $PSScriptRoot 'Keepsake.cs')
if ($LASTEXITCODE -ne 0) { throw 'Single EXE build failed.' }
$check = Start-Process -FilePath $single -ArgumentList 'formats' -WindowStyle Hidden -PassThru
if (-not $check.WaitForExit(30000) -or $check.ExitCode -ne 0) {
    throw 'Single EXE formats check failed.'
}
Write-Host "Standalone $single" -ForegroundColor Green
