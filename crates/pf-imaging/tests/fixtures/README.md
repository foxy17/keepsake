# HEIC test fixtures

Two tiny synthetic HEIC files for the HEIC decoder tests. They were made once and are committed;
no build or test step regenerates them.

| File | Decoded size | Content |
|---|---|---|
| `plain.heic` (552 bytes) | 64x48 | Left half red, right half blue. No EXIF. |
| `rotated.heic` (807 bytes) | 48x64 after rotation | The same picture with EXIF Orientation 6 and DateTimeOriginal `2026:06:14 15:30:00`. `heif-enc` turned the orientation into an `irot` box (270 degrees CCW) and kept the EXIF block, so the file carries both, like an iPhone portrait photo. Decoded upright, the top half is red and the bottom half is blue. |

Both files store a 64x64 coded image with a `clap` (clean aperture) crop to 64x48. The colours
decode as about `(254,0,0)` and `(0,0,254)`.

## How they were made

Docker on Windows, from the repository root, on 2026-12-06. Image `debian:trixie-slim`
(`sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0`), with libheif
1.23.6-2~deb13u1, ImageMagick 7.1.1-43 and ExifTool 13.25. The x265 encoder plugin is used only
inside this throwaway container; nothing from it is part of the build.

```sh
docker run --rm -v "$PWD/crates/pf-imaging/tests/fixtures:/out" debian:trixie-slim bash -euxc '
apt-get update -qq
apt-get install -y -qq --no-install-recommends imagemagick libimage-exiftool-perl libheif-examples libheif-plugin-x265
cd /tmp
convert -size 32x48 xc:red -size 32x48 xc:blue +append -quality 95 in.jpg
heif-enc -q 60 in.jpg -o plain.heic
cp in.jpg rot.jpg
exiftool -overwrite_original -Orientation#=6 -DateTimeOriginal="2026:06:14 15:30:00" rot.jpg
heif-enc -q 60 rot.jpg -o rotated.heic
cp plain.heic rotated.heic /out/
'
```

In Git Bash, prefix the command with `MSYS_NO_PATHCONV=1` so the `/out` path is passed as is.

To check them, install `libheif-plugin-libde265` as well and run `heif-info -d rotated.heic`
(look for `irot` and `ispe`) and `heif-dec rotated.heic r.png`.

The images are synthetic and belong to this project.
