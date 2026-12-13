# Model licence

[All guides](../index.md)

The Keepsake code is MIT licensed (see [LICENSE](https://github.com/foxy17/keepsake/blob/main/LICENSE)). The face models are not.

Keepsake uses the InsightFace **SCRFD** face detector and **ArcFace (glintr100)** face
recogniser from the `antelopev2` model pack. The app downloads them on first run.

**These model weights are licensed for non-commercial use only.** That covers personal events
such as your own engagement or a family wedding. Using Keepsake for paid work (for
example, as a photographer delivering client galleries) needs a different pair of models
with a commercial-friendly licence, such as **YuNet + SFace** from the OpenCV Zoo. That swap
isn't built in.

**The extra photo analysis models** are downloaded only if you turn **Extra photo analysis**
on, and they have their own terms:

- InsightFace **2d106det** (eye contours): non-commercial research use only, the same terms
  as the face models above.
- **eDifFIQA(T)** from the OpenCV Zoo (face quality): CC-BY-4.0.
- **HSEmotion EfficientNet-B0** (smiles): the library's code is Apache-2.0, but the weights
  come with no licence of their own and were trained on AffectNet, a dataset offered for
  research use only.

So the extra analysis, like the face models, is for personal, non-commercial events. Sources,
pinned versions and the full terms are in [THIRD-PARTY-NOTICES.md](https://github.com/foxy17/keepsake/blob/main/THIRD-PARTY-NOTICES.md).

Keepsake's Windows build also includes Microsoft's `DirectML.dll` and the Visual C++
runtime files (`MSVCP140*.dll`, `VCRUNTIME140*.dll`), which Microsoft allows applications to
ship.

**Third-party licences.** HEIC support uses libheif and libde265 (both LGPL-3.0). The Windows
download ships them as `heif.dll` and `libde265.dll`, with their licence texts in `licenses\`.
The Docker image uses Debian's packages, which also bring an AV1 decoder plugin (dav1d);
Keepsake still doesn't read AVIF. HEVC, the codec inside HEIC, is covered by patents that
these licences don't grant. Versions, sources and how to replace the libraries are in
[THIRD-PARTY-NOTICES.md](https://github.com/foxy17/keepsake/blob/main/THIRD-PARTY-NOTICES.md), which also ships in the Windows zip and the
Docker image.
