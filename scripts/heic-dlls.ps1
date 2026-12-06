<#
.SYNOPSIS
    Defines Copy-HeicDlls, which copies libheif and libde265 (the HEIC decoder DLLs) from the
    vcpkg install made by scripts/setup-libheif.ps1. Dot-source it:

        . (Join-Path $PSScriptRoot 'heic-dlls.ps1')
        Copy-HeicDlls -Destination target\release

.DESCRIPTION
    The `heic` cargo feature links heif.dll dynamically, and heif.dll loads libde265.dll. Both
    must sit next to photofinder.exe. They come from $env:VCPKG_ROOT\installed\x64-windows\bin.
    The .pdb files there are not copied.
#>

# The DLLs of a HEIC build, in the vcpkg bin folder.
$script:HeicDllNames = @('heif.dll', 'libde265.dll')

# The vcpkg install root for the x64-windows triplet. Throws when VCPKG_ROOT is unset.
function Get-HeicInstalledDir {
    if (-not $env:VCPKG_ROOT) {
        throw 'VCPKG_ROOT is not set. Run scripts\setup-libheif.ps1 once (or build with -NoHeic).'
    }
    Join-Path $env:VCPKG_ROOT 'installed\x64-windows'
}

function Copy-HeicDlls {
    param([Parameter(Mandatory)][string]$Destination)
    $bin = Join-Path (Get-HeicInstalledDir) 'bin'
    New-Item -ItemType Directory -Force $Destination | Out-Null
    foreach ($name in $script:HeicDllNames) {
        $src = Join-Path $bin $name
        if (-not (Test-Path -LiteralPath $src)) {
            throw "$src not found. Run scripts\setup-libheif.ps1 (or build with -NoHeic)."
        }
        Copy-Item -LiteralPath $src -Destination $Destination -Force
        Write-Host "  $name -> $Destination"
    }
}
