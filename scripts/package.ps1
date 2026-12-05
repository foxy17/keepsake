<#
.SYNOPSIS
    Builds PhotoFinder and assembles the Windows download: dist\photofinder-windows-x64\
    (plus dist\photofinder-windows-x64.zip).

.DESCRIPTION
    Runs scripts\build.ps1, then copies into dist\photofinder-windows-x64\:
      - photofinder.exe (the web front ends are embedded in it)
      - every *.dll the build placed next to it in target\release. Today that is
        DirectML.dll: ONNX Runtime is linked statically, but imports DirectML.dll, so the exe
        does not start without it. In target\release it is a symlink into the ort download
        cache; the real file is copied.
      - the Microsoft C++ runtime DLLs the exe imports (MSVCP140*.dll, VCRUNTIME140*.dll),
        app-local from the Visual Studio redist folder, so the exe also starts on a PC that
        never installed the "Microsoft Visual C++ Redistributable". Windows 10/11 already
        include the universal CRT (api-ms-win-crt-*).
      - README.md
    Finally it checks that every DLL the exe needs is either shipped or part of Windows, and
    zips the folder.

.PARAMETER SkipBuild
    Package the existing build instead of running build.ps1 first.

.EXAMPLE
    pwsh scripts/package.ps1
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
$name = 'photofinder-windows-x64'
$dist = Join-Path $root 'dist'
$out = Join-Path $dist $name
$zip = Join-Path $dist "$name.zip"
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$release = Join-Path $targetDir 'release'

if (-not $SkipBuild) {
    & (Join-Path $PSScriptRoot 'build.ps1')
}

$exe = Join-Path $release 'photofinder.exe'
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
foreach ($dll in Get-ChildItem -Path $release -Filter '*.dll' -File) {
    Copy-RealFile $dll.FullName $out
}

$vs = Find-VisualStudio
$crtNames = Get-ChildItem -Path $vs.Crt -Filter '*.dll' | ForEach-Object { $_.Name.ToLowerInvariant() }
$imports = Get-ImportedDlls $vs.Dumpbin (Join-Path $out 'photofinder.exe')
foreach ($dll in $imports) {
    if ($crtNames -contains $dll.ToLowerInvariant()) {
        Copy-RealFile (Join-Path $vs.Crt $dll) $out
    }
}

Copy-Item (Join-Path $root 'README.md') $out
Write-Host '  README.md'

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

Compress-Archive -Path $out -DestinationPath $zip -CompressionLevel Optimal
Write-Host "Packaged $out" -ForegroundColor Green
Write-Host "Zipped   $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)" -ForegroundColor Green
