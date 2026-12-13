# Third-party notices

Keepsake (the `photofinder` program) is MIT licensed, see [LICENSE](LICENSE). It uses the
third-party components below. This file ships with the Windows download and in the Docker
image at `/usr/share/doc/keepsake/THIRD-PARTY-NOTICES.md`.

## Bundled web fonts

Both web apps bundle Latin WOFF2 files for the two typefaces credited under Brand artwork below.
The fonts come from Fontsource 5.3.1 and use the SIL Open Font License 1.1 reproduced here.
The two files are limited to the weights the apps use: 400 to 800 for DM Sans and 600 to 800
for Fraunces.

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL


-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.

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
InsightFace limits its pretrained models to [non-commercial research](https://github.com/deepinsight/insightface#license) under its standard terms. The Windows download also
includes Microsoft's `DirectML.dll` and the Visual C++ runtime files. See
[the model guide](https://github.com/foxy17/keepsake/blob/main/docs/guide/model-licence.md) for the details.

## Photo analysis models (optional download)

These three models are not part of the download. Keepsake fetches them only when the owner
turns "Extra photo analysis" on, from the addresses below (each pinned to one commit and
checked against a SHA-256 hash). They run on the CPU, linked through ONNX Runtime as above.

**InsightFace 2d106det** (`2d106det.onnx`, from the `buffalo_l` model pack), used for the eye
contours. Source: https://huggingface.co/public-data/insightface/resolve/33c1063c49c785b7652d3fd529f86fa4f149392b/models/buffalo_l/2d106det.onnx.
Licence: InsightFace's pretrained models are for non-commercial research use only, the same
terms as the face models above.

**eDifFIQA(T)** (`ediffiqa_tiny_jun2024.onnx`, OpenCV model zoo), used for face image quality.
Source: https://huggingface.co/opencv/face_image_quality_assessment_ediffiqa/resolve/4fce5f6a5438b55a9f996a4e02164b63b849c587/ediffiqa_tiny_jun2024.onnx.
Licence: Creative Commons Attribution 4.0 International (CC-BY-4.0), the `LICENSE` file of that
repository. The model is by Žiga Babnik, Peter Peer and Vitomir Štruc (eDifFIQA, 2024).

**HSEmotion EfficientNet-B0** (`enet_b0_8_va_mtl.onnx`, EmotiEffLib by Andrey Savchenko), used
for smiles. Source: https://raw.githubusercontent.com/sb-ai-lab/EmotiEffLib/af833487321c3efdcb1768a91a6c656a1986fdf6/models/affectnet_emotions/onnx/enet_b0_8_va_mtl.onnx.
Licence: the library's code is Apache-2.0. The model weights come with no stated licence of
their own, and they were trained on AffectNet, a dataset offered for research use only.
Keepsake is free and non-commercial, and it downloads this model only when the owner turns
"Extra photo analysis" on.

## JPEG encoder

Thumbnails, previews and the phone-sized cover are encoded with the `jpeg-encoder` crate
(version 0.6.1, copyright 2021 Volker Ströbel), linked into the program. Its licence is
`(MIT OR Apache-2.0) AND IJG`: MIT or Apache-2.0 for the crate, plus the Independent JPEG
Group's licence for the parts based on the IJG's code, which asks for this notice:

This software is based in part on the work of the Independent JPEG Group.

## Brand artwork

The README banner uses outlined lettering from two fonts licensed under the SIL Open Font
License 1.1. The banner SVG contains the letter shapes and can render without installed fonts.

- Fraunces, copyright 2018 The Fraunces Project Authors. [Source and licence](https://github.com/google/fonts/tree/main/ofl/fraunces)
- DM Sans, copyright 2014 The DM Sans Project Authors. [Source and licence](https://github.com/google/fonts/tree/main/ofl/dmsans)
