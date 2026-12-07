# Third-party notices

Keepsake (the `photofinder` program) is MIT licensed, see [LICENSE](LICENSE). It uses the
third-party components below. This file ships with the Windows download and in the Docker
image at `/usr/share/doc/keepsake/THIRD-PARTY-NOTICES.md`.

## HEIC/HEIF support (iPhone photos)

| Component | Version | Licence | Copyright |
|---|---|---|---|
| libheif | 1.23.5 on Windows; the distribution's package on Linux and Docker | LGPL-3.0 | struktur AG, Dirk Farin |
| libde265 (HEVC decoder used by libheif) | 1.1.3 on Windows; the distribution's package on Linux and Docker | LGPL-3.0 | struktur AG, Dirk Farin |
| libheif-rs (Rust bindings) | 3.0.0 | MIT | Kirill Kuzminykh |
| libheif-sys (Rust bindings) | 5.3.2+1.23.7 | MIT | Kirill Kuzminykh |

Source code: <https://github.com/strukturag/libheif> and <https://github.com/strukturag/libde265>.

**Windows.** libheif and libde265 were built with vcpkg, release tag `2026.10.16`, port
`libheif[core]` for the `x64-windows` triplet (`vcpkg install "libheif[core]:x64-windows"`, see
`scripts/setup-libheif.ps1`). The `core` feature list leaves out the x265 and x264 encoders
(GPL) and the AV1 codecs. Nothing else is linked into the libraries.

**Linux and Docker.** The program uses the distribution's `libheif1` and
`libheif-plugin-libde265` packages. The x265 encoder plugin is not installed. In the Docker
image Debian's `libheif1` also requires an AV1 decoder plugin, so `libheif-plugin-dav1d`
(dav1d, BSD-2-Clause) is present. Keepsake does not read AVIF files.

**Replacing the libraries.** libheif and libde265 are not part of `photofinder.exe` or the
`photofinder` binary. They are separate files: `heif.dll` and `libde265.dll` next to
`photofinder.exe` on Windows, and the distribution's shared libraries (`libheif.so.1` and the
libde265 plugin) on Linux. You may replace them with your own build of a compatible version.
The program loads whatever file is there when it starts. `photofinder formats` shows the
version it found.

**Licence texts.**

- Windows download: `licenses\libheif.txt` and `licenses\libde265.txt` (the copyright files
  vcpkg installs with each port, including the full LGPL text).
- Linux and Docker: `/usr/share/doc/libheif1/copyright`, `/usr/share/doc/libde265-0/copyright`
  and `/usr/share/doc/libheif-plugin-libde265/copyright`. On Debian the GPL and LGPL texts
  they point to are in `/usr/share/common-licenses/`.
- libheif-rs and libheif-sys: the MIT licence in each crate's source package.

**Patents.** HEVC (the codec inside HEIC) is covered by patents. The copyright licences above
do not grant patent rights. Check what applies to you before distributing builds beyond
personal use.

## Face models, ONNX Runtime and the Windows runtime files

Face detection and recognition run on ONNX Runtime (MIT, Microsoft), linked into the program.
The face models it runs are licensed for non-commercial use only. The Windows download also
includes Microsoft's `DirectML.dll` and the Visual C++ runtime files. See the "Model licence"
section of [README.md](README.md) for the details.

## Brand artwork

The README banner uses outlined lettering from two fonts licensed under the SIL Open Font
License 1.1. The banner SVG contains the letter shapes and can render without installed fonts.

- Fraunces, copyright 2018 The Fraunces Project Authors. [Source and licence](https://github.com/google/fonts/tree/main/ofl/fraunces)
- DM Sans, copyright 2014 The DM Sans Project Authors. [Source and licence](https://github.com/google/fonts/tree/main/ofl/dmsans)
