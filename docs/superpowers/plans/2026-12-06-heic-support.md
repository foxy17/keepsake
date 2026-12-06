# HEIC/HEIF Support Implementation Plan



---

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** iPhone HEIC/HEIF photos are indexed like any other photo. Each one gets a full-resolution JPEG copy in the data folder, and guests view and download that JPEG. The HEIC in the photo folder is never touched.

**Architecture:** `pf-imaging` detects HEIC by content (ftyp brands) and decodes it once with libheif + libde265 behind a default-on cargo feature `heic`. The indexer uses that one decoded image for the full JPEG copy, the thumbnail, the preview and face detection. The copy lives at `<data>/cache/<event>/full/<photo_id>.jpg`, next to the thumbnail and preview, so it shares their lifecycle. `photos.converted` (migration 004) tells the guest routes to serve the copy. `rel_path` stays the HEIC's own path, so exclusions and photo ids behave as today.

**Tech Stack:** adds `libheif-rs 3.0.0` (MIT) over `libheif-sys 5.3.2+1.23.7` (MIT), linked dynamically to libheif and libde265 (both LGPL-3.0). No web or DTO changes.

**Spec:** the Requirements below. Conventions: `docs/superpowers/plans/2026-12-06-selfie-photo-finder.md` and `docs/superpowers/plans/2026-12-06-exclude-photos-and-reposition.md`.

## Requirements

**R1. Detection.** A file is a candidate when its extension is `jpg`, `jpeg`, `png`, `heic`, `heif` or `hif` (any case). Content decides how it is decoded, so a HEIC named `.jpg` is converted, not an error.

**R2. Conversion.** Each HEIC gets one full-resolution JPEG (quality 92) in the data folder, upright, with EXIF (date taken, camera) and the ICC profile carried over. It is made once during indexing, never per request, and nothing is written to the photo folder.

**R3. Lifecycle.** The copy is reused while the source's path, size and mtime are unchanged. It is replaced when the source changes, deleted when the source disappears or the event is deleted, and regenerated if the copy itself goes missing.

**R4. Serving.** In `originals` mode a converted photo downloads as `image/jpeg` named `IMG_1234.jpg`. Zip entries are named `folder/IMG_1234.jpg`. No guest route ever returns HEIC bytes. `previews` and `none` modes are unchanged.

**R5. Bundling.** The Windows zip, Linux and Docker (amd64 + arm64) work with nothing to install. libheif and libde265 ship as separate DLLs or shared libraries with licence notices.

**R6. Optional build.** `--no-default-features` builds without libheif. That build records each HEIC under the Indexing tab with a clear message, and a HEIC-capable build retries those files automatically.

## Global Constraints

- Branch `feat/photofinder`. Never touch `docs/images/**`.
- A task edits only the files in its **Files** block. Only Task 1 changes `Cargo.toml`, `Cargo.lock` and crate manifests.
- **No GPL code ships.** vcpkg's `libheif` port enables `hevc` (x265, GPL-2.0-or-later) by default. Always install `libheif[core]` (libde265 is a fixed dependency of the port at this tag).
- **Never run `cargo vcpkg build`.** `libheif-sys`'s cargo-vcpkg metadata asks for `libheif[hevc,aom,x264,h264-decoder,jpeg]` on the static triplet `x64-windows-static-md`, which would link x265 and x264 into the exe.
- **Selfies stay JPEG/PNG only.** `pf_imaging::decode_oriented` (used by `guest/selfie.rs`) must reject HEIC, so libheif never parses bytes uploaded by a guest.
- Guest code reaches the copy only through `open_converted` (Task 6), with paths built from numeric ids.
- Python may not appear in any build, test or run step (existing rule). Fixtures are made once with Docker and committed.
- README text follows stop-slop: plain sentences, no em dashes.

## Review Focus

1. **HEIC named `.jpg`, `originals` mode.** The guest gets JPEG bytes for both the single download and the zip. (Task 6 `misnamed_heic_never_serves_heic_bytes`.)
2. **Portrait iPhone photo.** It has both an `irot` transform and EXIF Orientation 6. The copy must be upright with Orientation reset to 1, or viewers rotate it twice. (Task 2 `rotated_heic_is_upright_and_exif_orientation_is_reset`.)
3. **`IMG_1.HEIC` next to `IMG_1.jpg`.** Zip names stay unique (`IMG_1-<id>.jpg`).
4. **The `full` folder is deleted, or the app crashes mid-write.** The next scan regenerates the copy and never serves a partial JPEG (tmp file + rename).
5. **Upgrade.** Old index-error rows for misnamed HEICs are retried once (migration 004 clears `index_errors`).
6. **Package contents.** `dist\photofinder-windows-x64\` contains `heif.dll` and `libde265.dll` and nothing matching `x265`, `x264` or `aom`.

## Decisions made in this plan

| Topic | Decision |
|---|---|
| Crate | `libheif-rs = { version = "3.0.0", default-features = false, features = ["v1_17"] }`. The default feature `latest` (`v1_23`) needs libheif 1.23 or newer and would fail on Ubuntu noble (1.17.6). `v1_17` covers noble, Ubuntu 26.04 (1.21.2), Debian trixie (1.23.6) and vcpkg (1.23.7). MSRV 1.82. |
| Not `embedded-libheif` | It links libheif statically (harder LGPL compliance), does not include libde265, compiles C++ under arm64 emulation, and is ignored on MSVC, where the build script always goes through vcpkg. |
| Windows libs | A dedicated vcpkg clone pinned to tag `2026.10.16`, classic mode: `vcpkg install "libheif[core]:x64-windows"`. Build with `VCPKG_ROOT=<clone>` and `VCPKGRS_DYNAMIC=1`. The triplet `x64-windows` gives DLLs and the dynamic CRT, matching Rust's default. |
| vcpkg layout | The published `vcpkg` crate 0.2.15 does not read `VCPKG_INSTALLED_ROOT` (only its unreleased master does). Libraries must sit at `<VCPKG_ROOT>\installed\x64-windows`, so manifest mode with `vcpkg_installed/` is not used. |
| Linux, Docker | System packages through pkg-config. Build stage: `libheif-dev pkg-config`. Runtime: `libheif1 libheif-plugin-libde265`. With `--no-install-recommends`, `libheif-plugin-x265` (a Recommends) is not installed. |
| Cargo feature | `heic` on `pf-imaging`, forwarded and default-on in `pf-indexer`, `pf-eval`, `pf-server`, `photofinder`. The workspace dependency on `pf-imaging` gets `default-features = false` so `--no-default-features` really drops libheif. |
| Copy location | `<data>/cache/<event>/full/<photo_id>.jpg`. Keyed on photo id, which already changes exactly when path, size or mtime changes. Existing code that deletes thumbnails also deletes the copy. |
| Schema | `004_heic.sql`: `ALTER TABLE photos ADD COLUMN converted INTEGER NOT NULL DEFAULT 0; DELETE FROM index_errors;` |
| Identity | `rel_path` stays `ceremony/IMG_1234.HEIC`. Exclusions (keyed on `rel_path`) and the dashboard are unchanged. |
| One decode | The worker decodes once into an `RgbImage`, then encodes the full JPEG, makes derivatives and runs face analysis from it. |
| Colour | The HEIC's ICC profile (Display P3 on iPhones) is embedded in the copy. Without it colours look washed out. Thumbnails and previews stay untagged, as for JPEGs today. |
| EXIF | The HEIC Exif block is copied with Orientation patched to 1. A block over 65,000 bytes is dropped. |
| File times | The copy's mtime is set to the source's mtime, so zip entries and `Last-Modified` show the photo's time. |
| AVIF | Not supported. A file whose brands include `avif` or `avis` is an error row, the same on every platform. |
| Not-capable build | Decoding a HEIC returns `Error::Image(HEIC_UNAVAILABLE)`. The scan treats error rows containing that text as stale once `heic_available()` is true. Also covers a Linux box without the libde265 plugin. |
| Dashboard | No change. HEIC failures show in the existing Indexing error list. `photofinder formats` and one startup log line report HEIC status. |
| Decoder threads | `ctx.set_max_decoding_threads(HEIC_DECODE_THREADS)` with the constant set to 2. Index workers already run in parallel. |

## Shared contract

`pf-core/src/config.rs`:
```rust
pub const FULL_JPEG_QUALITY: u8 = 92;
pub const HEIC_DECODE_THREADS: u32 = 2;
```

`pf-imaging` (Task 2):
```rust
pub const HEIC_UNAVAILABLE: &str = "HEIC photo, but this build cannot read HEIC";
pub fn is_supported(path: &Path) -> bool;      // jpg jpeg png heic heif hif
pub fn sniff_heic(bytes: &[u8]) -> bool;       // pure Rust, always compiled
pub const fn heic_compiled() -> bool;          // cfg!(feature = "heic")
pub fn heic_available() -> bool;               // compiled and an HEVC decoder is loaded; cached
pub fn heic_info() -> Option<String>;          // e.g. "libheif 1.23.6, decoder libde265"
pub struct HeicMeta { pub exif: Option<Vec<u8>>, pub icc: Option<Vec<u8>> }  // exif = TIFF bytes, Orientation 1
pub struct Photo { pub image: RgbImage, pub heic: Option<HeicMeta> }         // heic is Some for HEIC content
pub fn decode_photo(bytes: &[u8], max_pixels: u64) -> Result<Photo>;
pub fn load_photo(path: &Path) -> Result<Photo>;
pub fn load_oriented(path: &Path) -> Result<RgbImage>;                // now load_photo(path)?.image
pub fn decode_oriented(bytes: &[u8], max_pixels: u64) -> Result<RgbImage>;   // JPEG/PNG only
pub fn encode_full_jpeg(img: &RgbImage, meta: &HeicMeta) -> Result<Vec<u8>>;
```

`pf-store` (Task 3): `NewPhoto.converted: bool`, `PhotoRow.converted: bool`, `PhotoFile.converted: bool`.

`pf-indexer` (Task 1 adds it, Task 5 uses it):
```rust
/// `<cache>/<event>/full/<photo>.jpg`: the JPEG copy of a converted (HEIC) photo.
pub fn full_copy_path(cache_dir: &Path, event: EventId, photo: PhotoId) -> PathBuf;
```

## Execution model

Worktrees per task as in the previous plan. Every worker needs `PF_ASSETS_DIR=C:\Users\arnav\orca\projects\PhotoAI\assets` and `VCPKG_ROOT` as set by Task 1.

| Wave | Tasks | Needs | Files owned |
|---|---|---|---|
| 0 (sequential) | 1 Toolchain, manifests, fixtures | none | all `Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`, `.gitignore`, `scripts/setup-libheif.ps1`, `crates/pf-core/src/config.rs`, `crates/pf-indexer/src/lib.rs` (one fn), `crates/pf-imaging/tests/fixtures/**`, dependency-install lines in `ci.yml` and `docker/Dockerfile` |
| 1 (2 parallel) | 2 Imaging · 3 Store | T1 | 2: `crates/pf-imaging/**` · 3: `crates/pf-store/**` plus the placeholder lines listed in Task 3 |
| 2 (3 parallel) | 5 Indexer · 6 Guest serving · 7 Packaging | T2, T3 | 5: `crates/pf-indexer/**`, `crates/pf-eval/**` · 6: `crates/pf-server/src/guest/**`, `crates/pf-server/src/testing.rs` · 7: `crates/photofinder/src/main.rs`, `scripts/build.ps1`, `scripts/package.ps1`, `scripts/heic-dlls.ps1`, `docker/Dockerfile`, `.github/workflows/ci.yml`, `THIRD-PARTY-NOTICES.md` |
| 3 (2 parallel) | 8 Smoke checklist · 9 README and records | all | 8: `docs/smoke-test.md` · 9: `README.md`, two lines in `docs/superpowers/plans/2026-12-06-selfie-photo-finder.md` |

There is no Task 4.

**Wave gate** (on `feat/photofinder` after each merge):
```powershell
cargo fmt --all --check; cargo clippy --workspace --all-targets --locked -- -D warnings; cargo test --workspace
cargo clippy --workspace --all-targets --locked --no-default-features -- -D warnings; cargo test --workspace --no-default-features
npm --prefix web run build; npm --prefix web test
```
After Wave 2 also run `pwsh scripts/package.ps1` and `docker build -f docker/Dockerfile -t photofinder:dev .`

---

### Task 1: Toolchain, manifests, fixtures (sequential; go/no-go for the plan)

**Files:**
- Create: `scripts/setup-libheif.ps1`, `crates/pf-imaging/tests/fixtures/{plain.heic,rotated.heic,README.md}`
- Modify: `Cargo.toml`, `Cargo.lock`, `crates/{pf-imaging,pf-indexer,pf-eval,pf-server,photofinder,pf-inference}/Cargo.toml`, `.cargo/config.toml`, `.gitignore`, `crates/pf-core/src/config.rs`, `crates/pf-indexer/src/lib.rs`, `.github/workflows/ci.yml`, `docker/Dockerfile`

- [ ] **Step 1: `scripts/setup-libheif.ps1`.** Params `-Root` (default `$env:VCPKG_ROOT`, else `$env:LOCALAPPDATA\keepsake\vcpkg`) and `-Tag` (default `2026.10.16`). It does:
  - `git clone --depth 1 --branch $Tag https://github.com/microsoft/vcpkg $Root` if `$Root\.vcpkg-root` is absent, then `bootstrap-vcpkg.bat -disableMetrics`.
  - `vcpkg install "libheif[core]:x64-windows" --clean-after-build`.
  - Assert `installed\x64-windows\bin\heif.dll` and `libde265.dll` exist, and that no file under `installed\x64-windows\bin` matches `x265|x264|aom`. Throw otherwise.
  - Set `VCPKG_ROOT` as a user environment variable if unset. When `$env:GITHUB_ENV` exists, append `VCPKG_ROOT=$Root` to it instead.
- [ ] **Step 2: Run it** on the dev box. No vcpkg is on PATH today. Visual Studio 18 has one at `VC\vcpkg`, but it is not used. Expect a build of about 5 to 10 minutes.
- [ ] **Step 3: Manifests.**
  - Root `Cargo.toml`: `pf-imaging = { path = "crates/pf-imaging", default-features = false }` and `libheif-rs = { version = "3.0.0", default-features = false, features = ["v1_17"] }`.
  - `pf-imaging`: `libheif-rs = { workspace = true, optional = true }`, `[features] default = ["heic"]`, `heic = ["dep:libheif-rs"]`.
  - `pf-indexer` and `pf-eval`: `default = ["heic"]`, `heic = ["pf-imaging/heic"]`.
  - `pf-server`: `heic = ["pf-imaging/heic", "pf-indexer/heic"]`, default on.
  - `photofinder`: `heic = ["pf-server/heic", "pf-eval/heic"]`, default on.
  - `pf-inference`: its dev-dependency on `pf-imaging` needs no feature.
- [ ] **Step 4: `.cargo/config.toml`**: add `VCPKGRS_DYNAMIC = "1"` under `[env]`. Only the Windows build script reads it. `.gitignore`: nothing unless the fixture source folder needs it.
- [ ] **Step 5: Constants and path.** Add the two `pf-core` constants. Add `full_copy_path` and a `full_copy_path_layout` test to `pf-indexer/src/lib.rs`.
- [ ] **Step 6: Force a link.** Temporarily add `#[cfg(feature = "heic")] pub fn heic_link_probe() -> [u8; 3] { libheif_rs::LibHeif::new().version() }` to `pf-imaging/src/lib.rs`, with a test that prints it. Task 2 replaces it. This proves the DLL is found by `cargo test`. If it is not, have the setup script add `installed\x64-windows\bin` to the user PATH.
- [ ] **Step 7: CI and Docker dependency lines only.**
  - Linux job: `sudo apt-get update && sudo apt-get install -y --no-install-recommends libheif-dev libheif-plugin-libde265 pkg-config` before any cargo step.
  - Windows job: cache `${{ runner.temp }}/vcpkg` keyed on `hashFiles('scripts/setup-libheif.ps1')`, excluding `buildtrees`, `downloads`, `packages`. Then run `./scripts/setup-libheif.ps1 -Root "$env:RUNNER_TEMP\vcpkg"`.
  - Dockerfile build stage: `apt-get install -y --no-install-recommends libheif-dev pkg-config`. Runtime stage: add `libheif1 libheif-plugin-libde265`.
- [ ] **Step 8: Fixtures**, made once and committed. Run a throwaway `debian:trixie-slim` container with `imagemagick libimage-exiftool-perl libheif-examples libheif-plugin-x265`:
  - Make a 64x48 JPEG, left half red and right half blue.
  - `heif-enc -q 60 in.jpg -o plain.heic`.
  - Copy the JPEG, run `exiftool -Orientation#=6 -DateTimeOriginal="2026:06:14 15:30:00"`, then `heif-enc` it to `rotated.heic`. `heif-enc` turns the input's EXIF orientation into an `irot` box and keeps the EXIF, which is what an iPhone file looks like.
  - Write the exact commands in `fixtures/README.md`. The images are synthetic and ours. Expect a few KB each; stop and ask if either is over 16 KB.
- [ ] **Step 9: Verify.** Run the wave gate, both feature sets. Run `cargo tree -p photofinder -i libheif-sys`, and the same with `--no-default-features` (expect "did not match any packages").
- [ ] **Step 10: Commit.** `build: libheif behind a default-on heic feature; HEIC fixtures`

**If Step 6 cannot be made to work on MSVC, stop and report.** The fallback is a small in-repo `build.rs` plus bindings against the same vcpkg DLLs, which is a different plan.

---

### Task 2: pf-imaging: sniff, decode, full JPEG

**Files:** `crates/pf-imaging/src/{lib.rs,decode.rs,encode.rs,orient.rs}`; create `src/heic.rs`, `src/sniff.rs`; `tests/imaging.rs`; create `tests/heic.rs`.

- [ ] **Step 1: Failing tests.** In `tests/imaging.rs` (run in both builds):
  - `is_supported_cases`: move `d.heic` to the yes list and add `e.HEIF`, `f.hif`. Keep `e.cr2` in the no list.
  - `sniff_heic_brands`: true for major brands `heic heix heim heis hevc hevx hevm hevs`; true for major `mif1` or `msf1` with compatible `heic`; true for major `mif1` with no AVIF brand. False for major `avif`, for `mif1` with compatible `avif`, for `ftypisom`, `ftypqt  `, a JPEG, a PNG, 7 bytes, and a box size smaller than 16 or larger than the buffer.
  - `selfie_decoder_rejects_heic`: `decode_oriented(include_bytes!("fixtures/plain.heic"), ..)` is `Err`.
  - `exif_orientation_patch`: little- and big-endian TIFF with Orientation 6 become 1; a TIFF without the tag is unchanged; garbage is unchanged.
  - `wrong_extension_content_is_err` stays as is. The 4096-byte fake is still unreadable in both builds.
- [ ] **Step 2: Failing tests** in `tests/heic.rs`, each starting with `if !pf_imaging::heic_compiled() { eprintln!("skipping: built without the heic feature"); return; }`:
  - `heic_decoder_is_available`: `heic_available()` is true. This fails loudly in CI if the libde265 plugin is missing.
  - `plain_heic_decodes`: 64x48, reddish at (8,24), bluish at (56,24), `heic.is_some()`.
  - `rotated_heic_is_upright_and_exif_orientation_is_reset`: image is 48x64; `encode_full_jpeg` output decodes with `decode_oriented` to 48x64 with the same colour layout; kamadak-exif reads Orientation 1 and DateTimeOriginal `2026:06:14 15:30:00` from it.
  - `heic_named_jpg_loads`: write `plain.heic` bytes to `x.jpg`; `load_photo` succeeds with `heic.is_some()`.
  - `truncated_heic_is_err` (first half of the fixture) and `pixel_limit_applies` (`decode_photo(bytes, 100)` is `Err`).
  - `real_sample_photos_decode` already walks `assets/samples`. Drop a real iPhone `.heic` there locally; it skips when absent.
- [ ] **Step 3: `sniff.rs`.** Require `bytes[4..8] == b"ftyp"`. Read the box size (big-endian u32) and clamp it to `min(len, 4096)`. Collect the major brand at 8..12 and the compatible brands from 16 in steps of 4. Apply the rules from Step 1.
- [ ] **Step 4: `decode.rs`.** `decode_photo` returns "empty file" for empty input. If `sniff_heic`, it calls `heic::decode` and returns `Photo { image, heic: Some(meta) }`. Otherwise it runs the existing JPEG/PNG path and returns `heic: None`. `decode_oriented` returns `Error::Image("HEIC is not accepted here")` when `sniff_heic` is true. `load_photo` keeps the path prefix on errors.
- [ ] **Step 5: `heic.rs`** has two bodies behind `cfg(feature = "heic")`. Without the feature, `decode` returns `Err(Error::Image(HEIC_UNAVAILABLE.into()))`, `heic_available()` is false and `heic_info()` is `None`. With the feature:
  - Keep one process-wide `LibHeif` (`OnceLock`, or `thread_local!` if it is not `Sync`). `heic_available()` is "`decoder_descriptors` for HEVC is non-empty", cached.
  - If not available, return `HEIC_UNAVAILABLE`.
  - `HeifContext::read_from_bytes`, `set_max_decoding_threads(HEIC_DECODE_THREADS)`, `primary_image_handle()`.
  - Check `width * height` against `max_pixels` before decoding.
  - `lib.decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), None)`. Default options apply `irot`/`imir` and convert to 8-bit.
  - Copy `planes().interleaved` row by row (`stride` can exceed `width * 3`) into an `RgbImage`, then drop the libheif image before returning.
  - EXIF: `metadata_block_ids(.., b"Exif")` and `metadata(id)`. Skip the 4-byte offset prefix plus that offset, and a leading `Exif\0\0` if present. Patch Orientation to 1 (`orient.rs`). Drop the block if it is over 65,000 bytes.
  - ICC: `handle.color_profile_raw()` data when its type is `prof` or `rICC`.
  - Map every libheif error to `Error::Image(format!("cannot decode HEIC: {e}"))`.
- [ ] **Step 6: `encode.rs`.** `encode_full_jpeg` uses `JpegEncoder::new_with_quality(.., FULL_JPEG_QUALITY)`, then `set_exif_metadata` and `set_icc_profile` (both supported by the JPEG encoder in `image` 0.25.10), ignoring an `Unsupported` result. `encode_jpeg` and `make_derivatives` are unchanged.
- [ ] **Step 7: Verify** `cargo test -p pf-imaging` and `cargo test -p pf-imaging --no-default-features`, then the gate. Commit `feat(imaging): detect and decode HEIC, full-size JPEG with EXIF and ICC`.

---

### Task 3: pf-store: `converted` column

**Files:** create `crates/pf-store/migrations/004_heic.sql`; modify `src/{lib.rs,photos.rs,rows.rs}`, `tests/store.rs`.
**Placeholder lines only** (`converted: false` in struct literals so the workspace builds): `crates/pf-indexer/src/{lib.rs,worker.rs}`, `crates/pf-indexer/tests/indexer.rs`, `crates/pf-server/src/testing.rs`, `crates/pf-server/src/guest/tests.rs`.

- [ ] **Step 1: Failing tests** in `tests/store.rs`:
  - `converted_flag_round_trips` through `get_photo`, `get_shared_photo`, `list_photo_files`, `get_shared_photos_by_ids`.
  - `replacing_a_photo_takes_the_new_flag`.
  - `migration_4_adds_converted_and_clears_index_errors`: build a v3 database with a photo and an error row, reopen it, expect `converted == false` and zero errors.
- [ ] **Step 2: Implement.** Add the migration to `MIGRATIONS`. Add `converted` to the `INSERT`. Insert `converted` into `PHOTO_COLS` before the exclusion subquery and update `photo_from_row` indexes. Add it to the `list_photo_files` select.
- [ ] **Step 3:** add the placeholder lines, run the gate, commit `feat(store): photos.converted; retry recorded index errors once`.

---

### Task 5: pf-indexer: convert while indexing, clean up, self-heal

**Files:** `crates/pf-indexer/src/{worker.rs,manager.rs,scan.rs,lib.rs}`, `tests/indexer.rs`; `crates/pf-eval/tests/metrics.rs` (comment only).

- [ ] **Step 1: Test changes.**
  - `sample_set` writes `d.cr2` instead of `d.heic`, so every existing count stays valid.
  - Both builds: `unreadable_heic_is_one_error_row`. A file `x.heic` containing `"nope"` gives `errors == 1`.
  - Both builds: `missing_full_copy_is_regenerated`. Flip a PNG's row to `converted = 1` through the store with no copy on disk. A rescan re-indexes it once and the new row is `converted = 0`.
  - Both builds: `heic_unavailable_errors_are_retried`. Record an error row whose message contains `HEIC_UNAVAILABLE`, size and mtime matching. Assert the scan lists it as new when `heic_available()` and skips it otherwise.
  - HEIC builds only (skip with `pf_imaging::heic_compiled()`), using `include_bytes!("../../pf-imaging/tests/fixtures/rotated.heic")`:
    - `heic_is_indexed_with_a_full_copy`: `converted`, width and height 48x64, `full_copy_path` is a JPEG, thumb and preview exist, the source bytes and mtime are unchanged, and the photo folder contains only the source.
    - `heic_named_jpg_is_converted`.
    - `rescan_reuses_the_copy`: analyzer calls stay 0 and the copy's mtime is unchanged.
    - `changed_heic_replaces_the_copy`: the old id's copy is gone and the new one exists.
    - `removed_heic_removes_the_copy`.
- [ ] **Step 2: `worker.rs`.**
  - In the decode closure: `decode_photo`, drop the source bytes, `encode_full_jpeg` when `photo.heic` is `Some`, then `make_derivatives`. Return `(image, derivs, Option<Vec<u8>>)`.
  - A decode error is `Failure::Content`. An encode error is `Failure::Environment`.
  - `NewPhoto.converted = full.is_some()`.
  - `write_cache` also writes the copy to `<id>.jpg.tmp`, sets its mtime to `work.file.mtime_ms` (`File::set_modified`), then renames it.
  - `remove_cache_files` also removes `full_copy_path` and any `.tmp`.
- [ ] **Step 3: `scan.rs` and `manager.rs`.** `scan::diff` takes `redo: &dyn Fn(&PhotoFile) -> bool`. A known, unchanged photo for which it returns true goes to `changed`. The public `scan_diff` passes `|_| false`. `manager::scan` passes `|p| p.converted && !full_copy_path(cache_dir, event, p.id).is_file()`. An error row whose message contains `pf_imaging::HEIC_UNAVAILABLE` is stale when `pf_imaging::heic_available()`.
- [ ] **Step 4:** update the crate docs in `lib.rs`. In `pf-eval/tests/metrics.rs` reword the comment at line 292 to "a broken HEIC named .jpg". The assertion still holds in both builds.
- [ ] **Step 5:** gate, commit `feat(indexer): convert HEIC to a JPEG copy during indexing`.

---

### Task 6: Guest serving: the copy is the original

**Files:** `crates/pf-server/src/guest/{original.rs,images.rs,zip.rs,tests.rs}`, `crates/pf-server/src/testing.rs`.

These tests need no libheif. A "converted" photo is a row with `converted = true`, any JPEG at `full_copy_path`, and arbitrary bytes at the `.heic` path.

- [ ] **Step 1: `testing.rs`.** Add a fixture option `converted: bool`. When set, the helper writes `b"HEIC-SOURCE-BYTES"` at `rel_path` and a real JPEG at `full_copy_path`, and inserts the row with `converted: true`.
- [ ] **Step 2: Failing tests** in `guest/tests.rs`:
  - `converted_photo_downloads_as_jpeg`: `Content-Type: image/jpeg`, `filename="IMG_0001.jpg"` for `sub/IMG_0001.HEIC`, body equals the copy.
  - `misnamed_heic_never_serves_heic_bytes`: `rel_path` is `x.jpg`, converted. Neither the download nor the zip body contains `HEIC-SOURCE-BYTES`.
  - `zip_names_converted_photos_jpg`: entry `sub/IMG_0001.jpg`. With a real `sub/IMG_0001.jpg` also selected, the second entry is `sub/IMG_0001-<id>.jpg`.
  - `missing_copy_is_file_missing`: single download is 404 `file_missing`; the zip lists it in `MISSING.txt`.
  - `previews_mode_is_unchanged_for_converted_photos`.
  - In `original.rs` tests: `open_converted_refuses_a_link_out_of_the_cache`. `full/7.jpg` is a link (Unix) or `full` is a junction (Windows) pointing outside, and it is refused.
- [ ] **Step 3: `original.rs`.** Rename the inner API to a generic `open_under(folder, rel)`. Keep `open_original(photo_dir, rel_path)` as a wrapper. Add `open_converted(cache_dir, event, photo)`, which calls `open_under(&cache_dir.join(event.to_string()).join("full"), &format!("{photo}.jpg"))`. Every containment check now runs against the data-folder root, and the path has no user-controlled part. Update the module docs.
- [ ] **Step 4: `images.rs`.** In `send_download`, originals mode: if `photo.converted`, use `open_converted`, mime `image/jpeg`, `attachment(&with_jpg_ext(name))`. Otherwise use the existing branch.
- [ ] **Step 5: `zip.rs`.** Add `Source::Converted`. For a converted photo the name is `with_jpg_ext(&p.rel_path)` and it is opened with `open_converted`. The existing duplicate-name logic handles collisions. Update the module docs.
- [ ] **Step 6:** gate, commit `feat(guest): serve the JPEG copy of HEIC photos for downloads and zips`.

---

### Task 7: Packaging, Docker, CI, notices, `photofinder formats`

**Files:** `crates/photofinder/src/main.rs`, `scripts/build.ps1`, `scripts/package.ps1`, create `scripts/heic-dlls.ps1`, `docker/Dockerfile`, `.github/workflows/ci.yml`, create `THIRD-PARTY-NOTICES.md`.

- [ ] **Step 1: `photofinder formats`.** A new subcommand that prints `JPEG, PNG: yes` and `HEIC: yes (<heic_info>)`, or `HEIC: no (not included in this build)`, or `HEIC: no (no HEVC decoder found)`. Exit code 1 only for the last case. Also log the HEIC line once at server start. Add a clap parsing test.
- [ ] **Step 2: `scripts/heic-dlls.ps1`** defines `Copy-HeicDlls -Destination`. It copies `heif.dll` and `libde265.dll` from `$env:VCPKG_ROOT\installed\x64-windows\bin` and throws if `VCPKG_ROOT` is unset or a DLL is missing.
- [ ] **Step 3: `build.ps1`.** Add a `-NoHeic` switch that passes `--no-default-features`. After a normal build, call `Copy-HeicDlls` into `target\release`. The Playwright setup starts `target/release/photofinder.exe` directly, so the DLLs must sit next to it.
- [ ] **Step 4: `package.ps1`.**
  - Add `-NoHeic`, and call `Copy-HeicDlls` before the existing "copy every dll" loop, so `-SkipBuild` in CI works.
  - Copy C++ runtime DLLs imported by any shipped binary, not only the exe. `heif.dll` and `libde265.dll` are C++.
  - Copy `installed\x64-windows\share\{libheif,libde265}\copyright` to `licenses\libheif.txt` and `licenses\libde265.txt`, plus `THIRD-PARTY-NOTICES.md`.
  - Throw if any shipped file matches `x265|x264|aom`.
  - Run `photofinder.exe formats` from the package folder with `PATH` set to `System32` only. Require exit 0 and `HEIC: yes`.
  - Update the header comment.
- [ ] **Step 5: Dockerfile.** In the runtime stage, after the `ldd` check, add `RUN photofinder formats | tee /dev/stderr | grep -q "HEIC: yes"`. Comment the apt lines: libheif1 pulls the libde265 plugin, x265 is a Recommends and stays out, licence texts are in `/usr/share/doc/*/copyright`. Copy `THIRD-PARTY-NOTICES.md` to `/usr/share/doc/keepsake/`.
- [ ] **Step 6: CI.** In the Windows job add `cargo test -p pf-imaging --release --locked`, a real decode on MSVC. In the Linux job add the `--no-default-features` clippy and test pair. Optional and manually triggered: a `docker buildx build --platform linux/arm64` job.
- [ ] **Step 7: `THIRD-PARTY-NOTICES.md`.** List:
  - libheif (LGPL-3.0, strukturag, exact version, built from vcpkg tag `2026.10.16` port `libheif[core]`).
  - libde265 (LGPL-3.0).
  - libheif-rs and libheif-sys (MIT).
  - A statement that both libraries are separate files (`heif.dll`, `libde265.dll`, or the distro's `.so` packages) that the user may replace with their own build.
  - Where the licence texts are.
  - A pointer to the existing ONNX Runtime and model notes.
- [ ] **Step 8: Verify.** Run `pwsh scripts/package.ps1`, list the zip and confirm the two DLLs and `licenses\`. Run `docker build -f docker/Dockerfile -t photofinder:dev .` and `docker run --rm --entrypoint photofinder photofinder:dev formats`. Run the gate. Commit `build: ship libheif and libde265 with the Windows package and the Docker image`.

---

### Task 8: Smoke checklist

**Files:** `docs/smoke-test.md`.

- [ ] Add a section **H. iPhone photos (HEIC)** using two real iPhone photos (one portrait), one of them copied and renamed to `.jpg`:
  1. Index. The Indexing tab shows 0 errors and all three appear in the Photos tab, upright.
  2. Guest: the preview is upright and colours match the phone.
  3. Download one: the file is `IMG_xxxx.jpg`, opens in Windows Photos, upright, and "Date taken" is right.
  4. Zip of all three: every entry ends in `.jpg`, no `MISSING.txt`.
  5. The photo folder is byte-identical (same file list, sizes, dates).
  6. `data\cache\<event>\full\` holds three JPEGs. Rescan: nothing is re-indexed.
  7. Delete `full\`, rescan: the three are rebuilt.
  8. Delete one HEIC, rescan: its copy is gone.
  9. Don't share the HEIC, replace the file, rescan: still not shared.
  10. Run `dist\photofinder-windows-x64\photofinder.exe formats` on a PC without Visual Studio.
  11. Time 20 HEICs against 20 JPEGs of the same size and write both rates into the Facts block.
- [ ] Commit `docs: HEIC smoke steps`.

### Task 9: README and decision records

**Files:** `README.md`; `docs/superpowers/plans/2026-12-06-selfie-photo-finder.md` (lines 24 and 47, annotate "Superseded by 2026-12-06-heic-support.md").

- [ ] Line 34 becomes: `Supported photos: JPEG, PNG and HEIC/HEIF (iPhone). Camera RAW files are skipped.`
- [ ] Replace the troubleshooting entry at line 483 with **"iPhone (HEIC) photos"**:
  - Keepsake reads HEIC and makes a full-size JPEG copy of each one in `data\cache`.
  - Guests see and download the JPEG. The files in your photo folder are never changed.
  - The copies need disk space, roughly twice the size of the HEIC files.
  - RAW files are still skipped.
  - A HEIC that cannot be read is listed under the event's Indexing tab.
- [ ] "Index on your PC, serve from the VPS": the copies travel with the data folder.
- [ ] Docker section: the data volume holds the copies too.
- [ ] "Building from source": on Windows run `pwsh scripts/setup-libheif.ps1` once. On Debian or Ubuntu run `apt install libheif-dev libheif-plugin-libde265 pkg-config`. To build without HEIC use `cargo build --release -p photofinder --no-default-features` or `scripts/build.ps1 -NoHeic`. `photofinder formats` shows what a build can read.
- [ ] Add a short "Third-party licences" paragraph pointing at `THIRD-PARTY-NOTICES.md`, and a `formats` row in the command-line table.
- [ ] Run the stop-slop skill over the changed paragraphs. No em dashes. Commit `docs: HEIC is supported`.

---

## Memory and time

All figures here are estimates, not measurements.

- **Peak RAM per index worker** is libheif's RGB plane plus our copy of it plus its YUV planes. That is about 90 MB for 12 MP and about 360 MB for 48 MP, plus the encoded JPEG (5 to 25 MB). The JPEG path today peaks near 150 MB at 48 MP.
- **Default workers** are half the cores, capped at 16. A folder of 48 MP HEICs on 16 workers could reach about 6 GB. The existing `index_threads` setting is the control; mention it in the README if the smoke timing shows pressure.
- **1-CPU Oracle box (1 GB RAM):** one worker, so one 48 MP decode at a time on top of the face models. This may not fit. The README already recommends indexing on the PC and serving from the VPS. Serving a converted photo needs no libheif and no decode.
- **Time:** expect a 12 MP HEIC to cost roughly two to three times a 12 MP JPEG (HEVC decode plus one extra full-size JPEG encode). Smoke step H.11 records the real number.
- **Disk:** a 12 MP copy at quality 92 is about 4 to 7 MB, so 5,000 HEICs need roughly 25 to 35 GB in the data folder.

## Risks

- **MSVC link path.** `libheif-sys` on MSVC only knows vcpkg. If dynamic linking through `VCPKGRS_DYNAMIC` misbehaves, the plan stops at Task 1.
- **GPL leak.** One wrong vcpkg command pulls in x265. Guarded in the setup script and in `package.ps1`.
- **HEVC patents.** Shipping an HEVC decoder has patent-licensing implications separate from copyright. Many open-source projects ship libde265; the owner should know this before distributing binaries beyond personal use.
- **Untrusted input in C++.** libheif and libde265 now parse the owner's photo files. Guest uploads are kept away from them (Global Constraints).
- **Old libheif on CI.** Ubuntu noble has 1.17.6. Behaviour on unusual files may differ from 1.23 on Windows and Debian.
- **New photo id on self-heal.** A regenerated copy means a new photo id, so a guest's cached URLs for that photo 404 until their page refreshes. Same as a changed file today.
- **`.heic` file that is really a JPEG.** It is served as an original with a `.heic` name and an `image/heic` type. Rare, and no worse than a PNG named `.jpg` today.

## Not verified

- Nothing was compiled. `libheif-rs 3.0.0` with `v1_17` against vcpkg's libheif on MSVC is untested here.
- That `cargo test` finds `heif.dll` through the copy the `vcpkg` crate makes into `OUT_DIR`.
- The DLL names (`heif.dll`, `libde265.dll`) and their sizes.
- Which libheif version vcpkg tag `2026.10.16` contains. I read the port's feature list from vcpkg master (1.23.7).
- Ubuntu noble's `libheif1` dependency list, and which Ubuntu `ubuntu-latest` currently is.
- That trixie's `heif-enc` writes `irot` from the input's EXIF orientation. I read this in libheif master's `heif_enc.cc`.
- Fixture sizes.
- Whether `LibHeif` is `Sync`, and the exact layout libheif-rs returns for the Exif block (the 4-byte offset prefix is from the HEIF spec).
- How `image`'s JPEG encoder behaves with an oversized EXIF block.
- Whether `debian:trixie-slim` keeps `/usr/share/doc/*/copyright`.

### Critical Files for Implementation
- C:\Users\arnav\orca\projects\PhotoAI\crates\pf-imaging\src\decode.rs
- C:\Users\arnav\orca\projects\PhotoAI\crates\pf-indexer\src\worker.rs
- C:\Users\arnav\orca\projects\PhotoAI\crates\pf-server\src\guest\original.rs
- C:\Users\arnav\orca\projects\PhotoAI\scripts\package.ps1
- C:\Users\arnav\orca\projects\PhotoAI\Cargo.toml