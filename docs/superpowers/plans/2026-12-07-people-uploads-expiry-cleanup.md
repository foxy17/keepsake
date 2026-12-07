# People Groups, Guest Uploads, Link Expiry and Photo Cleanup Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every event gets its own settings for link expiry, guest uploads with an approval queue, people groups the couple can correct and share as links, and burst and bad-shot cleanup, all built on a new photo analysis stage whose signals the couple can see.

**Architecture:** Phase 1 adds typed per-event settings columns, an analysis stage inside the indexing worker (pure maths in a new `pf-analysis` crate, three optional ONNX models behind a `FaceGrader` trait), a backfill job that fills the new columns on existing rows without changing ids, link expiry checked on every guest request, and guest uploads that live in the data folder and reach the album as a second source under a reserved path prefix. Phase 2 adds a pure `pf-people` crate (kNN graph, gated DBSCAN, constraints, families), a regroup job, the People tab, person and family links, the guest family views and "Not me", and burst collapse and hiding in the existing list payloads. Each phase starts with one contract task so the parallel tasks after it never edit the same file.

**Tech Stack:** Rust workspace (axum 0.8, rusqlite, ort 2.0.0-rc.15, image, kamadak-exif), Preact + Vite + TypeScript + Vitest, Playwright. No new third-party Rust or npm dependency. Two new workspace crates: `pf-analysis`, `pf-people`.

**Spec:** `docs/superpowers/specs/2026-12-07-people-uploads-expiry-cleanup-design.md` (the authority). Research: `reports/Models for group and people photos.md`, `reports/Keepsake feature ideas.md`. House style: `docs/superpowers/plans/2026-12-07-tunnel-request-budget.md`.

## Global Constraints

- Integration branch `feat/photofinder`. Never touch `docs/images/**`.
- A task edits only the files in its **Files** block. Only Task 0 and Task 14 change `Cargo.toml`, `Cargo.lock`, crate manifests, migrations, `pf-core/src/{api,config,types,traits}.rs`, `web/shared/src/**`, the two `api.ts` and `mock.ts` files and the two route tables (`admin/mod.rs`, `guest/mod.rs` `router()`). `package.json` and `package-lock.json` do not change.
- New tests go in the task's own files (a `#[cfg(test)] mod tests` in the handler file, or a new file under `tests/`). `admin/tests.rs`, `guest/tests.rs` and `pf-store/tests/store.rs` are edited only where a task says so.
- Photo ids and face ids of already-indexed photos never change. The backfill fills columns on existing rows; it never inserts or deletes a photo or a face.
- Nothing is ever deleted from, or written to, the couple's photo folder. Docker keeps mounting it read-only. Hiding is reversible and per event.
- A score never removes a photo from a guest's own matches. In a guest's own matches a burst may collapse behind "+N similar"; nothing is hidden, and select-all and zip there include every frame.
- Cleanup never changes the access rule (`accessible_photo`): a hidden or collapsed photo is still opened by id exactly as today. People data widen it only through a live person or family link and a guest's own family selfies (pre-flight F16).
- Guests never get a list of people or faces. No guest route returns a person id, a person name (except the label of the link they entered through) or a face crop.
- No new per-photo guest request. Burst and hidden data ride in `GET /photos`. Uploads are capped at `UPLOADS_IN_FLIGHT_MAX = 4` server-wide and one per guest.
- Guest uploads are JPEG and PNG only, decided by content. Guest bytes never reach libheif: uploads are decoded only with `pf_imaging::decode_oriented`.
- The upload route's body limit is `UPLOAD_BODY_HARD_MAX` (96,000,000 bytes, under Cloudflare's 100 MB). Every other route keeps `MAX_REQUEST_BYTES` (12 MB).
- Nothing biometric is written to disk for guests: selfie and family-member embeddings live only in `GuestMemory`. "Not me" stores photo ids.
- No model or crate under AGPL or with a commercial-only licence. Every downloaded model has its licence recorded in `THIRD-PARTY-NOTICES.md`. Immich's algorithm is reimplemented from its documentation, never copied (its code is AGPL).
- Tier 3 models, aesthetic ranking, video, automatic naming and any cloud service are out.
- If the extra models are not downloaded, `eye_ratio`, `quality` and `smile` are NULL and every feature falls back to blur, pose and size.
- A face that is side-on or looking down has eyes "can't tell", never "closed".
- Expiry is checked on each request and never changes `status`. Locked and Closed keep their meaning and take precedence.
- All thresholds are constants in `pf_core::config` with the values in "Shared contract". They are research defaults, not calibrated on a wedding.
- Commit messages carry no `Co-Authored-By` or "Generated with" lines. README and guest-facing text use plain sentences and no em dashes.

## Review Focus

Failure modes the spec implies but does not spell out, most likely first. Each is pinned by a test in the task that owns the code.

1. **A phone sends a HEIC, or a HEIC renamed `.jpg`, or a video.** Refused with 415 and "Only JPEG and PNG photos can be added." before any decoder runs; nothing is left in the pending folder. (Task 7 `content_decides_the_type_not_the_name`.)
2. **An upload is cut off (guest locks the phone, signal drops).** No partial file stays, the guest's count is not used up, and the server-wide and per-guest slots are free again. (Task 7 `a_dropped_upload_leaves_nothing_behind`.)
3. **The link expires while guests are browsing, then the couple extends it.** A zip already streaming finishes; the next request is 410; after the extension the same cookie works again without re-entering. (Task 3 `extending_brings_sessions_back`, `a_zip_in_flight_finishes`.)
4. **A photo detects differently during the backfill than when it was indexed** (other detector model, changed file, one face fewer). Ids and embeddings stay; unmatched stored faces keep NULL signals; a changed or missing file is skipped and counted. (Task 9 `ids_and_embeddings_never_change`, `changed_or_missing_sources_are_skipped`.)
5. **The extra models are absent, half downloaded or fail their checksum.** Indexing and the backfill finish with NULL extras and a clear state in Settings; nothing waits on them. (Task 6 `a_failed_download_leaves_indexing_working`, Task 5 `without_a_grader_extras_are_null`.)
6. **Two cameras with different clocks, or photos with no EXIF time.** A file-time photo and an EXIF-time photo are never put in one burst, and a time gap alone never makes a burst. (Task 1 `time_alone_never_makes_a_burst`, `exif_and_file_times_do_not_mix`.)
7. **An upload's file name is hostile or awkward** (`..\..\x.jpg`, a 300-character name, an emoji, the same name from two guests). Stored and exported names are sanitised and unique; nothing lands outside the data or export folder. (Task 7 `names_are_sanitised_and_unique`, `export_never_leaves_the_destination`.)
8. **The owner approves while indexing, a rebuild or the backfill runs, or double-clicks Approve.** The file is indexed when the running job ends; the second click changes nothing. (Task 4 `start_when_free_waits_for_other_jobs`, Task 7 `approving_twice_is_one_approval`.)
9. **The owner merges two people while a regroup is computing.** The merge is kept; the regroup result built on the older state is thrown away and run again. (Task 19 `a_correction_during_regroup_is_not_lost`.)
10. **A photo of a corrected person is edited and re-indexed (new photo and face ids), or leaves and comes back.** The person, its name and its links find the face again by the stored embedding. (Task 19 `corrections_follow_a_reindexed_photo`.)
11. **A person link is opened after it was revoked, after its person was merged into another, or when "Person links allowed" is off.** Merged: the link shows the merged person. Revoked or off: 410 with a plain sentence, and its photos leave the visitor's allowed set at once. (Task 22 `a_link_follows_a_merge`, `a_dead_link_grants_nothing`.)
12. **A guest taps "Not me", then retakes the selfie or restarts the browser.** The photo stays out of their photos until they undo it. (Task 22 `not_me_survives_a_new_selfie`.)
13. **Every frame of a burst is hidden or not shared except one, or the best frame is not shared.** Guests see the best frame they are allowed to see; a burst never disappears whole. (Task 17 `a_burst_never_disappears_whole`.)
14. **Twins or siblings in one photo.** Two faces of one photo never end up in one person, also not through a chain of look-alike faces in other photos. (Task 15 `same_photo_faces_never_share_a_person`.)

---

## Rulings on points the spec leaves open

One line each. Where the spec says "left to the builder" the ruling is final for this plan; the others are flagged for the user.

| Point | Ruling |
|---|---|
| Migration split | 007 event settings, 008 analysis columns, 009 uploads (Task 0); 010 people, cleanup overrides, links (Task 14). |
| Settings shape | One nested DTO `EventFeatures` on `EventAdmin`, patched through `EventPatch.features`; typed columns on `events`. |
| "Extra models on/off" | Off by default. Turning it on downloads (28.4 MB) and loads them at once, no restart. They always run on CPU sessions. |
| Model sources | Pinned to a commit and verified by download on 2026-12-07 (table in "Shared contract"). |
| Eye contours from 2d106det | Points 33..=42 and 87..=96 are taken as the two eyes. This index range is from memory of InsightFace's layout and is **not verified**; Task 2 has a real-model test that proves or refutes it, and says what to do if it fails. |
| Main subject | By box area: `rel_size = area / largest area in the photo`; main when `rel_size >= bg_face_ratio` (default 0.33, slider 0.10 to 0.60). Derived at read time, not stored, so moving the slider needs no re-analysis. |
| Burst gap and hash distance | 5 s between consecutive photos; dHash Hamming distance at most 6 / 10 / 14 (Strict / Normal / Loose). |
| "Cleanup strictness" | Strict groups and hides least, Loose most (table in "Shared contract"). |
| Grouping strictness | Cosine 0.50 / 0.45 / 0.40 (Strict / Normal / Loose). |
| Clustering and families | Hand-written DBSCAN over an exact kNN graph, and hand-written Louvain. No new crate, so no licence to check. |
| "Couple removed" for families | People the owner marks "One of the couple"; until two are marked, the two people in the most photos. |
| Burst order | Bursts are found in capture-time order. Lists keep their order; a burst sits where its shown frame sorts. |
| `total` in `GET /photos` | Counts top-level tiles (after collapsing). `all_count` counts every frame. |
| Hidden vs access | Hiding is presentation only. A hidden photo opens by id like any shared photo. |
| Upload cap | Counts a guest's pending and approved uploads. Rejected ones do not count. |
| Upload size setting | 1 to 90 MB, default 40. |
| Approved upload path | `.keepsake-uploads/<guest id>-<name>/<upload id>-<file name>`. The scanner skips every entry whose name starts with a dot, so no real folder path can start with it. |
| Photo folder missing but uploads approved | Indexing is refused as today ("Photo folder not found"); uploads wait. |
| "Friendly page" after expiry | The guest page (a single-page app) shows "This album closed on <date in the guest's time zone>"; navigations to download and zip get the existing HTML refusal page; APIs get 410 `event_expired`. |
| Person link address | `/e/{slug}/?k=<token>`. The token is stored in clear so the couple can copy the link again; the event password is still required. |
| Link photo set | Shared photos where the person is a main subject. A family link is the union over its members. |
| "Add a family member" | Another selfie, as the spec says (the research's "pick a face from a photo" is not built). At most 6 members. |
| Labelled fixture set | Built by the fake analyzer from marker pixels (bursts, a blink, a blurry face), plus real-model checks on the sample event. There is no real photo of a blink with a known licence; the computer-use checkpoint covers that by eye. |
| Phone dock | The event page gets two more tabs (People, Uploads). The per-photo analysis panel lives in the Photos tab. |

---

## Pre-flight rulings (2026-12-08, binding; they override task text where they differ)

Full scan: `.superpowers/sdd/2026-12-07-people-uploads-expiry-cleanup/preflight.md`.

- **F1 (T8/T9):** `changing_the_background_ratio_regroups` moves from Task 8 to Task 9. Task 8 keeps the `recompute_cleanup` call.
- **F2 (T21/T25):** `changing_grouping_settings_asks_for_a_regroup` moves from Task 21 to Task 25. Task 25 gains `crates/pf-server/src/admin/events.rs`. The test asserts one definite outcome.
- **F3 (T14/T15/T16):** Task 14 adds `pub type PersonKey = i64;` to `pf-people/src/lib.rs`. Task 15 does not define it.
- **F4 (T19):** Task 19 gains `crates/pf-indexer/src/lib.rs`, for `mod people;`. `a_correction_during_regroup_is_not_lost` lives in a `#[cfg(test)] mod tests` inside `people.rs`, and the functions stay `pub(crate)`.
- **F5 (T5/T9):** the caller supplies `face_signals`' `rel_sizes`:
  - indexing passes sizes from its own boxes;
  - the backfill passes sizes computed over the stored boxes for the matched faces.
- **F6 (T5/T9):** `graded` is true when a grader was present and did not fail, even if no face was passed to it. Task 9's `the_backfill_grades_ungraded_photos_once_the_models_are_on` includes a faceless photo.
- **F7 (T0/T17):**
  - Task 0 fills `AdminPhoto.burst_id` and `hidden` from `PhotoRow`.
  - Task 17 gains `crates/pf-server/src/admin/events.rs` and fills `unhidden`.
- **F8 (T0/T14):** the contract tasks may touch any file where a struct literal gained a field, adding only that field with its neutral value.
- **F9 (T12/T13/T25):**
  - E2E asserts on the burst trio only: that copy's strip has exactly three frames and one "Best", and the filter lists at least 3.
  - Task 12 copies the sample photos with `preserveTimestamps`.
  - Task 13 records how many other bursts the sample event produces.
- **F10:** the background-ratio regroup test (now in Task 9) builds its two images by hand, with different patterns away from the corners, so their dHash distance is over 14.
- **F11:** a Locked event that has expired keeps 403 `event_locked` on `POST /enter`. A 410 applies to sessions of an expired Open or Locked event, and to `POST /enter` on an expired Open event.
- **F12:** tests with one definite expected result:
  - Task 17 only adds `collapse.rs` to the guard list.
  - Task 21's ambiguous test is gone (see F2).
  - Task 25 seeds its conditions: two extra photo sets that share people, and one blurred copy made in the test. Each flow then has one expected result.
- **F13 (T4/T5/T9/T19):** Task 4 creates `crates/pf-indexer/tests/common/mod.rs` with the `Env` helpers (plus `uploads_dir`). Tasks 5, 9 and 19 use `mod common;` and do not copy the helpers. `tests/indexer.rs` stays untouched.
- **F14:** a web task with new visible UI may create one CSS file next to each component it owns and import it there. No task edits an existing stylesheet. Task 24 builds its toast inside `Gallery.tsx`.
- **F15 (T10/T24):** every new gallery-menu entry also gets a control in the desktop header: Add your photos, Add a family member, Remove family members, Find my photos.
- **F16:** Global Constraint reworded (done above).
- **F17 (T10/T14):** Task 10 runs the 320 px smoke test before committing. If the dock overflows, Task 10 reports it, and Task 14 fixes it with shorter labels or a scrolling dock.
- **F18 small points:**
  - a. Empty-module re-exports use `#[allow(unused_imports)]`.
  - b. `safe_name` and `guest_folder` trim after cutting and prefix `_` to Windows reserved device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9). Both cases are tested in `names_are_sanitised_and_unique` (Task 7).
  - c. Task 17 adds `guest/uploads.rs` to `guest_code_uses_only_shared_photo_queries`.
  - d. `AnalysisPanel` formats an EXIF time in UTC and a file time in local time (Task 11).
  - e. Task 4 adds `#[doc(hidden)] pub fn waiting(&self, event: EventId) -> bool` to `IndexManager`.
  - f. Task 4 keeps `scan::diff`'s signature and merges the two listings in `manager.rs`.
  - g. Task 14 also bumps `exclusion_rev` on `bg_face_ratio`. Faces that become main subjects keep NULL extras, which is accepted and noted in the README.
  - h. Task 21's face-crop route handler lives in `admin/people.rs` and calls `faces::face_crop`.
  - i. `LinkList` (Task 23) polls `api.tunnel()` and joins `url` with `ShareLink.path`. When the tunnel is off it shows the path alone.

---

## Execution model

Each parallel task runs in its own git worktree and branch (`task/NN-name`) cut from `feat/photofinder` at the start of its wave. The orchestrator merges at the end of the wave and runs the gate. A fresh worktree needs `npm --prefix web ci` once. Set `PF_ASSETS_DIR=C:\Users\arnav\orca\projects\PhotoAI\assets` for every worker. At most 4 implementers run at once.

**Handing a task to an implementer:** give it the task's own section plus "Global Constraints", "Rulings" and the phase's "Shared contract".

**Wave gate** (on `feat/photofinder` after each merge; also what every task runs before its commit, narrowed to its crates while iterating):

```powershell
cargo fmt --all --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace
npm --prefix web run build; npm --prefix web test
```

Tests against the real models are `#[ignore = "needs assets: cargo xtask fetch-assets"]` and run with `cargo test -p <crate> -- --ignored`. Browser tests need the release binary: `pwsh scripts/build.ps1`, then `npm --prefix web/e2e test`.

### Waves

| Wave | Task | Depends on | Files owned |
|---|---|---|---|
| **Phase 1** | | | |
| 0 (alone) | 0 Phase 1 contract and plumbing | none | listed in Task 0 (the only Phase 1 task that touches manifests, migrations, DTOs, route tables, `web/shared`, `api.ts`, `mock.ts`) |
| 1 (4 parallel) | 1 Analysis maths | 0 | `crates/pf-analysis/**` |
| | 2 Extra models in the engine | 0 | `crates/pf-core/src/models.rs`, `crates/pf-inference/**`, `crates/xtask/src/main.rs`, `THIRD-PARTY-NOTICES.md` |
| | 3 Link expiry | 0 | `crates/pf-server/src/{expiry.rs,auth.rs}`, `crates/pf-server/src/guest/{enter,event,images,zip}.rs`, `web/guest/src/{app.tsx,screens/Landing.tsx,screens/Gallery.tsx,lib/closed.ts}` and their tests |
| | 4 Second source in the indexer | 0 | `crates/pf-indexer/src/{scan,worker,manager,rebuild}.rs`, `crates/pf-indexer/tests/sources.rs`, `crates/pf-server/src/admin/events.rs` |
| 2 (4 parallel) | 5 Analysis stage in indexing | 1, 4 | `crates/pf-imaging/src/{decode.rs,lib.rs}`, `crates/pf-indexer/src/{signals.rs,cleanup.rs,worker.rs,manager.rs,lib.rs}`, `crates/pf-indexer/tests/analysis.rs`, `crates/pf-store/src/analysis.rs`, `crates/pf-store/tests/analysis.rs` |
| | 6 Extra models in the app | 2 | `crates/pf-server/src/{models_task.rs,router.rs,config.rs}`, `crates/pf-server/src/admin/{models,settings}.rs`, `web/admin/src/screens/Settings.tsx`, `web/admin/src/components/ExtraModels.tsx` (+ test) |
| | 7 Guest uploads on the server | 3, 4 | `crates/pf-store/src/uploads.rs`, `crates/pf-store/tests/uploads.rs`, `crates/pf-server/src/{uploads.rs}`, `crates/pf-server/src/guest/{uploads,images,zip,original}.rs`, `crates/pf-server/src/admin/uploads.rs` |
| | 8 Event settings: validation and screen | 4 | `crates/pf-server/src/admin/events.rs`, `web/admin/src/components/{EventSettings.tsx,FeatureSettings.tsx,FeatureSettings.test.tsx}`, `web/admin/src/screens/Events.tsx`, `web/admin/src/lib/{format.ts,format.test.ts}` |
| 3 (3 parallel) | 9 Backfill job and analysis routes | 5 | `crates/pf-indexer/src/{analyse.rs,manager.rs,lib.rs}`, `crates/pf-indexer/tests/analyse.rs`, `crates/pf-store/src/analysis.rs`, `crates/pf-server/src/admin/{analysis,indexing,rebuild}.rs` |
| | 10 Uploads in the web apps | 7 | `web/guest/src/{lib/uploadQueue.ts,components/UploadSheet.tsx,screens/Gallery.tsx}`, `web/admin/src/{components/UploadsPanel.tsx,screens/EventDetail.tsx,screens/Log.tsx}` and their tests |
| | 11 Analysis panel | 0 (mock), 9 for the live check | `web/admin/src/components/{AnalysisPanel.tsx,AnalysePhotos.tsx,PhotosPanel.tsx,IndexPanel.tsx}` and their tests |
| 4 (alone) | 12 Phase 1 browser tests and docs | 1 to 11 | `web/e2e/tests/suite-phase1.spec.ts`, `docs/smoke-test.md`, `README.md`, `docker-compose.yml` (comments) |
| 5 (alone) | 13 Phase 1 checkpoint | 12 | none (verification only) |
| **Phase 2** | | | |
| 6 (alone) | 14 Phase 2 contract and plumbing | 13 | listed in Task 14 |
| 7 (4 parallel) | 15 Clustering | 14 | `crates/pf-people/src/{knn,cluster,pins,suggest}.rs`, `crates/pf-people/tests/cluster.rs` |
| | 16 Families | 14 | `crates/pf-people/src/families.rs`, `crates/pf-people/tests/families.rs` |
| | 17 Cleanup on the server | 14 | `crates/pf-store/src/cleanup.rs`, `crates/pf-store/tests/cleanup.rs`, `crates/pf-server/src/guest/{collapse.rs,photos.rs,tests/exclusion.rs}`, `crates/pf-server/src/admin/cleanup.rs` |
| | 18 People in the store | 14 | `crates/pf-store/src/people.rs`, `crates/pf-store/tests/people.rs` |
| 8 (4 parallel) | 19 Regroup job and live attach | 15, 16, 18 | `crates/pf-indexer/src/{people.rs,worker.rs,manager.rs,analyse.rs}`, `crates/pf-indexer/tests/people.rs`, `crates/pf-search/src/index.rs`, `crates/pf-search/tests/search.rs` |
| | 20 Cleanup in the web apps | 17 | `web/guest/src/{screens/Gallery.tsx,components/PhotoGrid.tsx,components/SimilarStack.tsx,lib/selection.ts}`, `web/admin/src/components/PhotosPanel.tsx` and their tests |
| | 21 People and links in the admin API | 18 | `crates/pf-server/src/admin/{people,links,events}.rs`, `crates/pf-server/src/faces.rs` |
| | 22 People on the guest API | 17, 18 | `crates/pf-server/src/guest/{mod.rs (not `router()`),enter,selfie,photos,family,link,not_me,event}.rs`, `crates/pf-server/src/guest/tests/exclusion.rs`, `crates/pf-server/src/guest_mem.rs` |
| 9 (2 parallel) | 23 People tab | 21 | `web/admin/src/components/{PeoplePanel,PersonPage,FamilyList,LinkList}.tsx` and their tests, `web/admin/src/components/People.css` |
| | 24 Guest family views, "Not me" and link landing | 20, 22 | `web/guest/src/{app.tsx,screens/Gallery.tsx,screens/Selfie.tsx,screens/Landing.tsx,components/Viewer.tsx}` and their tests |
| 10 (alone) | 25 Phase 2 browser tests and docs | 14 to 24 | `web/e2e/tests/suite-phase2.spec.ts`, `web/admin/src/components/FeatureSettings.tsx` (+ test), `docs/smoke-test.md`, `README.md` |
| 11 (alone) | 26 Phase 2 checkpoint | 25 | none |

No two tasks in a wave share a file. Files touched in more than one wave: `pf-indexer/src/{worker,manager}.rs` (4, 5, 19), `manager.rs` and `lib.rs` (9), `pf-store/src/analysis.rs` (5, 9), `admin/events.rs` (4, 8, 21), `guest/{images,zip}.rs` (3, 7), `guest/{enter,event}.rs` (3, 22), `guest/photos.rs` (17, 22), `Gallery.tsx` (3, 10, 20, 24), `app.tsx` and `Landing.tsx` (3, 24), `PhotosPanel.tsx` (11, 20), `guest/tests/exclusion.rs` (17, 22), `EventDetail.tsx` (10, 14), `FeatureSettings.tsx` (8, 25), `analyse.rs` (9, 19).

**Merge order inside a wave:** Rust tasks first in task order, then web tasks. Any order works.

---

## Phase 1 shared contract (final names)

### Constants, `pf_core::config` (Task 0)

```rust
/// Raised when the analysis stage changes what it stores; photos below it are "not analysed".
pub const ANALYSIS_VERSION: u32 = 1;
/// A face is a main subject when its box area is at least this share of the photo's largest face.
pub const BG_FACE_RATIO_DEFAULT: f32 = 0.33;
pub const BG_FACE_RATIO_MIN: f32 = 0.10;
pub const BG_FACE_RATIO_MAX: f32 = 0.60;
/// The extra models run only on main subjects whose box short side is at least this.
pub const GRADE_MIN_FACE_PX: u32 = 64;
/// Consecutive photos further apart than this are never one burst.
pub const BURST_GAP_SECS: i64 = 5;
/// Largest dHash Hamming distance inside a burst: [Strict, Normal, Loose].
pub const BURST_DHASH_MAX: [u32; 3] = [6, 10, 14];
/// "Same people in about the same places": cosine and box overlap (boxes as fractions of the photo).
pub const BURST_FACE_COS_MIN: f32 = 0.50;
pub const BURST_FACE_IOU_MIN: f32 = 0.30;
/// Eyes are "can't tell" beyond this yaw, or outside this pitch range.
pub const EYES_YAW_MAX: f32 = 0.35;
pub const EYES_PITCH_MIN: f32 = 0.30;
pub const EYES_PITCH_MAX: f32 = 0.70;
/// Eye opening (height / width of the eye contour): closed below, open above, "can't tell" between.
pub const EYE_CLOSED_BELOW: f32 = 0.14;
pub const EYE_OPEN_ABOVE: f32 = 0.22;
/// Laplacian variance of the aligned face at which a face counts as fully sharp.
pub const BLUR_SHARP_AT: f32 = 120.0;
/// Laplacian variance below which a face is severely blurred: [Strict, Normal, Loose].
pub const BLUR_SEVERE_BELOW: [f32; 3] = [15.0, 25.0, 40.0];
/// Weights of a face's score: quality, eyes, smile, sharpness.
pub const SCORE_WEIGHTS: [f32; 4] = [0.40, 0.25, 0.15, 0.20];
/// Taken off a photo's score when any main subject's eyes are closed.
pub const SCORE_BLINK_PENALTY: f32 = 0.35;
/// A burst frame is hidden when it has a fault and scores this far below the best: [Strict, Normal, Loose].
pub const HIDE_MARGIN: [f32; 3] = [0.35, 0.25, 0.15];
/// The backfill gives a new detection's signals to the stored face it overlaps at least this much.
pub const BACKFILL_IOU_MIN: f32 = 0.5;

/// First part of the stored path of an approved guest upload. The scanner skips names that
/// start with a dot, so no file in a photo folder can have a path that starts like this.
pub const UPLOAD_PREFIX: &str = ".keepsake-uploads/";
pub const UPLOAD_MAX_COUNT_DEFAULT: u32 = 50;
pub const UPLOAD_MAX_COUNT_LIMIT: u32 = 500;
pub const UPLOAD_MAX_MB_DEFAULT: u32 = 40;
pub const UPLOAD_MAX_MB_LIMIT: u32 = 90;
/// Body limit of the upload route. Cloudflare's free plan refuses bodies over 100 MB.
pub const UPLOAD_BODY_HARD_MAX: usize = 96_000_000;
/// Uploads being received at once, server-wide. Each holds one tunnel slot for its whole transfer.
pub const UPLOADS_IN_FLIGHT_MAX: usize = 4;
```

### Extra model files, `pf_core::models` (Task 2 adds them; verified 2026-12-07 by downloading each URL and hashing it)

| Const | `name` | `url` | `sha256` | `size` | Licence |
|---|---|---|---|---|---|
| `LANDMARK_2D106` | `2d106det.onnx` | `https://huggingface.co/public-data/insightface/resolve/33c1063c49c785b7652d3fd529f86fa4f149392b/models/buffalo_l/2d106det.onnx` | `f001b856447c413801ef5c42091ed0cd516fcd21f2d6b79635b1e733a7109dbf` | 5,030,888 | InsightFace, non-commercial research (already accepted) |
| `EDIFFIQA_TINY` | `ediffiqa_tiny_jun2024.onnx` | `https://huggingface.co/opencv/face_image_quality_assessment_ediffiqa/resolve/4fce5f6a5438b55a9f996a4e02164b63b849c587/ediffiqa_tiny_jun2024.onnx` | `9426c899cc0f01665240cb7d9e7f98e18e24e456c178326c771a43da289bfc6a` | 7,272,678 | CC-BY-4.0 (OpenCV Zoo; the repo's `LICENSE` file) |
| `HSEMOTION_B0` | `enet_b0_8_va_mtl.onnx` | `https://raw.githubusercontent.com/sb-ai-lab/EmotiEffLib/af833487321c3efdcb1768a91a6c656a1986fdf6/models/affectnet_emotions/onnx/enet_b0_8_va_mtl.onnx` | `c43e056ad388d4a8dc911832b8291435b2af537f967e5870ebd731574ec7e812` | 16,049,834 | Code Apache-2.0; weights carry no stated licence, trained on AffectNet (research-only) |

If a URL stops answering, the implementer does not substitute another file: fetch the same file name from another mirror, check it against the sha256 above, and only then change the URL.

### Types and traits, `pf_core` (Task 0)

```rust
// types.rs
pub struct AnalyzedFace {
    pub bbox: BBox, pub det_score: f32, pub embedding: Vec<f32>,
    /// Left eye, right eye, nose tip, left and right mouth corner, in pixels of the image passed in.
    pub landmarks: [[f32; 2]; 5],
    /// L2 norm of the embedding before it was normalised.
    pub norm: f32,
    /// Laplacian variance of the 112x112 aligned crop (higher is sharper).
    pub blur: f32,
}
/// What the extra models say about one face. `None` = not run, or not sure.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceExtras { pub eye_ratio: Option<f32>, pub quality: Option<f32>, pub smile: Option<f32> }
/// Everything the analysis stage stores for one face.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceSignals {
    pub landmarks: [[f32; 2]; 5], pub norm: f32,
    /// Box area divided by the area of the photo's largest face (1.0 for the largest).
    pub rel_size: f32,
    pub blur: f32, pub roll: f32, pub yaw: f32, pub pitch: f32,
    pub extras: FaceExtras,
}
/// What the analysis stage stores for one photo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhotoSignals {
    /// Seconds. From EXIF DateTimeOriginal (as written, no time zone) or the file's modified time.
    pub taken_at: i64, pub taken_exif: bool, pub dhash: u64,
    /// The extra models were loaded when this photo was analysed.
    pub graded: bool,
}

// traits.rs
pub trait FaceGrader: Send + Sync {
    /// Eyes, quality and smile for the listed faces of `img` (box and landmarks in `img`
    /// pixels). One result per face, in order.
    fn grade(&self, img: &image::RgbImage, faces: &[(BBox, [[f32; 2]; 5])]) -> Result<Vec<FaceExtras>>;
}
/// Empty until the extra models are loaded; emptied again when they are switched off.
pub type GraderSlot = std::sync::Arc<std::sync::RwLock<Option<std::sync::Arc<dyn FaceGrader>>>>;

// sources.rs (new)
/// `<data>/uploads/<event>/pending` and `.../approved`.
pub fn pending_dir(uploads_dir: &Path, event: EventId) -> PathBuf;
pub fn approved_dir(uploads_dir: &Path, event: EventId) -> PathBuf;
/// The folder a stored `rel_path` lives under and its path below that folder: the approved
/// uploads folder for a path that starts with `UPLOAD_PREFIX`, else `photo_dir`.
pub fn resolve<'a>(photo_dir: &Path, uploads_dir: &Path, event: EventId, rel_path: &'a str) -> (PathBuf, &'a str);
pub fn is_upload(rel_path: &str) -> bool;
```

Fake models (`pf_core::fake`, Task 0), so every test runs without ONNX. `FakeAnalyzer` now also fills `landmarks` (the ArcFace template scaled into the box), `norm = 20.0` and `blur`. A face may carry a marker: the pixel at `(bbox.x, h - 1)` equal to `[1, 2, 3]` means the pixel to its right holds `[blur, eyes, smile]`. Then `blur = byte as f32`; `FakeGrader` returns `eye_ratio = eyes as f32 / 255.0 * 0.5`, `smile = smile as f32 / 255.0`, `quality = blur as f32 / 255.0`. Without the marker: `blur = 100.0`, `eye_ratio = 0.30`, `smile = 0.5`, `quality = 0.8`. `pf_core::testing::write_signal_png(path, w, h, left, right, left_sig: Option<[u8; 3]>, right_sig: Option<[u8; 3]>)` writes such a fixture.

### DTOs, `pf_core::api` (Task 0; same derives and `#[ts(export)]` as the neighbours, enums `snake_case`)

```rust
pub enum Strictness { Strict, Normal, Loose }          // impl Strictness { pub const fn idx(self) -> usize }  0, 1, 2
pub enum CleanupMode { Off, Collapse, CollapseHide }
pub enum EyeState { Open, Closed, Unknown }

/// Per-event settings. Times are Unix seconds; `None` = not set.
pub struct EventFeatures {
    pub expires_at: Option<i64>, pub downloads_until: Option<i64>,
    pub people_enabled: bool, pub people_strictness: Strictness, pub bg_face_ratio: f32,
    pub guest_family: bool, pub person_links: bool,
    pub cleanup: CleanupMode, pub cleanup_strictness: Strictness,
    pub uploads_enabled: bool, pub upload_max_count: u32, pub upload_max_mb: u32, pub uploads_until: Option<i64>,
}
// impl Default: None, None, true, Normal, 0.33, true, true, Collapse, Normal, false, 50, 40, None
/// Every field optional; the three times use the `double_option` pattern of `cover_photo_id`
/// (absent = keep, null = clear).
pub struct EventFeaturesPatch { /* same names */ }

pub struct EventAdmin { /* existing */ pub features: EventFeatures,
    #[ts(optional)] pub pending_uploads: Option<u32>, #[ts(optional)] pub unanalysed_count: Option<u32> }
pub struct EventPatch { /* existing */ #[ts(optional)] pub features: Option<EventFeaturesPatch> }

pub struct EventPublic { /* existing; all four optional and omitted when None */
    pub expires_at: Option<i64>, pub expired: Option<bool>, pub downloads_closed: Option<bool>, pub uploads_open: Option<bool> }

pub enum PhotoFilter { All, Shared, Excluded, InBurst, Hidden }
pub struct AdminPhoto { /* existing */ #[ts(optional)] pub burst_id: Option<i64>, #[ts(optional)] pub hidden: Option<bool> }

pub struct FaceAnalysis { pub face_id: i64, /* box as fractions of the photo */ pub x: f32, pub y: f32, pub w: f32, pub h: f32,
    pub det_score: f32, pub analysed: bool, pub rel_size: f32, pub main_subject: bool, pub blur: f32,
    pub roll: f32, pub yaw: f32, pub pitch: f32, pub eyes: EyeState,
    pub eye_ratio: Option<f32>, pub quality: Option<f32>, pub smile: Option<f32>, pub score: Option<f32> }
pub struct BurstFrame { pub photo_id: i64, pub score: Option<f32>, pub best: bool, pub hidden: bool }
pub struct PhotoAnalysis { pub photo_id: i64, pub rel_path: String, pub analysed: bool, pub graded: bool,
    pub taken_at: Option<i64>, pub taken_exif: bool, pub dhash: Option<String> /* 16 hex digits */,
    pub score: Option<f32>, pub hidden: bool, pub faces: Vec<FaceAnalysis>,
    /// Every frame of this photo's burst in capture order, this photo included; empty when it is in none.
    pub burst: Vec<BurstFrame> }

pub enum UploadStatus { Pending, Approved, Rejected }
pub struct UploadAdmin { pub id: i64, pub guest_id: i64, pub guest_name: String, pub file_name: String,
    pub bytes: u64, pub width: u32, pub height: u32, pub status: UploadStatus, pub created_at: i64 }
pub struct UploadPage { pub items: Vec<UploadAdmin>, pub total: u32, pub next_offset: Option<u32>, pub pending_count: u32 }
pub struct UploadDecisionRequest { pub ids: Vec<i64>, pub approve: bool }
pub struct UploadDecision { pub changed: u32, pub pending_count: u32 }
pub struct UploadExportRequest { pub dest: String }
pub struct UploadExport { pub copied: u32, pub skipped: u32, pub dest: String }
pub struct GuestUploads { pub open: bool, pub used: u32, pub limit: u32, pub max_bytes: u64 }
pub struct UploadReceipt { pub id: i64, pub used: u32, pub limit: u32 }

pub enum LogKind { /* existing */ Upload }     // detail {"upload_id": n, "name": "IMG_1.jpg", "bytes": n}
pub struct GlobalSettings { /* existing */ pub extra_models: bool }
pub struct GlobalSettingsPatch { /* existing */ #[ts(optional)] pub extra_models: Option<bool> }
pub struct ExtrasStatus { pub enabled: bool, pub state: ModelsState, pub files: Vec<ModelFileStatus>,
    pub total_bytes: u64, pub error: Option<String> }
pub struct ModelsStatus { /* existing */ #[ts(optional)] pub extras: Option<ExtrasStatus> }
```

The backfill reuses `RebuildStatus`, `RebuildCommand`, `RebuildAction` and `RebuildState` unchanged.

### Database (Task 0)

```sql
-- 007_event_settings.sql
ALTER TABLE events ADD COLUMN expires_at INTEGER;
ALTER TABLE events ADD COLUMN downloads_until INTEGER;
ALTER TABLE events ADD COLUMN people_enabled INTEGER NOT NULL DEFAULT 1;
ALTER TABLE events ADD COLUMN people_strictness TEXT NOT NULL DEFAULT 'normal';
ALTER TABLE events ADD COLUMN bg_face_ratio REAL NOT NULL DEFAULT 0.33;
ALTER TABLE events ADD COLUMN guest_family INTEGER NOT NULL DEFAULT 1;
ALTER TABLE events ADD COLUMN person_links INTEGER NOT NULL DEFAULT 1;
ALTER TABLE events ADD COLUMN cleanup TEXT NOT NULL DEFAULT 'collapse';
ALTER TABLE events ADD COLUMN cleanup_strictness TEXT NOT NULL DEFAULT 'normal';
ALTER TABLE events ADD COLUMN uploads_enabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE events ADD COLUMN upload_max_count INTEGER NOT NULL DEFAULT 50;
ALTER TABLE events ADD COLUMN upload_max_mb INTEGER NOT NULL DEFAULT 40;
ALTER TABLE events ADD COLUMN uploads_until INTEGER;

-- 008_analysis.sql  (every new column is NULL / 0 for rows indexed before this change)
ALTER TABLE photos ADD COLUMN taken_at INTEGER;
ALTER TABLE photos ADD COLUMN taken_exif INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN dhash INTEGER;                       -- the u64 stored as i64, bit for bit
ALTER TABLE photos ADD COLUMN analysis_ver INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN graded INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN burst_id INTEGER;                    -- smallest photo id of the burst
ALTER TABLE photos ADD COLUMN burst_best INTEGER NOT NULL DEFAULT 0;
ALTER TABLE photos ADD COLUMN photo_score REAL;
ALTER TABLE photos ADD COLUMN auto_hidden INTEGER NOT NULL DEFAULT 0;
CREATE INDEX photos_burst ON photos(event_id, burst_id);
ALTER TABLE faces ADD COLUMN lm BLOB;                              -- 10 little-endian f32
ALTER TABLE faces ADD COLUMN emb_norm REAL;
ALTER TABLE faces ADD COLUMN rel_size REAL;
ALTER TABLE faces ADD COLUMN blur REAL;
ALTER TABLE faces ADD COLUMN roll REAL;
ALTER TABLE faces ADD COLUMN yaw REAL;
ALTER TABLE faces ADD COLUMN pitch REAL;
ALTER TABLE faces ADD COLUMN eye_ratio REAL;
ALTER TABLE faces ADD COLUMN quality REAL;
ALTER TABLE faces ADD COLUMN smile REAL;

-- 009_uploads.sql
CREATE TABLE uploads (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  guest_id INTEGER NOT NULL, guest_name TEXT NOT NULL,
  file_name TEXT NOT NULL,            -- sanitised name the guest's file had
  ext TEXT NOT NULL CHECK (ext IN ('jpg', 'png')),
  file_size INTEGER NOT NULL, width INTEGER NOT NULL, height INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected')),
  rel_path TEXT,                      -- set on approval: UPLOAD_PREFIX || ...
  created_at INTEGER NOT NULL, decided_at INTEGER);
CREATE INDEX uploads_event_status ON uploads(event_id, status, id);
CREATE INDEX uploads_guest ON uploads(guest_id, status);
```

`pf_store` plumbing (Task 0): `EventRow.features: EventFeatures`; `EventUpdate.features: Option<EventFeaturesPatch>`; `EventCounts { .., pending_uploads: u32, unanalysed: u32 }` (`unanalysed` = photos with `analysis_ver < ANALYSIS_VERSION`); `NewFace { .., signals: Option<FaceSignals> }` and `NewPhoto { .., analysis: Option<PhotoSignals> }`, both now `#[derive(Default)]`; `insert_photo` writes the new columns (and `analysis_ver = ANALYSIS_VERSION` when `analysis` is `Some`); `filter_sql` handles `InBurst` (`burst_id IS NOT NULL`) and `Hidden` (`auto_hidden = 1`); `PhotoRow { .., burst_id: Option<PhotoId>, auto_hidden: bool }`; `log_kind_str`/`parse_log_kind` know `upload`; empty modules `analysis.rs` and `uploads.rs` with `pub use` lines in `lib.rs`.

### Files on disk

```
<data>/uploads/<event>/pending/<upload id>.<ext>          the guest's file, exactly as sent
<data>/uploads/<event>/pending/<upload id>.thumb.jpg      400 px thumbnail for the queue
<data>/uploads/<event>/pending/<random>.part              while receiving
<data>/uploads/<event>/approved/<guest id>-<name>/<upload id>-<file name>
```

An approved file's `photos.rel_path` is `UPLOAD_PREFIX` + its path below `approved/`, with forward slashes.

### `pf_indexer` (who fills what)

```rust
pub struct IndexerDeps { /* existing */ pub uploads_dir: PathBuf, pub grader: GraderSlot }   // Task 0

impl IndexManager {
    /// Task 4. Indexes `event` as soon as nothing else is running on it: starts now, or asks a
    /// running indexing job for one more pass, or waits for a rebuild or backfill to end.
    pub fn start_when_free(self: &Arc<Self>, event: EventId);
    /// Task 9. Starts the backfill; a no-op if one is running. `Err(Invalid("indexing_running"))`,
    /// `Err(Invalid("rebuild_running"))`, `Err(Invalid("models_not_ready"))`, `Err(NotFound)`.
    pub fn analyse(self: &Arc<Self>, event: EventId) -> Result<()>;
    pub fn cancel_analysis(&self, event: EventId);
    pub fn analysis_status(&self, event: EventId) -> RebuildStatus;
    // `start` and `rebuild` additionally return `Err(Invalid("analysis_running"))` (Task 9).
}
/// Task 0 adds it as a no-op returning `Ok(())`; Task 5 fills it. Recomputes the event's bursts,
/// photo scores, best frames and hidden flags from the stored signals. Blocking.
pub fn recompute_cleanup(store: &Store, event: EventId) -> Result<()>;
```

### HTTP

Guest (`/e/{slug}/api`):

| Route | Auth | Response |
|---|---|---|
| `GET /event` | none | `EventPublic`, now with `expires_at`, `expired`, `downloads_closed`, `uploads_open` |
| every route that takes a session, and `POST /enter`, once the link has expired (event Open or Locked) | n/a | 410 `{"error":"event_expired","message":"This album has closed."}` |
| `GET /photos/{id}/download`, `POST /zip` once downloads have closed | session | 403 `downloads_closed`, message `Downloads for this album have closed.` (the HTML refusal page for navigations) |
| `GET /uploads` | session | `GuestUploads` |
| `POST /uploads` (multipart, one part named `photo` with a file name) | session | 201 `UploadReceipt`; 403 `uploads_off`; 403 `uploads_closed`; 409 `upload_limit`; 413 `too_large`; 415 `unsupported_type`; 422 `bad_image`; 429 `busy` with `Retry-After` |

Admin (`/admin/api`, admin session):

| Route | Body | Response |
|---|---|---|
| `GET`/`PATCH /events/{id}`, `GET /events` | `EventPatch` | `EventAdmin` with `features`, `pending_uploads`, `unanalysed_count` |
| `GET /events/{id}/photos?filter=in_burst\|hidden` | none | `AdminPhotoPage`, items with `burst_id`, `hidden` |
| `GET /events/{id}/photos/{pid}/analysis` | none | `PhotoAnalysis` |
| `GET /events/{id}/photos/{pid}/preview` | none | the cached preview JPEG |
| `GET /events/{id}/analysis` | none | `RebuildStatus` |
| `POST /events/{id}/analysis` | `RebuildCommand` | `RebuildStatus`; 409 `indexing_running`, `rebuild_running`, `models_not_ready` |
| `POST /events/{id}/index` or `/rebuild` with `start` during a backfill | as today | 409 `analysis_running`, message `Photos are being analysed. Wait for that to finish, or stop it.` |
| `GET /events/{id}/uploads?status=&offset=&limit=` | none | `UploadPage` (default status `pending`, oldest first) |
| `GET /events/{id}/uploads/{uid}/thumb` | none | JPEG |
| `POST /events/{id}/uploads/decide` | `UploadDecisionRequest` | `UploadDecision` |
| `POST /events/{id}/uploads/export` | `UploadExportRequest` | `UploadExport`; 422 `folder_not_found` |
| `GET /models` | none | `ModelsStatus` with `extras` |
| `GET`/`PATCH /settings` | `GlobalSettingsPatch` | `GlobalSettings` with `extra_models` |

### Web (Task 0 adds the methods to both `api.ts` files and their mocks)

```ts
// web/admin/src/api.ts, AdminApi
analysisStatus(id: number): Promise<RebuildStatus>;
analysisCommand(id: number, action: RebuildAction): Promise<RebuildStatus>;
photoAnalysis(id: number, photoId: number): Promise<PhotoAnalysis>;
photoPreviewUrl(id: number, photoId: number): string;
uploads(id: number, q?: { status?: UploadStatus; offset?: number; limit?: number }): Promise<UploadPage>;
uploadThumbUrl(id: number, uploadId: number): string;
decideUploads(id: number, ids: number[], approve: boolean): Promise<UploadDecision>;
exportUploads(id: number, dest: string): Promise<UploadExport>;

// web/guest/src/api.ts, GuestApi
uploads(): Promise<GuestUploads>;
/** One photo. Rejects with ApiError; `onProgress` gets bytes sent and total. */
uploadPhoto(file: Blob, name: string, opts?: { signal?: AbortSignal; onProgress?: (sent: number, total: number) => void }): Promise<UploadReceipt>;

// web/shared/src/features.ts, exported from index.ts
export const DEFAULT_FEATURES: EventFeatures;   // the same values as Rust's Default (a contract test compares them)
```

---

# Phase 1

## Wave 0

### Task 0: Phase 1 contract and plumbing

**Depends on:** none.

**Context.** Later tasks run in parallel and must not edit the same files, so everything they share is added here: constants, types, DTOs, three migrations, the store's row plumbing, the fake models, every new route with a placeholder handler, the web API methods and mocks, and the empty crates and modules later tasks fill. Nothing a guest or owner can use changes in this task; every new route answers 501.

**Files:**
- Modify: `Cargo.toml` (workspace deps `pf-analysis`, `pf-people`), `Cargo.lock`
- Create: `crates/pf-analysis/{Cargo.toml,src/lib.rs}`, `crates/pf-people/{Cargo.toml,src/lib.rs}` (each: `pf-core` and `image` as needed, an empty documented `lib.rs`)
- Modify: `crates/pf-indexer/Cargo.toml` and `crates/pf-server/Cargo.toml` (add `pf-analysis`)
- Modify: `crates/pf-core/src/{config.rs,types.rs,traits.rs,api.rs,fake.rs,testing.rs,lib.rs}`; create `crates/pf-core/src/sources.rs`; modify `crates/pf-core/tests/{contract.rs,fake.rs}`
- Create: `crates/pf-store/migrations/{007_event_settings,008_analysis,009_uploads}.sql`, `crates/pf-store/src/{analysis.rs,uploads.rs}` (module docs only); modify `crates/pf-store/src/{lib.rs,rows.rs,events.rs,photos.rs}`, `crates/pf-store/tests/store.rs`
- Modify: `crates/pf-inference/src/engine.rs` (fill `landmarks`; `norm: 0.0`, `blur: 0.0` until Task 2)
- Modify: `crates/pf-indexer/src/lib.rs` (`IndexerDeps` fields, `recompute_cleanup` no-op), `crates/pf-indexer/src/worker.rs` (`..Default::default()` on the two literals, `signals: None`, `analysis: None`), and the `IndexerDeps`, `NewPhoto`, `NewFace` literals in `crates/pf-indexer/tests/*.rs`
- Modify: `crates/pf-server/src/state.rs` (`pub grader: GraderSlot`, `pub extras: Arc<ModelsTracker>`, `pub upload_gate: Arc<UploadGate>`, `pub fn uploads_dir(&self) -> PathBuf` = `<data>/uploads`; `AppState::new` hands the same `grader` slot and `uploads_dir` to `IndexerDeps`), `crates/pf-server/src/lib.rs`
- Create: `crates/pf-server/src/uploads.rs` (`pub struct UploadGate; impl UploadGate { pub fn new() -> Arc<Self> }`), `crates/pf-server/src/expiry.rs` (module doc only), `crates/pf-server/src/guest/uploads.rs`, `crates/pf-server/src/admin/{analysis,uploads}.rs`
- Modify: `crates/pf-server/src/guest/mod.rs` and `crates/pf-server/src/admin/mod.rs` (the new routes), `crates/pf-server/src/admin/events.rs` (`to_admin` fills `features`, `pending_uploads`, `unanalysed_count`; `patch` passes `features` through unchecked), `crates/pf-server/src/admin/settings.rs` (`extra_models: false`), `crates/pf-server/src/config.rs` (`keys::EXTRA_MODELS = "extra_models"`), `crates/pf-server/src/admin/tests.rs` (rows for the new routes in `every_route_requires_admin_session`), `crates/pf-server/src/{testing.rs,guest/tests.rs}` (literals only)
- Create: `web/shared/src/features.ts`; regenerate `web/shared/src/generated/`; modify `web/shared/src/index.ts`
- Modify: `web/admin/src/{api.ts,mock.ts}`, `web/guest/src/{api.ts,mock.ts}`
- Create: `web/admin/src/components/{UploadsPanel.tsx,AnalysisPanel.tsx,AnalysePhotos.tsx,ExtraModels.tsx,FeatureSettings.tsx}` and `web/guest/src/components/UploadSheet.tsx`, each exporting its component with final props and returning `null`

**Interfaces:** Produces everything under "Phase 1 shared contract" except the bodies named there as another task's.

Placeholder handlers: each new route is registered with its final path and method. A new admin handler takes `AdminSession` first and returns `ApiError::new(StatusCode::NOT_IMPLEMENTED, "not_implemented", "Not built yet.")`. `POST /uploads` is registered as `.route("/uploads", get(uploads::info).post(uploads::receive).layer(DefaultBodyLimit::max(UPLOAD_BODY_HARD_MAX)))`. Both guest upload handlers take `GuestSession` first.

Component props (final): `UploadsPanel({ event, onChange })`, `AnalysisPanel({ event, photoId, onClose })`, `AnalysePhotos({ event, onFinished })`, `ExtraModels({ settings, onChange })`, `FeatureSettings({ event, patch, fb })` with `patch` and `fb` typed as in `EventSettings.tsx`; `UploadSheet({ api, onClose, onSessionError })`.

- [ ] **Step 1 (tests first).** `crates/pf-core/tests/contract.rs`:
  - `feature_defaults_match_the_spec`: `EventFeatures::default()` equals the literal in "DTOs"; its JSON has `"cleanup":"collapse"`, `"people_strictness":"normal"`, `"uploads_enabled":false`, `"upload_max_count":50`, `"upload_max_mb":40`, `"bg_face_ratio":0.33` and `null` for the three times.
  - `feature_defaults_are_the_same_in_rust_and_web`: `include_str!("../../../web/shared/src/features.ts")` contains, for every field, `<name>: <json value>` built with `format!` from `EventFeatures::default()`.
  - `feature_patch_tells_null_from_absent`: `{"expires_at":null}` parses to `expires_at: Some(None)`; `{}` to `None`; `{"expires_at":5}` to `Some(Some(5))`.
  - `new_optional_fields_are_omitted`: an `EventPublic` with the four new fields `None` serialises without those keys; `ModelsStatus { extras: None, .. }` without `extras`.
  - `strictness_and_limits`: `Strictness::Strict.idx() == 0`, `Loose.idx() == 2`; `UPLOAD_BODY_HARD_MAX < 100_000_000`; `UPLOAD_MAX_MB_LIMIT as usize * 1024 * 1024 < UPLOAD_BODY_HARD_MAX`; `BURST_DHASH_MAX`, `BLUR_SEVERE_BELOW` rise and `HIDE_MARGIN` falls from Strict to Loose; `EYE_CLOSED_BELOW < EYE_OPEN_ABOVE`.
  - `upload_prefix_is_a_hidden_folder`: `UPLOAD_PREFIX` starts with `.` and ends with `/`.
- [ ] **Step 2.** `crates/pf-core/src/sources.rs` tests: `resolve(Path::new("P"), Path::new("U"), 7, "a/b.jpg")` is `("P", "a/b.jpg")`; with `".keepsake-uploads/3-asha/9-x.jpg"` it is `(U/7/approved, "3-asha/9-x.jpg")`; `is_upload` agrees; `pending_dir(U, 7)` is `U/7/pending`.
- [ ] **Step 3.** `crates/pf-core/tests/fake.rs`: `fake_faces_carry_landmarks_and_defaults` (landmarks inside the box, left eye left of right eye, `norm == 20.0`, `blur == 100.0`); `markers_set_the_signals` (a `write_signal_png` face with `[30, 0, 255]` has `blur == 30.0`; `FakeGrader` gives `eye_ratio == 0.0`, `smile == 1.0`, `quality` about 0.118; an unmarked face gives 0.30, 0.5, 0.8); existing fake tests unchanged.
- [ ] **Step 4.** `crates/pf-store/tests/store.rs`:
  - `a_new_event_has_default_features`; `features_round_trip` (patch every field, read back; `expires_at: Some(None)` clears).
  - `old_rows_read_back_with_null_signals`: a photo inserted with `analysis: None`, `signals: None` reads with `burst_id == None`, `auto_hidden == false`, and `event_counts(..).unanalysed == 1`.
  - `signals_are_stored_with_the_photo`: inserted with `Some(..)`, the row has `analysis_ver == ANALYSIS_VERSION` (read with a raw query in the test) and `unanalysed == 0`.
  - `dhash_keeps_all_64_bits`: `dhash: u64::MAX` and `1 << 63` survive a round trip (raw query, cast back).
- [ ] **Step 5.** `crates/pf-server/src/admin/tests.rs`: the new rows in `every_route_requires_admin_session` (401 without a session). In `crates/pf-server/src/guest/uploads.rs` tests: `upload_routes_need_a_session` (401 `unauthorized` for both without a cookie).
- [ ] **Step 6.** Run the affected targets: they fail. Implement everything in **Files**. `cargo test -p pf-core` regenerates the TypeScript; add one `export type *` line per new generated file.
- [ ] **Step 7.** Run the wave gate: passes. Existing tests change only where a struct literal gained a field.
- [ ] **Step 8.** Commit `feat: contract and plumbing for settings, analysis, expiry and uploads`.

---

## Wave 1 (4 parallel)

### Task 1: Analysis maths

**Depends on:** Task 0.

**Context.** A new pure crate, `pf-analysis`: no ONNX, no database, no file access. It turns what detection already gives (boxes, five landmarks, embeddings) and what the extra models may add into the signals the spec lists, groups photos into bursts, scores each frame inside its burst and decides which frames are hidden. Everything is a function of its arguments, so every rule below has a table test. Thresholds come from `pf_core::config` only.

**Files:**
- Create: `crates/pf-analysis/src/{lib.rs,dhash.rs,pose.rs,size.rs,eyes.rs,score.rs,bursts.rs}`, `crates/pf-analysis/tests/{signals.rs,bursts.rs}`

**Interfaces:**
- Consumes: `pf_core::types::{BBox, FaceSignals, FaceExtras, PhotoId}`, `pf_core::api::{EyeState, Strictness}`, the Task 0 constants.
- Produces:

```rust
// dhash.rs
/// 64-bit difference hash: greyscale (Rec. 601 luma), resized to 9x8 with a box filter, one bit
/// per horizontally adjacent pair (left brighter = 1), row by row, most significant bit first.
pub fn dhash(img: &image::RgbImage) -> u64;
pub fn hamming(a: u64, b: u64) -> u32;

// pose.rs
#[derive(Clone, Copy, Debug, PartialEq)] pub struct Pose { pub roll: f32, pub yaw: f32, pub pitch: f32 }
pub fn pose(landmarks: &[[f32; 2]; 5]) -> Pose;
pub fn eye_distance(landmarks: &[[f32; 2]; 5]) -> f32;

// size.rs
/// Each box's area over the largest area (1.0 for the largest; empty in, empty out).
pub fn rel_sizes(boxes: &[BBox]) -> Vec<f32>;
pub fn is_main(rel_size: f32, bg_face_ratio: f32) -> bool;   // rel_size >= bg_face_ratio
pub fn iou(a: &BBox, b: &BBox) -> f32;

// eyes.rs
pub fn eye_state(eye_ratio: Option<f32>, yaw: f32, pitch: f32) -> EyeState;

// score.rs
pub fn face_score(s: &FaceSignals) -> f32;
/// `None` when `main` is empty.
pub fn photo_score(main: &[FaceSignals]) -> Option<f32>;

// bursts.rs
pub struct BurstFace { pub bbox: BBox /* fractions of the photo */, pub embedding: Vec<f32>, pub signals: FaceSignals }
pub struct BurstPhoto { pub id: PhotoId, pub rel_path: String, pub taken_at: Option<i64>, pub taken_exif: bool,
    pub dhash: Option<u64>, /* main subjects only */ pub faces: Vec<BurstFace> }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CleanupRow { pub id: PhotoId, pub burst_id: Option<PhotoId>, pub burst_best: bool, pub score: Option<f32>, pub auto_hidden: bool }
/// One row per input photo, in input order.
pub fn plan_cleanup(photos: &[BurstPhoto], strictness: Strictness) -> Vec<CleanupRow>;
```

`lib.rs` re-exports every public item above at the crate root (`pf_analysis::dhash`, `pf_analysis::iou`, ...); later tasks import them from there.

The rules (the tests do not determine these, so they are given in full):

- **Pose.** With eyes `l`, `r`, nose `n` and mouth corners `ml`, `mr`: `roll = atan2(r.y - l.y, r.x - l.x)` in degrees. Rotate all five points by `-roll` about the eye midpoint `e`; let `m` be the midpoint of the rotated mouth corners and `d` the eye distance. `yaw = (n.x - e.x) / d`. `pitch = (n.y - e.y) / (m.y - e.y)` (0.0 when the denominator is 0). The ArcFace template gives roll 0, yaw about 0 and pitch about 0.49.
- **Eye state.** `Unknown` when `eye_ratio` is `None`, or `|yaw| > EYES_YAW_MAX`, or `pitch` is outside `EYES_PITCH_MIN..=EYES_PITCH_MAX`. Otherwise `Closed` below `EYE_CLOSED_BELOW`, `Open` at or above `EYE_OPEN_ABOVE`, `Unknown` between.
- **Face score.** Components in the order of `SCORE_WEIGHTS`: quality (`extras.quality` clamped to 0..=1), eyes (1.0 for `Open`, 0.0 for `Closed`, absent for `Unknown`), smile (`extras.smile`), sharpness (`(blur / BLUR_SHARP_AT)` clamped to 0..=1, always present). The score is the weighted mean of the components that are present, weights renormalised.
- **Photo score.** Weighted mean of the main subjects' face scores with weight `sqrt(rel_size)`, minus `SCORE_BLINK_PENALTY` when any main subject is `Closed`. Not clamped.
- **Bursts.** Order photos by `(taken_at, rel_path)`; a photo without `taken_at` is never in a burst. Two neighbours in that order are linked when all of: both have `taken_at`, the same `taken_exif`, at most `BURST_GAP_SECS` apart, and (their dHashes are both present and within `BURST_DHASH_MAX[strictness.idx()]`, **or** they show the same people). "Same people": both have at least one face, the same number of faces, and a greedy one-to-one matching (best cosine first) pairs every face with cosine at least `BURST_FACE_COS_MIN` and box `iou` at least `BURST_FACE_IOU_MIN`. A run of linked neighbours of length 2 or more is a burst; `burst_id` is its smallest photo id.
- **Best frame.** The highest score in the burst; `None` counts as lowest; ties go to the earliest in burst order. Exactly one frame per burst has `burst_best`.
- **Hidden.** A frame has a *fault* when a main subject is `Closed` or a main subject's `blur` is below `BLUR_SEVERE_BELOW[idx]`. In a burst, a frame is hidden when it is not the best, it has a fault and its score is at least `HIDE_MARGIN[idx]` below the best's. A photo in no burst is hidden when it has at least one main subject and every main subject's `blur` is below `BLUR_SEVERE_BELOW[idx]`. A photo with no main subject is never hidden.

**Tests** (`tests/signals.rs`, `tests/bursts.rs`; build `FaceSignals` with a local `fn face(blur, eye_ratio, smile, quality, rel_size)` using template landmarks):

- [ ] `dhash_is_stable_and_separates_scenes`: a horizontal gradient hashes to `u64::MAX`, its mirror to 0; the same image 2 px larger has distance at most 2; `hamming(0, u64::MAX) == 64`.
- [ ] `pose_of_the_template_is_frontal`: `|roll| < 0.5`, `|yaw| < 0.02`, `pitch` within 0.47..0.52; rotating the points by 20 degrees gives roll within 0.5 of 20 and the same yaw and pitch; moving the nose a quarter of the eye distance sideways gives `yaw` about 0.25.
- [ ] `rel_sizes_and_main`: boxes of area 100, 40, 30 give `[1.0, 0.4, 0.3]`; at ratio 0.33 the first two are main; a single face is always main.
- [ ] `eyes_cannot_be_closed_when_turned_or_looking_down`: ratio 0.05 with yaw 0.5 is `Unknown`; with pitch 0.8 `Unknown`; frontal `Closed`; ratio 0.18 frontal `Unknown`; ratio 0.30 `Open`; `None` is `Unknown`.
- [ ] `face_score_falls_back_without_the_extra_models`: with all extras `None` the score equals the sharpness component; with everything present and perfect it is 1.0; a closed eye lowers it by exactly `SCORE_WEIGHTS[1]` against the same face open.
- [ ] `one_blink_sinks_a_group_photo`: five equal main faces, one `Closed`: the score is at least `SCORE_BLINK_PENALTY` below the same photo with all open.
- [ ] `small_faces_weigh_less`: a `rel_size` 0.36 face moves the score less than a `rel_size` 1.0 face with the same face score.
- [ ] `a_burst_needs_time_and_likeness`: three photos 1 s apart with equal dHash are one burst whose id is the smallest id; a fourth 6 s later with the same hash is not in it.
- [ ] `time_alone_never_makes_a_burst`: two photos 1 s apart, dHash distance 40, different people: no burst.
- [ ] `same_people_same_places_is_a_burst_even_when_the_hash_differs`: distance 40, two faces each with matching embeddings and boxes: a burst; swap the boxes' positions: not a burst; one face fewer: not a burst.
- [ ] `exif_and_file_times_do_not_mix`: equal `taken_at`, equal hash, one `taken_exif` true and one false: no burst. A photo with `taken_at: None` is never in a burst.
- [ ] `the_best_frame_is_the_highest_score_then_the_earliest`; `photos_without_faces_form_bursts_and_keep_the_first_as_best`.
- [ ] `hidden_needs_a_fault_and_a_margin`: a blinking frame 0.4 below the best is hidden at Normal; a frame 0.4 below with no fault is not; a blinking frame 0.2 below is hidden at Loose and not at Normal or Strict; the best frame is never hidden even when it blinks.
- [ ] `a_lone_photo_hides_only_on_severe_blur`: one main face with blur 10 is hidden at Normal; blur 30 is not at Normal and is at Loose; one sharp and one blurred main face: not hidden; no faces: not hidden.
- [ ] `plan_keeps_input_order_and_ids`: the rows come back in input order whatever the capture order.
- [ ] Run `cargo test -p pf-analysis`, the gate for this crate, and commit `feat: photo analysis maths (hash, pose, scores, bursts)`.

### Task 2: Extra models in the engine

**Depends on:** Task 0.

**Context.** `pf-inference` runs SCRFD and ArcFace through ONNX Runtime. This task makes the engine report three things it already has per face (the five landmarks, the embedding's norm before normalising, the Laplacian blur of the aligned crop), and adds a `Grader` that runs three small optional models on chosen faces: InsightFace `2d106det` (eye contours), eDifFIQA(T) (face quality) and HSEmotion EfficientNet-B0 (smile). The three files, with pinned addresses and checksums, are in "Extra model files". They are downloaded like the face models (`pf_core::fetch::download_verified`) and always run on CPU sessions (`runtime::cpu_session`), whatever the DirectML setting.

**Files:**
- Modify: `crates/pf-core/src/models.rs` (the three `RemoteFile` consts, `pub const EXTRA: [&RemoteFile; 3]`, `pub fn extra_total_bytes() -> u64`)
- Modify: `crates/pf-inference/src/{engine.rs,arcface.rs,download.rs,lib.rs}`
- Create: `crates/pf-inference/src/{blur.rs,grader.rs,landmark106.rs,fiqa.rs,smile.rs}`
- Modify: `crates/pf-inference/tests/{unit.rs,real_models.rs}`
- Modify: `crates/xtask/src/main.rs` (`fetch_assets` also fetches `EXTRA` into `assets/models`)
- Modify: `THIRD-PARTY-NOTICES.md`

**Interfaces:**
- Consumes: `FaceGrader`, `FaceExtras`, `BBox`. The caller chooses which faces to grade; no size gate here.
- Produces:

```rust
// download.rs
pub fn extras_present(dir: &Path) -> bool;
pub fn ensure_extras(dir: &Path, progress: &mut dyn FnMut(&str, u64, Option<u64>)) -> Result<()>;
// blur.rs
/// Variance of the 3x3 Laplacian (kernel 0 1 0 / 1 -4 1 / 0 1 0) over the luma of `img`, border pixels left out.
pub fn laplacian_variance(img: &RgbImage) -> f32;
// grader.rs
pub struct Grader { /* three CPU sessions behind mutexes */ }
impl Grader { pub fn load(models_dir: &Path, intra_threads: usize) -> Result<Self>; }
impl FaceGrader for Grader { /* contract */ }
// landmark106.rs
/// Eye opening from the 106 points (crop pixels): the smaller of the two eyes' height / width.
pub fn eye_ratio(points: &[[f32; 2]; 106]) -> f32;
pub const LEFT_EYE: std::ops::RangeInclusive<usize> = 33..=42;
pub const RIGHT_EYE: std::ops::RangeInclusive<usize> = 87..=96;
```

`ArcFaceEmbedder` gains `pub fn embed_with_norms(&self, aligned: &[RgbImage]) -> Result<Vec<(Vec<f32>, f32)>>`; `FaceEmbedder::embed` keeps its signature and drops the norms. The engine fills `landmarks` from the detection, `norm` from that call and `blur = laplacian_variance(&crop)`.

Model inputs and outputs (from each project's reference code; all NCHW `f32`, RGB, input and output taken by position, not by name):

| Model | Crop | Size | Normalisation | Output |
|---|---|---|---|---|
| `2d106det` | similarity transform centred on the box centre, scale `192 / (max(w, h) * 1.5)`, no rotation | 192x192 | none (raw 0..255) | 212 values; point `i` in crop pixels is `((v[2i] + 1) * 96, (v[2i+1] + 1) * 96)` |
| eDifFIQA(T) | the ArcFace-aligned 112x112 crop (`align_face`) | 112x112 | `(x / 255 - 0.5) / 0.5` | one value, clamped to 0..=1 |
| HSEmotion | the face box clamped to the image, stretched to the input size | 224x224 | `(x / 255 - mean) / std`, mean `[0.485, 0.456, 0.406]`, std `[0.229, 0.224, 0.225]` | 10 values: 8 emotion logits then valence and arousal; `smile` = softmax over the first 8, index 4 (Happiness) |

`eye_ratio`: for each eye range, rotate its points by minus the angle of the line between the two ranges' centroids, then `height / width` of their bounding extent (0.0 when the width is 0). Return the smaller. This needs no knowledge of the order of the points inside a range.

The two eye ranges are **unverified**. Step 4 proves them. If it fails, do not guess: print the 106 points over a sample face (a debug helper in the test), find the two closed loops next to the SCRFD eye landmarks, set the ranges, and write the finding in the task report.

`THIRD-PARTY-NOTICES.md`, new section "Photo analysis models (optional download)" after the face models section: one paragraph per model with its source address, the licence line from the table, and for HSEmotion this caveat in plain words: the code is Apache-2.0, the weights have no stated licence and were trained on AffectNet, which is offered for research only; Keepsake is free and non-commercial, and the models are downloaded only when the owner turns "Extra photo analysis" on.

- [ ] **Step 1 (unit tests, `tests/unit.rs`).**
  - `laplacian_is_zero_on_flat_and_high_on_noise`: a flat grey 112x112 is exactly 0.0; a checkerboard is above 1000; a 3x3 box-blurred checkerboard is lower than the checkerboard.
  - `eye_ratio_is_height_over_width_of_the_narrower_eye`: synthetic 106 points with one eye range on a 30x9 ellipse and the other on 30x3 give about 0.10; rotating all points by 25 degrees changes it by less than 0.02; shuffling the points inside a range does not change it.
  - `extra_files_are_pinned`: every entry of `EXTRA` has a 64-hex `sha256`, a `size`, an `https://` url containing a 40-hex commit id; `extra_total_bytes() == 28_353_400`.
  - `extras_present_checks_sizes`: an empty dir is false; three files of the right sizes are true; one a byte short is false.
- [ ] **Step 2.** Run them: they fail. Implement `blur.rs`, `landmark106.rs`, `models.rs`, `download.rs`, the engine and embedder changes.
- [ ] **Step 3.** Implement `fiqa.rs`, `smile.rs`, `grader.rs`, the xtask change. Run `cargo xtask fetch-assets` (downloads 28 MB once).
- [ ] **Step 4 (real models, `tests/real_models.rs`, `#[ignore = "needs assets: cargo xtask fetch-assets"]`).**
  - `engine_reports_landmarks_norm_and_blur`: on `samples/t1.jpg` every face has landmarks inside its box, `norm > 1.0`, `blur > 0.0`; embeddings are unchanged from before (compare with `embed` on the same crops).
  - `the_eye_ranges_are_the_eyes`: for every face of `samples/t1.jpg` with box short side at least 64, the centroid of `LEFT_EYE` and of `RIGHT_EYE` (mapped back to image pixels) each lie within `0.25 * eye_distance` of a different one of the two SCRFD eye landmarks.
  - `open_eyes_read_as_open`: of the largest face of each of the first 40 photos of `sample-event`, at least 80% have `eye_ratio >= EYE_OPEN_ABOVE` and none of those 40 graded results is `NaN`. (LFW portraits are mostly eyes-open; this checks the range and the threshold are sane, not accuracy.)
  - `blur_lowers_quality_and_sharpness`: grade a face, then the same photo after `image::imageops::blur(.., 6.0)` with the same box and landmarks: `quality` and `laplacian_variance` of the aligned crop both drop.
  - `smile_is_a_probability`: every `smile` is within 0..=1 and the values over the 40 faces are not all equal.
  - `grading_is_per_face_and_in_order`: grading faces `[a, b]` equals grading `[a]` and `[b]` separately; an empty list gives an empty list.
  - If `the_eye_ranges_are_the_eyes` or `open_eyes_read_as_open` fails after the ranges are fixed, stop and report the measured ratios; do not change `EYE_OPEN_ABOVE` to make the test pass.
- [ ] **Step 5.** Run `cargo test -p pf-inference`, `cargo test -p pf-inference -- --ignored`, `cargo test -p xtask`, the gate, and commit `feat: landmarks, norm and blur from the engine, and the three extra models`.

### Task 3: Link expiry

**Depends on:** Task 0.

**Context.** An event can now carry `features.expires_at` ("Link works until") and `features.downloads_until` ("Downloads close at"), both Unix seconds or absent. Expiry is checked on every guest request and never changes `status`, so extending or clearing it takes effect at once. An expired link behaves like a Closed event; Locked and Closed are checked first and answer as today. If `downloads_until` is absent, downloads close when the link expires. Today the session check lives in `GuestSession::from_request_parts` (`crates/pf-server/src/auth.rs`), entering in `guest/enter.rs`, the public event info and cover in `guest/event.rs`, single downloads in `guest/images.rs` (`download`), zips in `guest/zip.rs` (`start`; `page_or_json` already turns a refusal into an HTML page for a navigation). The guest page shows a closed event through its `message` view (`web/guest/src/app.tsx`).

**Files:**
- Modify: `crates/pf-server/src/expiry.rs`, `crates/pf-server/src/auth.rs`, `crates/pf-server/src/guest/{enter,event,images,zip}.rs`
- Modify: `web/guest/src/{app.tsx,app.test.tsx,screens/Landing.tsx,screens/Landing.test.tsx,screens/Gallery.tsx}`; create `web/guest/src/lib/{closed.ts,closed.test.ts}`

**Interfaces:**
- Consumes: `EventRow.features`, `crate::error::now()`.
- Produces:

```rust
// expiry.rs
pub fn link_expired(ev: &EventRow, now: i64) -> bool;        // expires_at is Some(t) and now >= t
/// The moment downloads close: the earlier of `downloads_until` and `expires_at`.
pub fn downloads_close_at(ev: &EventRow) -> Option<i64>;
pub fn downloads_closed(ev: &EventRow, now: i64) -> bool;
/// Uploads are on, the event is Open, and neither `uploads_until` nor `expires_at` has passed.
pub fn uploads_open(ev: &EventRow, now: i64) -> bool;
pub fn expired_error() -> ApiError;            // 410 event_expired "This album has closed."
pub fn downloads_closed_error() -> ApiError;   // 403 downloads_closed "Downloads for this album have closed."
```
```ts
// lib/closed.ts
/** "This album closed on 14 March 2027." in the browser's locale and time zone; without a date, "This album has closed." */
export function closedText(expiresAt: number | null | undefined, locale?: string): string;
```

Behaviour:
- `GuestSession`: after the existing Closed check, `link_expired` gives `expired_error()`. `Option<GuestSession>` yields `None` as for the other rejections.
- `enter`: after the status match, `link_expired` gives `expired_error()` (before the rate limiter, like the status checks).
- `event_info`: fills `expires_at`, `expired: Some(true)` only when expired, `downloads_closed: Some(true)` only when closed, `uploads_open: Some(uploads_open(..))`; `has_cover` is false when expired; `cover` answers 404 when expired, as for Closed.
- `download` and zip `start`: after the `download_mode` check, `downloads_closed` gives `downloads_closed_error()`. A zip that has started is not interrupted.
- Guest page: on load, `expired` shows the message view with `closedText(ev.expires_at)`; an `ApiError` with code `event_expired` from any call re-reads `/event` and shows the same view; `downloads_closed` hides the download and select controls exactly as `download_mode === 'none'` does today, with the line "Downloads for this album have closed." where the download button was.

**Tests:**

`expiry.rs`:
- [ ] `expiry_is_inclusive_and_optional`: no `expires_at` is never expired; `now == expires_at` is expired; one second before is not.
- [ ] `downloads_close_with_the_link_unless_set_earlier`: only `expires_at = 100` closes downloads at 100; `downloads_until = 50` closes them at 50 while the link is open; `downloads_until = 150` with `expires_at = 100` closes at 100.
- [ ] `uploads_follow_their_own_time_then_the_link`: off is never open; on with `uploads_until = 50` closes at 50; on with only `expires_at` closes then; a Locked or Closed event is not open.

`auth.rs` tests (next to `guest_session_closed_event_is_403`):
- [ ] `an_expired_link_is_410_for_sessions`: 410 `event_expired`; `Option<GuestSession>` gives `none`.
- [ ] `extending_brings_sessions_back`: set `expires_at` to the past (410), then to the future, then clear it: the same cookie is 200 both times.
- [ ] `closed_and_locked_come_first`: Closed and expired is 403 `event_closed`; Locked and expired is 410 for a session.

`guest/enter.rs`, `guest/event.rs`, `guest/images.rs`, `guest/zip.rs` tests (in each file's test module, using `crate::testing`):
- [ ] `entering_an_expired_event_is_410`; `a_locked_expired_event_says_locked` (403 `event_locked`).
- [ ] `event_info_reports_expiry`: before expiry `expires_at` is present and `expired` absent; after, `expired: true`, `has_cover: false`, `/cover` 404; with no expiry none of the four keys except `uploads_open: false`.
- [ ] `downloads_close_before_the_link`: with `downloads_until` passed and the link open, `/photos` and a preview are 200, `/photos/{id}/download` is 403 `downloads_closed`, `POST /zip` with `Accept: text/html` is an HTML page containing "Downloads for this album have closed."
- [ ] `a_zip_in_flight_finishes`: start a zip of a large original and leave the body unread, set `expires_at` to the past, read the body to the end: a complete archive; a new `POST /zip` is 410.

Web:
- [ ] `closed.test.ts`: `closedText(1805000000, 'en-GB')` contains `2027` and starts with "This album closed on"; `closedText(null)` is "This album has closed.".
- [ ] `app.test.tsx`: `shows the closed date when the event has expired`; `an event_expired error from a list call shows the closed view`.
- [ ] `Landing.test.tsx` or `app.test.tsx`: `hides download controls when downloads have closed`.
- [ ] Run `cargo test -p pf-server`, `npm --prefix web test`, the gate, and commit `feat: links that stop working on a date`.

### Task 4: Second source in the indexer

**Depends on:** Task 0.

**Context.** Approved guest uploads live in the data folder at `approved_dir(uploads_dir, event)` and must be indexed, rebuilt and served like the photos in the couple's folder, which stays read-only. They are stored in `photos` with a `rel_path` that starts with `UPLOAD_PREFIX`. `pf_core::sources::resolve` maps a stored path to its folder. Today `scan` (in `manager.rs`) lists one folder through `scan::diff`, the worker and the rebuild open files with `abs_path(&dir, rel)`, and `handle_failure` treats an unreadable folder as "photo folder lost". This task also adds `start_when_free`, which the approve route (Task 7) calls, and removes an event's uploads folder when the event is deleted.

**Files:**
- Modify: `crates/pf-indexer/src/{scan.rs,manager.rs,worker.rs,rebuild.rs}`
- Create: `crates/pf-indexer/tests/sources.rs`
- Modify: `crates/pf-server/src/admin/events.rs` (`delete` also removes `<data>/uploads/<event>`, after the cache folder, ignoring "not found")

**Interfaces:**
- Consumes: `pf_core::sources::{resolve, approved_dir, is_upload}`, `UPLOAD_PREFIX`, `IndexerDeps.uploads_dir`.
- Produces: `IndexManager::start_when_free` (contract). Internally `Job` gains `again: bool`.

Behaviour:
- **Scan.** List the photo folder exactly as today, with today's guards, judged on folder photos only ("Photo folder not found"; "Photo folder is empty; index kept" when the folder lists no file and the database has folder photos). Then, if the approved folder exists, list it (`list_files`, no skip) and prefix every `rel_path` with `UPLOAD_PREFIX`. Diff each listing against the known photos and errors of its own source and merge the two results. When the approved folder does not exist or cannot be read, upload photos are never reported missing (the same rule the photo folder has for an unreadable subfolder).
- **Opening a file** (worker `process`, `handle_failure`, rebuild): through `resolve`. In `handle_failure`, "the photo folder itself is gone" is judged on the folder of the failing file's own source; a lost uploads folder is a transient failure, never `folder_lost`.
- **`start_when_free(event)`.** If an indexing job for the event is running, set `job.again = true` and return; `drive` then runs one more pass after a pass that ended `Done` (not after a pause or failure) and clears the flag. Otherwise call `start`. On `Err(Invalid(code))` where `code` ends in `_running`, spawn one waiter task per event (a `Mutex<HashSet<EventId>>` on the manager) that retries every 2 s until `start` succeeds or fails otherwise. `models_not_ready` and `NotFound` are logged and dropped: the next manual start picks the files up.
- `forget` also drops the event's waiter.

**Tests** (`tests/sources.rs`, modelled on `tests/indexer.rs`: copy its `Env` helpers into the new file with an `uploads_dir` temp folder):

- [ ] `approved_uploads_are_indexed_under_the_prefix`: one PNG in the photo folder and one at `approved_dir/3-asha/9-x.png`: two photos, the second with `rel_path == ".keepsake-uploads/3-asha/9-x.png"`, both with thumbnails in the cache.
- [ ] `the_photo_folder_is_never_written`: snapshot the photo folder's file list and mtimes before and after indexing and rebuilding with an approved upload present: identical.
- [ ] `removing_an_approved_file_drops_only_that_photo`; `a_missing_uploads_folder_drops_nothing` (delete the whole `uploads_dir` after indexing an upload, rescan: the upload's photo row is kept and the run does not report "Photo folder not found").
- [ ] `an_empty_photo_folder_still_refuses_with_uploads_present`: the existing guard message, and the index is kept.
- [ ] `a_folder_named_like_the_prefix_cannot_clash`: a real folder `.keepsake-uploads` inside the photo folder is skipped by the scan (hidden), so no folder photo ever has a prefixed path.
- [ ] `rebuild_reads_uploads_from_the_data_folder`: after indexing, `rebuild` replaces the upload's thumbnail (`done == total`, `skipped == 0`).
- [ ] `start_when_free_asks_a_running_job_for_another_pass`: with a slow analyzer, start, add a file, call `start_when_free`, wait for `Done`: the new file is indexed without a second `start`.
- [ ] `start_when_free_waits_for_other_jobs`: start a rebuild on many photos, add an approved file, call `start_when_free` twice: one waiter; when the rebuild ends the file is indexed. `forget` during the wait ends the waiter (no task left after `forget` returns).
- [ ] `pf-server`, in `admin/events.rs` tests: `deleting_an_event_removes_its_uploads` (create `<data>/uploads/<id>/pending/x`, delete the event, the folder is gone; deleting an event without the folder still succeeds).
- [ ] Run `cargo test -p pf-indexer`, `cargo test -p pf-server admin::events`, the gate, and commit `feat: index and rebuild approved uploads as a second source`.

---

## Wave 2 (4 parallel)

### Task 5: Analysis stage in indexing

**Depends on:** Tasks 1 and 4.

**Context.** The indexing worker (`crates/pf-indexer/src/worker.rs`, `process`) decodes a photo once, runs the analyzer, and inserts the photo and its faces. This task makes it also store the analysis signals: per photo the capture time and a dHash, per face the landmarks, norm, relative size, blur, pose and, when the extra models are loaded, eyes, quality and smile. After every indexing run it regroups the event's bursts (`recompute_cleanup`). The maths is in `pf-analysis` (Task 1); the extra models sit behind `IndexerDeps.grader`, which is empty unless the owner turned them on. The extra models run only on main subjects whose box short side is at least `GRADE_MIN_FACE_PX`.

**Files:**
- Modify: `crates/pf-imaging/src/{decode.rs,lib.rs}`, `crates/pf-imaging/tests/imaging.rs`
- Create: `crates/pf-indexer/src/{signals.rs,cleanup.rs}`; modify `crates/pf-indexer/src/{worker.rs,manager.rs,lib.rs}`
- Create: `crates/pf-indexer/tests/analysis.rs`
- Modify: `crates/pf-store/src/analysis.rs`; create `crates/pf-store/tests/analysis.rs`

**Interfaces:**
- Consumes: Task 1's functions; `FaceGrader`, `FakeGrader`, `write_signal_png`; `NewFace.signals`, `NewPhoto.analysis`.
- Produces:

```rust
// pf-imaging
pub struct Photo { pub image: RgbImage, pub heic: Option<HeicMeta>,
    /// EXIF DateTimeOriginal as written (no time zone), in seconds as if it were UTC.
    pub taken_at: Option<i64> }

// pf-indexer/src/signals.rs
/// Signals for every face of one photo, and whether the grader ran. `grader` is asked only for
/// main subjects (by `bg_face_ratio`) whose box short side is at least GRADE_MIN_FACE_PX. A
/// grader error is logged and gives `FaceExtras::default()` for all, and `false`.
pub(crate) fn face_signals(img: &RgbImage, faces: &[AnalyzedFace], rel_sizes: &[f32], grader: Option<&dyn FaceGrader>, bg_face_ratio: f32) -> (Vec<FaceSignals>, bool); // pre-flight F5: one rel_size per face, supplied by the caller
pub(crate) fn photo_signals(img: &RgbImage, exif_time: Option<i64>, mtime_ms: i64, graded: bool) -> PhotoSignals;

// pf-store/src/analysis.rs
pub struct CleanupFace { pub face_id: FaceId, pub bbox: BBox /* pixels */, pub embedding: Vec<f32>, pub signals: FaceSignals }
pub struct CleanupInput { pub id: PhotoId, pub rel_path: String, pub width: u32, pub height: u32,
    pub taken_at: Option<i64>, pub taken_exif: bool, pub dhash: Option<u64>, /* faces that have signals */ pub faces: Vec<CleanupFace> }
pub struct CleanupUpdate { pub id: PhotoId, pub burst_id: Option<PhotoId>, pub burst_best: bool, pub score: Option<f32>, pub auto_hidden: bool }
impl Store {
    pub fn cleanup_inputs(&self, event: EventId) -> Result<Vec<CleanupInput>>;
    /// One transaction: sets the four cleanup columns of the listed photos.
    pub fn apply_cleanup(&self, event: EventId, rows: &[CleanupUpdate]) -> Result<()>;
}
```

Behaviour:
- `decode_photo` fills `taken_at` from the EXIF tag DateTimeOriginal (`kamadak-exif`; for HEIC from `HeicMeta.exif` with `Reader::read_raw`). A missing tag, an unparsable value or a date before 1980 is `None`.
- `photo_signals`: `taken_at = exif_time` with `taken_exif = true`, else `mtime_ms / 1000` with `false`; `dhash` of the decoded image.
- Worker: `RunCtx` gains `grader: Option<Arc<dyn FaceGrader>>` (a snapshot of the slot taken when the run starts) and `bg_face_ratio: f32` (from the event row). After `analyze`, on the same blocking call, compute the signals and pass them to `insert_photo`.
- `recompute_cleanup(store, event)` (in `cleanup.rs`, re-exported from `lib.rs`, replacing Task 0's no-op): read the event's `bg_face_ratio` and `cleanup_strictness`, map `cleanup_inputs` to `BurstPhoto` (main subjects only, boxes divided by the photo's width and height), run `plan_cleanup`, write with `apply_cleanup`.
- Manager: after the workers of a pass have stopped (done, paused or failed) and at least one file was indexed or dropped, run `recompute_cleanup` on the blocking pool. A failure is logged and does not change the run's outcome.

**Tests:**

`crates/pf-imaging/tests/imaging.rs`:
- [ ] `capture_time_comes_from_exif`: a JPEG built in the test with an APP1 EXIF segment whose DateTimeOriginal is `2027:03:14 10:20:30` decodes with `taken_at == Some(1_805_019_630)`; the same JPEG without the segment gives `None`; `0000:00:00 00:00:00` gives `None`. (Write `fn jpeg_with_exif(datetime: &str) -> Vec<u8>` in the test file: a little-endian TIFF with IFD0 holding the Exif IFD pointer and the Exif IFD holding tag 0x9003 as ASCII.)

`crates/pf-store/tests/analysis.rs`:
- [ ] `cleanup_inputs_carry_only_analysed_faces`; `apply_cleanup_sets_and_clears`: applying `burst_id: Some(3)` then `None` leaves NULL; rows of another event are untouched.

`crates/pf-indexer/tests/analysis.rs` (helpers copied from `tests/indexer.rs`; fixtures with `write_signal_png`; file times set with `File::set_modified`; the grader slot filled with `FakeGrader` or a counting wrapper):
- [ ] `indexing_stores_signals_for_every_face`: a two-face photo stores landmarks, `rel_size` 1.0 and about 0.5, `blur`, pose, and with the fake grader `eye_ratio`, `quality`, `smile`; the photo has `taken_at` from the file time, `taken_exif == false`, a dHash, `analysis_ver == ANALYSIS_VERSION`, `graded == true`.
- [ ] `without_a_grader_extras_are_null`: the same photo with an empty slot stores the tier 0 signals, NULL extras and `graded == false`; the run ends `Done`.
- [ ] `only_large_main_subjects_are_graded`: with `bg_face_ratio` 0.6 the smaller face of a two-face photo is not passed to the grader; a 60 px wide photo's face (short side under 64) is not passed either.
- [ ] `a_grader_error_does_not_fail_the_photo`: a grader that always errors: the photo is indexed, extras NULL, `graded == false`, no index error recorded.
- [ ] `bursts_are_recomputed_after_each_run`: three same-people photos 1 s apart, one marked as a blink (`eyes` byte 0) and one marked sharp and smiling: after the run all three share a `burst_id`, the sharp one has `burst_best`, the blink has `auto_hidden`. Add a fourth frame 1 s later and rescan: it joins the burst. A photo 60 s later is in no burst.
- [ ] `ids_do_not_change_when_bursts_are_recomputed`: photo and face ids before and after `recompute_cleanup` are identical.
- [ ] Run `cargo test -p pf-imaging -p pf-store -p pf-indexer`, the gate, and commit `feat: store analysis signals while indexing and group bursts`.

### Task 6: Extra models in the app

**Depends on:** Task 2.

**Context.** The owner turns "Extra photo analysis" on in the app-wide Settings screen. That downloads the three files of `pf_core::models::EXTRA` (28.4 MB) into the models folder, loads a `pf_inference::Grader` and puts it in `state.grader`; turning it off empties the slot at once and keeps the files. It is off by default and needs no restart. The face models' loader in `crates/pf-server/src/models_task.rs` (`load_models`, `ModelsTracker`) is the pattern; `state.extras` is a second `ModelsTracker`. With `cfg.fake_analyzer` the slot gets `FakeGrader` and nothing is downloaded.

**Files:**
- Modify: `crates/pf-server/src/{models_task.rs,router.rs,config.rs}`, `crates/pf-server/src/admin/{models.rs,settings.rs}`
- Modify: `web/admin/src/screens/Settings.tsx`, `web/admin/src/components/ExtraModels.tsx`; create `web/admin/src/components/ExtraModels.test.tsx`

**Interfaces:**
- Consumes: `pf_inference::{Grader, ensure_extras, extras_present}`, `pf_core::models::extra_total_bytes`, `GraderSlot`, `keys::EXTRA_MODELS`.
- Produces:

```rust
// models_task.rs
pub struct ExtrasJob { pub slot: GraderSlot, pub tracker: Arc<ModelsTracker>, pub models_dir: PathBuf, pub fake: bool, pub threads: usize }
/// Downloads (if needed) and loads the extra models into the slot. Never fails: errors end in the tracker.
pub async fn load_extras(job: ExtrasJob);
/// `load_extras` with the download step passed in (tests pass one that fails).
pub async fn load_extras_with(job: ExtrasJob, ensure: impl FnOnce(&Path, &mut dyn FnMut(&str, u64, Option<u64>)) -> pf_core::Result<()> + Send + 'static);
/// Empties the slot and sets the tracker back to `Missing`.
pub fn unload_extras(slot: &GraderSlot, tracker: &ModelsTracker);
// config.rs
pub struct StoredSettings { /* existing */ pub extra_models: bool }   // absent key = false
```

Behaviour: at startup (`router.rs` `run`, next to the face models' spawn) `load_extras` is spawned when the setting is on. `PATCH /settings` with `extra_models: true` stores the key and spawns `load_extras` unless the tracker is already `Downloading`, `Loading` or `Ready`; `false` stores it and calls `unload_extras`. `GET /models` adds `extras: { enabled, state, files, total_bytes: extra_total_bytes(), error }`. `ModelsTracker` gets `pub fn reset(&self)` (state `Missing`, no files, no error) used by both paths.

Settings screen: in the "Face recognition" card, the `ExtraModels` component: a switch "Extra photo analysis", the line "Finds closed eyes, soft faces and smiles so similar shots can be tidied. Downloads 28 MB once.", while downloading a progress line "Downloading… 12 of 28 MB", on error the message and a "Try again" button (sends `extra_models: true` again), when ready "On. Photos indexed earlier need Analyse photos on the event's Indexing tab." It polls `api.models()` every 2 s only while the state is `downloading` or `loading`.

**Tests:**

`models_task.rs`:
- [ ] `fake_extras_fill_the_slot`: `fake: true` ends `Ready` with the slot `Some`, no file in the models dir.
- [ ] `switching_off_empties_the_slot`: after `unload_extras` the slot is `None` and the state `Missing`.
- [ ] `a_failed_download_leaves_indexing_working`: `load_extras_with` and an `ensure` returning `Err`: state `Error` with the message, slot `None`; then an indexing run on the test app (`app.state.indexer.start`) still ends `Done`.
- [ ] `progress_is_reported_per_file`: an `ensure` that calls `progress("a.onnx", 5, Some(10))` shows that file in `tracker.status().files`.

`admin/settings.rs` and `admin/models.rs` tests:
- [ ] `extra_models_is_off_by_default_and_round_trips`: `GET /settings` has `extra_models: false`; `PATCH {"extra_models":true}` on the fake-analyzer test app returns true, and `GET /models` shows `extras.enabled == true`, `state == "ready"`, `total_bytes == 28353400`; `PATCH false` empties `app.state.grader`.
- [ ] `turning_it_on_twice_loads_once`: two patches in a row leave one load (the slot holds the same `Arc`).

Web (`ExtraModels.test.tsx`):
- [ ] `shows the size before it is on`; `shows progress while downloading`; `offers a retry after an error`; `tells the owner to analyse older photos when ready`.
- [ ] Run `cargo test -p pf-server`, `npm --prefix web test`, the gate, and commit `feat: optional extra analysis models, switched on in Settings`.

### Task 7: Guest uploads on the server

**Depends on:** Tasks 3 and 4.

**Context.** With `features.uploads_enabled` on, a guest may add their own photos. A file is received one per request into `pending_dir(uploads_dir, event)`, checked, and shown to the owner in a queue. Approve moves it into `approved_dir(..)` and asks the indexer to pick it up (`start_when_free`, Task 4); reject deletes it. "Export guest uploads" copies approved files to a folder the owner names. The photo folder is never written. Approved photos are served to guests from the data folder: `guest/images.rs` (`send_download`) and `guest/zip.rs` (`Source::Original`) open originals under `session.event.photo_dir` today and must use `pf_core::sources::resolve` instead. The route is already registered with its own body limit (Task 0); `uploads_open` is in `crate::expiry` (Task 3); `TunnelBudget` in `crate::inflight` says whether the request came through the free link.

**Files:**
- Modify: `crates/pf-store/src/uploads.rs`; create `crates/pf-store/tests/uploads.rs`
- Modify: `crates/pf-server/src/uploads.rs`, `crates/pf-server/src/guest/{uploads,images,zip,original}.rs`, `crates/pf-server/src/admin/uploads.rs`

**Interfaces:**
- Consumes: the upload DTOs and constants, `expiry::uploads_open`, `IndexManager::start_when_free`, `pf_imaging::{decode_oriented, resize_long_edge, encode_derivative}`, `admin::events::check_folder`.
- Produces: the upload rows of both HTTP tables, and

```rust
// pf-store/src/uploads.rs
pub struct NewUpload { pub event_id: EventId, pub guest_id: GuestId, pub guest_name: String, pub file_name: String,
    pub ext: String, pub file_size: u64, pub width: u32, pub height: u32, pub created_at: i64 }
pub struct UploadRow { pub id: i64, /* NewUpload's fields */ pub status: UploadStatus, pub rel_path: Option<String>, pub decided_at: Option<i64> }
impl Store {
    pub fn insert_upload(&self, u: NewUpload) -> Result<UploadRow>;
    pub fn delete_upload(&self, id: i64) -> Result<()>;
    pub fn get_upload(&self, event: EventId, id: i64) -> Result<Option<UploadRow>>;
    pub fn list_uploads(&self, event: EventId, status: UploadStatus, offset: u32, limit: u32) -> Result<Vec<UploadRow>>;   // oldest first
    pub fn count_uploads(&self, event: EventId, status: UploadStatus) -> Result<u32>;
    /// The guest's pending and approved uploads.
    pub fn count_guest_uploads(&self, guest: GuestId) -> Result<u32>;
    /// Pending to approved (with its `rel_path`) or rejected. `false` when it was not pending.
    pub fn decide_upload(&self, event: EventId, id: i64, approved_rel_path: Option<&str>, now: i64) -> Result<bool>;
}

// pf-server/src/uploads.rs
pub enum GateBusy { /** UPLOADS_IN_FLIGHT_MAX are running. */ Server, /** This guest already has one. */ Guest }
impl UploadGate {
    /// A slot for one upload by `guest`, freed when the permit is dropped.
    pub fn try_enter(self: &Arc<Self>, guest: GuestId) -> Result<UploadPermit, GateBusy>;
    pub fn in_flight(&self) -> usize;
}
/// "jpg" for a JPEG (FF D8 FF), "png" for a PNG (89 50 4E 47 0D 0A 1A 0A), by content only.
pub fn sniff(first_bytes: &[u8]) -> Option<&'static str>;
/// A file name safe on Windows and Linux, ending in `.{ext}`.
pub fn safe_name(raw: &str, ext: &str) -> String;
/// `"<guest id>-<safe guest name>"`.
pub fn guest_folder(guest: GuestId, name: &str) -> String;
```

`safe_name`: keep the part after the last `/` or `\`; drop everything from the last `.`; keep Unicode letters and digits, space, `-` and `_`, replace any other character with `_`; trim spaces; cut to 80 characters; an empty result is `photo`; append `.` and `ext`. `guest_folder` applies the same character rule to the name, cut to 40 characters, empty is `guest`.

`POST /uploads`, in this order:
1. Session (expired and closed events are already refused there).
2. `uploads_enabled` off: 403 `uploads_off`, "Adding photos is not turned on for this album."
3. `uploads_open` false: 403 `uploads_closed`, "Adding photos has closed for this album."
4. Tunnel budget mode and `state.inflight.current() >= TUNNEL_INFLIGHT_SOFT`: `ApiError::busy("Lots of guests are here right now. Please try again in a moment.", 5)`.
5. `try_enter`: `GateBusy::Guest` is `busy("One photo at a time, please.", 2)`; `GateBusy::Server` is `busy("Lots of guests are adding photos right now. Please try again in a moment.", 5)`.
6. `count_guest_uploads >= upload_max_count`: 409 `upload_limit`, "You have added the most photos this album allows ({n})."
7. Read the part named `photo` chunk by chunk into `pending/<random>.part`. The first chunk must `sniff`: else 415 `unsupported_type`, "Only JPEG and PNG photos can be added." More than `upload_max_mb` MiB: 413 `too_large`, "That photo is larger than {n} MB." No such part: 422 `invalid`.
8. On the blocking pool: `decode_oriented(&bytes, MAX_DECODE_PIXELS)`; an error is 422 `bad_image`, "That photo could not be read." Make the 400 px thumbnail.
9. `insert_upload`, rename the part file to `<id>.<ext>`, write `<id>.thumb.jpg`; if either file step fails, `delete_upload` and answer 503 `storage`, "The photo could not be saved. Please tell the host."
10. Log `LogKind::Upload`, answer 201.

A guard removes the `.part` file on every exit before step 9, including when the request is dropped mid-body.

Admin:
- `decide` with `approve: true`, per id that is pending: target `approved/<guest_folder>/<id>-<file_name>`; create the folder, rename the pending file there (if the pending file is gone and the target exists, carry on), `decide_upload(.., Some(rel_path))`, delete the thumbnail. After at least one approval call `state.indexer.start_when_free(event)`. With `approve: false`: `decide_upload(.., None)`, delete the file and the thumbnail. Ids that are not pending are skipped. `changed` counts rows actually decided.
- `export`: `dest` goes through `check_folder`. Every approved upload whose file exists is copied to `<dest>/Guest uploads/<safe guest name>/<file_name>`. A destination file with the same name and size counts as `skipped`; a different file with the same name gets ` (2)`, ` (3)` before the extension. Nothing is overwritten.
- `thumb`: the pending thumbnail, `Cache-Control: private, no-store`; 404 once decided.

Serving: in `images.rs` and `zip.rs` the folder and relative path of an original come from `resolve(Path::new(&event.photo_dir), &state.uploads_dir(), event.id, &photo.rel_path)`; `open_original` keeps its checks (a regular file inside that folder, links resolved).

**Tests:**

`crates/pf-store/tests/uploads.rs`:
- [ ] `uploads_list_oldest_first_by_status`; `rejected_uploads_do_not_count_toward_the_cap`; `decide_is_once_only` (second `decide_upload` returns false and changes nothing); `deleting_the_event_deletes_its_uploads`.

`crates/pf-server/src/uploads.rs`:
- [ ] `the_gate_holds_four_and_one_per_guest`: four guests enter; a fifth is `Server`; guest 1 again is `Guest`; dropping a permit frees both.
- [ ] `names_are_sanitised_and_unique`: `safe_name("..\\..\\x.JPG", "jpg") == "x.jpg"`; `"/etc/passwd"` gives `passwd.jpg`; a 300-character name is cut to 80 plus the extension; `"🎉 party!.png"` with ext `jpg` gives `_ party_.jpg`; `""` gives `photo.jpg`; two uploads named `IMG_1.jpg` by two guests get different stored paths (the stored name is always `<upload id>-<name>` under the guest's own folder).
- [ ] `sniff_reads_content`: JPEG and PNG magic are recognised; `ftypheic`, an MP4, a GIF, an empty slice and 2 bytes are `None`.

`crates/pf-server/src/guest/uploads.rs` (test app with the fake analyzer; `fn jpeg(w, h) -> Vec<u8>` local helper):
- [ ] `a_photo_lands_in_pending`: 201 with `used: 1`; the file at `pending/<id>.jpg` equals the bytes sent; a thumbnail exists; an `upload` log row names the file; nothing was written under the photo folder.
- [ ] `content_decides_the_type_not_the_name`: HEIC bytes named `a.jpg` are 415 `unsupported_type`; JPEG bytes named `a.heic` are 201 and stored as `.jpg`; an MP4 is 415; in every refusal `pending/` holds no file.
- [ ] `a_broken_image_is_refused`: JPEG magic followed by junk is 422 `bad_image`, nothing left behind.
- [ ] `uploads_obey_the_event_settings`: off is 403 `uploads_off`; `uploads_until` in the past is 403 `uploads_closed`; a Locked event is 403 `uploads_closed`; with `upload_max_count: 2` the third is 409 `upload_limit`, and after one is rejected the next is 201; with `upload_max_mb: 1` a 1.5 MB photo is 413 `too_large`.
- [ ] `the_upload_route_has_its_own_body_limit`: on the full router, 13 MB of JPEG magic and zeros is answered 422 `bad_image` (it got past the 12 MB limit); the same body to `POST /selfie` is 413.
- [ ] `one_at_a_time_per_guest_and_four_in_all`: while holding four permits from other guests, an upload is 429 `busy` with `Retry-After`; while holding this guest's permit, 429 `busy`.
- [ ] `a_dropped_upload_leaves_nothing_behind`: send a body stream that yields 200 KB and then errors: `pending/` is empty, `count_guest_uploads` is 0, `upload_gate.in_flight() == 0`.
- [ ] `info_reports_the_guests_allowance`: `GET /uploads` gives `open`, `used`, `limit` and `max_bytes == upload_max_mb * 1024 * 1024`.
- [ ] `uploads_are_refused_at_the_soft_limit_on_the_free_link`: fake tunnel started, `TUNNEL_INFLIGHT_SOFT` guards held, public router: 429 `busy`; on the local router: 201.

`crates/pf-server/src/admin/uploads.rs`:
- [ ] `the_queue_lists_pending_uploads_with_a_count`; `thumbs_are_served_until_decided`.
- [ ] `approving_moves_the_file_and_indexes_it`: after `decide` the file is at `approved/<guest id>-<name>/<id>-<file name>`, the pending folder is empty, and within 5 s the event has a photo with `rel_path` starting with `UPLOAD_PREFIX` that a guest of the event can list in `scope=all`, open as a thumbnail, download (bytes equal the upload) and get in a zip.
- [ ] `approving_twice_is_one_approval`: the second `decide` has `changed: 0`; one photo row.
- [ ] `rejecting_deletes_the_file`: the pending file and thumbnail are gone; the row is `rejected`.
- [ ] `export_copies_to_guest_folders`: two guests, three approved files, two with the same file name from different guests: `copied: 3`; files at `<dest>/Guest uploads/<name>/…`; a second export gives `copied: 0, skipped: 3`.
- [ ] `export_never_leaves_the_destination`: a guest named `..\..\evil` exports under `Guest uploads/` only (walk `dest`'s parent: nothing new outside `dest`); a missing `dest` is 422 `folder_not_found`.
- [ ] `an_excluded_upload_is_hidden_like_any_photo`: excluding the approved photo through the existing exclusion route makes its id absent for guests.
- [ ] Run `cargo test -p pf-store -p pf-server`, the gate, and commit `feat: guest uploads with an approval queue and export`.

### Task 8: Event settings: validation and screen

**Depends on:** Task 4 (shares `admin/events.rs`).

**Context.** `EventAdmin.features` and `EventPatch.features` exist and are stored (Task 0), but the patch is passed through unchecked and the dashboard has no controls. This task validates the patch in `crates/pf-server/src/admin/events.rs` (`patch`) and builds the settings groups in the event's "Event settings" tab (`web/admin/src/components/EventSettings.tsx` renders `<FeatureSettings>` after its existing sections). The event list (`screens/Events.tsx`) shows when a link closes.

**Files:**
- Modify: `crates/pf-server/src/admin/events.rs`
- Modify: `web/admin/src/components/{EventSettings.tsx,FeatureSettings.tsx}`; create `web/admin/src/components/FeatureSettings.test.tsx`
- Modify: `web/admin/src/screens/Events.tsx`, `web/admin/src/lib/{format.ts,format.test.ts}`

**Interfaces:**
- Consumes: `EventFeatures`, `EventFeaturesPatch`, the range constants, `pf_indexer::recompute_cleanup`.
- Produces:

```ts
// lib/format.ts
/** Unix seconds to the value of an <input type="datetime-local"> in the browser's time zone, '' for null. */
export function toLocalInput(secs: number | null): string;
/** The reverse; null for '' or an unparsable value. */
export function fromLocalInput(value: string): number | null;
/** "Closes in 3 days", "Closes in 5 hours", "Closes in under an hour", "Closed"; null when there is no expiry. */
export function closesIn(expiresAt: number | null, nowSecs: number): string | null;
// FeatureSettings.tsx
/** Which groups are shown. Task 25 turns both on. */
export const FEATURES_LIVE = { people: false, cleanupMode: false };
```

Server rules, each 422 `invalid` with the message shown:
- `bg_face_ratio` outside `BG_FACE_RATIO_MIN..=BG_FACE_RATIO_MAX`: "Background faces must be between 10% and 60%."
- `upload_max_count` outside `1..=UPLOAD_MAX_COUNT_LIMIT`: "Uploads per guest must be between 1 and 500."
- `upload_max_mb` outside `1..=UPLOAD_MAX_MB_LIMIT`: "Max upload size must be between 1 and 90 MB."
- any time not above 0: "That date is not valid."
- after applying the patch, `downloads_until > expires_at`: "Downloads can't close after the link does."; `uploads_until > expires_at`: "Uploads can't stay open after the link closes."

A time in the past is allowed (it closes at once). When `bg_face_ratio` or `cleanup_strictness` changed, run `recompute_cleanup` on the blocking pool after saving; a failure is logged.

Screen, four groups, each control saving on change through the existing `patch(p, key, okText)` with a `SaveNote`:
- **Access**: "Link works until" and "Downloads close at" (`datetime-local`, each with a "Clear" button; the hint under the second: "Leave empty to close downloads when the link closes.").
- **Photo analysis**: "Background faces" slider 10% to 60% ("Faces smaller than this share of the largest face in a photo count as background."), "Cleanup strictness" Strict / Normal / Loose. With `FEATURES_LIVE.cleanupMode`: "Cleanup" Off / Collapse similar shots / Collapse and hide bad shots.
- **People** (only with `FEATURES_LIVE.people`): "People grouping" switch, "Grouping strictness", "Guests can add a family member", "Person links allowed".
- **Guest uploads**: switch "Guests can add photos", "Uploads per guest" (number), "Max upload size (MB)" (number), "Uploads open until" (`datetime-local`, hint "Leave empty to keep them open as long as the link works.").

Events list: next to the status badge, `closesIn(features.expires_at, now)` as a badge (`Closed` uses the existing `closed` badge class).

**Tests:**

`admin/events.rs` tests:
- [ ] `feature_patch_is_validated`: each rule above gives 422 `invalid` with its message and stores nothing; the edge values 0.10, 0.60, 1, 500, 90 are accepted.
- [ ] `times_are_checked_against_each_other_after_the_patch`: with `expires_at = 100` stored, `{"downloads_until":150}` is refused; `{"expires_at":null}` then `{"downloads_until":150}` is accepted; setting `expires_at = 100` while `uploads_until = 150` is stored is refused.
- [ ] `clearing_a_time_with_null`: `{"features":{"expires_at":null}}` clears it and leaves every other field.
- [ ] `changing_the_background_ratio_regroups`: after the patch, a photo's stored `burst_id` reflects the new ratio (two photos that are the same people only when the small face is ignored).

Web:
- [ ] `format.test.ts`: `toLocalInput`/`fromLocalInput` round-trip a time to the minute; `closesIn` gives "Closes in 3 days" at 3 days + 1 h, "Closes in 5 hours" at 5.5 h, "Closes in under an hour" at 20 min, "Closed" at -1 s, `null` for `null`.
- [ ] `FeatureSettings.test.tsx`: `saves the link expiry as Unix seconds`; `Clear sends null`; `shows the server's message when a date is refused`; `the People group is hidden until it is live`; `turning uploads on reveals the limits`.
- [ ] Run `cargo test -p pf-server admin::events`, `npm --prefix web test`, the gate, and commit `feat: per-event settings for access, analysis and uploads`.

---

## Wave 3 (3 parallel)

### Task 9: Backfill job and analysis routes

**Depends on:** Task 5.

**Context.** Photos indexed before this change have no analysis signals, and photos indexed while the extra models were off have no eyes, quality or smile. "Analyse photos" fills them in the background. It must never change a photo id or a face id: it decodes each photo again, detects, and gives each new detection's signals to the stored face it overlaps (`BACKFILL_IOU_MIN`); it never inserts or deletes a face and never rewrites an embedding. The thumbnail rebuild (`crates/pf-indexer/src/rebuild.rs`) is the pattern for the job: a cell with state and counts, cancel, the inference gate, skipping changed sources, and mutual exclusion with indexing decided under the manager's `jobs` lock. This task also serves the per-photo analysis to the dashboard.

**Files:**
- Create: `crates/pf-indexer/src/analyse.rs`, `crates/pf-indexer/tests/analyse.rs`; modify `crates/pf-indexer/src/{manager.rs,lib.rs}`
- Modify: `crates/pf-store/src/analysis.rs`, `crates/pf-store/tests/analysis.rs`
- Modify: `crates/pf-server/src/admin/{analysis.rs,indexing.rs,rebuild.rs}`

**Interfaces:**
- Consumes: `signals::{face_signals, photo_signals}`, `recompute_cleanup`, `rebuild::{Rebuild, RebuildCell}` (the cell type is reused), `pf_analysis::{iou, rel_sizes, is_main, eye_state, face_score}`.
- Produces: `IndexManager::{analyse, cancel_analysis, analysis_status}` (contract), the four analysis rows of the admin HTTP table, and

```rust
// pf-store/src/analysis.rs
impl Store {
    /// Photos whose `analysis_ver` is below ANALYSIS_VERSION, plus, when `want_graded`, analysed photos with `graded = 0`.
    pub fn photos_to_analyse(&self, event: EventId, want_graded: bool) -> Result<Vec<PhotoFile>>;
    pub fn stored_faces(&self, photo: PhotoId) -> Result<Vec<(FaceId, BBox)>>;
    /// One transaction: the photo's signals and `analysis_ver`, and the listed faces' signals.
    /// Faces not listed keep what they have. Never touches ids, boxes or embeddings.
    pub fn set_analysis(&self, photo: PhotoId, signals: PhotoSignals, faces: &[(FaceId, FaceSignals)]) -> Result<()>;
    /// The columns `PhotoAnalysis` needs, with the photo's faces and the frames of its burst.
    pub fn photo_analysis(&self, event: EventId, photo: PhotoId) -> Result<Option<PhotoAnalysisRow>>;
}
pub struct PhotoAnalysisRow { pub photo: PhotoRow, /** `None` = not analysed. */ pub signals: Option<PhotoSignals>,
    pub score: Option<f32>, pub auto_hidden: bool,
    /// Face id, box in pixels, detection score, signals (`None` = not analysed).
    pub faces: Vec<(FaceId, BBox, f32, Option<FaceSignals>)>,
    /// The burst's frames in capture order: photo id, score, best, hidden.
    pub burst: Vec<(PhotoId, Option<f32>, bool, bool)> }
```

Behaviour:
- **Exclusion**, under the `jobs` lock as `rebuild` does: `analyse` is refused while indexing (`indexing_running`) or a rebuild (`rebuild_running`) runs; `start` and `rebuild` are refused with `analysis_running` while a backfill runs. Lock order: `jobs`, `rebuilds`, `analyses`, then one cell. `forget` stops and awaits the backfill too. `analyse` needs the analyzer (`models_not_ready`).
- **Per photo**: skip (count in `skipped`) when the source is missing or its size or modified time differ from the row, or it cannot be decoded. Otherwise decode (through `resolve`), wait for the inference gate, `analyze(&img, &AnalyzeOpts::INDEX)`, then match: take detection and stored-face pairs in order of falling `iou`, each used once, stopping below `BACKFILL_IOU_MIN`. `rel_size` is computed over the **stored** boxes. Matched faces get `face_signals` (landmarks, norm and blur from the detection; the grader asked as in indexing); unmatched stored faces are left as they are; unmatched detections are dropped. `set_analysis` then stores the photo's signals.
- **End of run**: if any photo was analysed, `recompute_cleanup`. Final states as in the rebuild (`Done`, `Cancelled`, `Error`).
- **Routes**: `POST /events/{id}/analysis` maps `indexing_running` to 409 "Wait for indexing to finish, or pause it, before analysing photos.", `rebuild_running` to 409 "Thumbnails are being rebuilt. Wait for that to finish, or cancel it.", `models_not_ready` to 409 with the existing models message. `indexing.rs` and `rebuild.rs` map `analysis_running` to 409 "Photos are being analysed. Wait for that to finish, or stop it." `GET …/photos/{pid}/analysis` builds `PhotoAnalysis`: `analysed` per face is "has signals", `main_subject` from the event's ratio, `eyes` from `eye_state`, `score` from `face_score`, boxes as fractions, `dhash` as 16 lower-case hex digits, `burst` in capture order. `GET …/photos/{pid}/preview` serves the cached preview with `private, no-store`.

**Tests:**

`crates/pf-store/tests/analysis.rs`:
- [ ] `photos_to_analyse_lists_old_and_ungraded`; `set_analysis_never_touches_ids_boxes_or_embeddings` (snapshot the face rows before and after: equal except the signal columns).

`crates/pf-indexer/tests/analyse.rs` (old rows are made by inserting photos with `analysis: None`, `signals: None` and writing their cache files, as `tests/rebuild.rs` seeds an event):
- [ ] `the_backfill_fills_old_rows`: after `analyse`, every photo has `analysis_ver == ANALYSIS_VERSION`, a dHash and `taken_at`; faces have landmarks, blur and pose; status is `Done` with `done == total`, `skipped == 0`.
- [ ] `ids_and_embeddings_never_change`: the sets of photo ids, face ids, face boxes and embeddings are identical before and after; `face_count` is unchanged; no row was added to or removed from `faces` (compare `MAX(id)` and the count).
- [ ] `a_face_that_is_no_longer_detected_keeps_null_signals`: a stored photo with two face rows whose file now shows one face: the matching row is filled, the other stays NULL, nothing is deleted.
- [ ] `a_new_detection_is_not_added`: one stored face, file shows two: still one face row.
- [ ] `changed_or_missing_sources_are_skipped`: one file deleted, one rewritten with a new size: `skipped == 2`, their rows untouched, the rest done.
- [ ] `an_upload_is_analysed_from_the_data_folder`: a photo under `UPLOAD_PREFIX` is filled.
- [ ] `the_backfill_grades_ungraded_photos_once_the_models_are_on`: index with an empty slot, fill the slot with `FakeGrader`, `analyse`: extras are now present and `graded == true`; a second `analyse` has `total == 0`.
- [ ] `bursts_exist_after_the_backfill`: old rows that form a burst get a `burst_id`.
- [ ] `backfill_indexing_and_rebuild_exclude_each_other`: all six orderings give the error codes above; `cancel_analysis` ends `Cancelled` and a new run may start; `forget` during a run returns only after it stopped.

`crates/pf-server/src/admin/analysis.rs`:
- [ ] `analysis_status_and_commands`: `GET` is `idle` with zeros; `POST start` then polling reaches `done`; the 409s carry the messages above.
- [ ] `photo_analysis_reports_signals_and_the_burst`: for a fixture burst of three (one blink): `faces[0].eyes == "closed"` on the blink frame, `main_subject`, `score`, box fractions within 0..=1, `burst.len() == 3` with one `best` and the blink `hidden`; a photo of another event is 404.
- [ ] `an_unanalysed_photo_says_so`: `analysed: false`, faces with `analysed: false` and `eyes: "unknown"`.
- [ ] `the_admin_preview_is_served`: 200 with a JPEG; 404 for another event's photo.
- [ ] Run `cargo test -p pf-store -p pf-indexer -p pf-server`, the gate, and commit `feat: analyse already-indexed photos without changing ids`.

### Task 10: Uploads in the web apps

**Depends on:** Task 7.

**Context.** Guests add photos from the gallery; the owner approves them in a new "Uploads" tab of the event page. The API methods and mocks exist (Task 0): `GuestApi.uploads()` and `uploadPhoto(file, name, opts)`, `AdminApi.uploads`, `uploadThumbUrl`, `decideUploads`, `exportUploads`. One upload runs at a time per phone. Only JPEG and PNG are accepted; iPhones convert HEIC to JPEG in a browser file picker.

**Files:**
- Create: `web/guest/src/lib/{uploadQueue.ts,uploadQueue.test.ts}`; modify `web/guest/src/components/UploadSheet.tsx`; create `web/guest/src/components/UploadSheet.test.tsx`; modify `web/guest/src/screens/Gallery.tsx`
- Modify: `web/admin/src/components/UploadsPanel.tsx`; create `web/admin/src/components/UploadsPanel.test.tsx`; modify `web/admin/src/screens/{EventDetail.tsx,Log.tsx}`, `web/admin/src/screens/Log.test.ts`

**Interfaces:**
- Consumes: the API methods above; `EventPublic.uploads_open`; `EventAdmin.pending_uploads`.
- Produces:

```ts
// lib/uploadQueue.ts
export type UploadItem = { name: string; state: 'waiting' | 'sending' | 'done' | 'failed'; sent: number; total: number; error?: string };
export interface UploadQueue {
  /** Adds files; ones that are not image/jpeg or image/png, or larger than maxBytes, fail at once with a message. */
  add(files: File[]): void;
  readonly items: UploadItem[];
  subscribe(listener: () => void): () => void;
  /** Stops after the file being sent. */
  cancel(): void;
}
export function createUploadQueue(api: Pick<GuestApi, 'uploadPhoto'>, limits: { maxBytes: number; remaining: number; limit: number }, sleep?: (ms: number) => Promise<void>): UploadQueue;
```

Queue rules: strictly one request at a time, in the order added. A 429 waits `retryAfterSecs` (default 3, at most 30) and sends the same file again, up to 5 times. `upload_limit`, `uploads_off`, `uploads_closed` and a session error fail the file and every file still waiting with the server's message. Any other error fails that file and moves on. Files beyond `remaining` fail at once with "This album allows {limit} photos per guest."

Guest: the gallery menu gets "Add your photos" when `event.uploads_open`. It opens `UploadSheet`: a line "{used} of {limit} added. The host looks at each photo before it joins the album.", a file input (`accept="image/jpeg,image/png"`, `multiple`), the list with a progress bar per file, and "Done". A session error calls `onSessionError`.

Admin: `EventDetail` adds the tab `{ id: 'uploads', label: 'Uploads' }` after Photos, with the pending count as a badge when above 0 (`data-testid="uploads-badge"`); the phone dock uses the `photos` icon for it. `UploadsPanel`: a status filter (Waiting / Approved / Rejected), a grid of thumbnails with guest name, file name and size, checkboxes with "Select all", "Approve" and "Reject" (reject asks to confirm: "Reject {n} photos? They are deleted."), a note after approving ("Approved. They appear in the album once indexed."), and under Approved an "Export guest uploads" row: a folder path field and a button, then "Copied {copied}, skipped {skipped} already there." `Log.tsx` describes an `upload` entry as "Added a photo: {name}".

**Tests:**
- [ ] `uploadQueue.test.ts`: `sends one file at a time in order`; `a wrong type or an oversized file fails without a request`; `waits for Retry-After and sends the same file again`; `stops everything when the album stops taking photos`; `files past the allowance fail at once`; `cancel lets the current file finish and drops the rest`.
- [ ] `UploadSheet.test.tsx`: `shows the allowance`; `shows progress and the server's message for a refused photo`; `a signed-out error leaves the sheet through onSessionError`.
- [ ] `UploadsPanel.test.tsx`: `lists waiting uploads with the guest's name`; `approve sends the selected ids and refreshes the count`; `reject asks first`; `export shows what was copied`; `an empty queue says so` ("No photos are waiting.").
- [ ] `Log.test.ts`: `describes an upload`.
- [ ] Run `npm --prefix web run build`, `npm --prefix web test`, and commit `feat: add-your-photos for guests and an uploads queue for the host`.

### Task 11: Analysis panel

**Depends on:** Task 0 for the API and mock; Task 9 for the check against a real server.

**Context.** The owner must be able to see what the analysis decided, photo by photo, to judge the defaults by eye before Phase 2 uses them. The Photos tab (`web/admin/src/components/PhotosPanel.tsx`) lists an event's photos with filters All / Shared / Not shared. This task adds the filters "In a burst" and "Hidden", an "Analysis" action on a photo that opens `AnalysisPanel`, and "Analyse photos" in the Indexing tab (`AnalysePhotos`, placed in `IndexPanel.tsx` under `RebuildThumbs`, which is its model).

**Files:**
- Modify: `web/admin/src/components/{AnalysisPanel.tsx,AnalysePhotos.tsx,PhotosPanel.tsx,IndexPanel.tsx}`
- Create: `web/admin/src/components/{AnalysisPanel.test.tsx,AnalysePhotos.test.tsx,PhotosPanel.filters.test.tsx,AnalysisPanel.css}`

**Interfaces:**
- Consumes: `api.photoAnalysis`, `photoPreviewUrl`, `analysisStatus`, `analysisCommand`, `eventPhotos` with `filter: 'in_burst' | 'hidden'`, `EventAdmin.unanalysed_count`.

`AnalysisPanel` (a dialog, `Dialog` from `@photofinder/shared/navigation`):
- the preview with one outlined box per face (positioned from the fractions; main subjects solid, background faces dashed), numbered;
- a table, one row per face: number, "Main" or "Background", size (`rel_size` as %), sharpness (`blur` rounded), eyes ("Open", "Closed", "Can't tell"), eye opening (`eye_ratio` to 2 decimals or "not measured"), quality, smile (as %), tilt (`roll` in degrees), turn (`yaw`), score;
- a line for the photo: capture time and "from the camera" or "from the file date", score, "Best of its burst" / "Hidden as a bad shot" where true;
- the burst strip: thumbnails of `burst` in order with each score, the best marked "Best", hidden ones marked "Hidden"; clicking one loads that photo's analysis;
- when `analysed` is false: "This photo has not been analysed yet. Run Analyse photos in the Indexing tab."; when `graded` is false and it is analysed: "Eyes, quality and smile need the extra models (Settings)."

`AnalysePhotos`: a line "{n} photos have not been analysed" when `unanalysed_count > 0`, the button "Analyse photos", a progress line with "Stop" while running (polling every second as `RebuildThumbs` does), then "Analysed {done - skipped}, skipped {skipped}." Disabled with the reason while indexing or a rebuild runs (409 messages from the server are shown as they are). `PhotosPanel` also shows the folder `.keepsake-uploads` as "Guest uploads".

**Tests:**
- [ ] `AnalysisPanel.test.tsx`: `draws a box per face and marks background faces`; `shows Can't tell for unknown eyes and not measured without the extra models`; `marks the best and the hidden frames of the burst`; `clicking a burst frame loads its analysis`; `says when a photo has not been analysed`.
- [ ] `AnalysePhotos.test.tsx`: `shows how many photos are waiting`; `starts, shows progress and can be stopped`; `shows the server's reason when indexing is running`; `reports analysed and skipped counts`.
- [ ] `PhotosPanel.filters.test.tsx`: `the burst and hidden filters ask the server with in_burst and hidden`; `the uploads folder is labelled Guest uploads`; `Analysis opens the panel for that photo`.
- [ ] Run `npm --prefix web run build`, `npm --prefix web test`, and commit `feat: per-photo analysis panel and Analyse photos`.

---

## Wave 4

### Task 12: Phase 1 browser tests and docs

**Depends on:** Tasks 1 to 11.

**Files:**
- Create: `web/e2e/tests/suite-phase1.spec.ts` (the name sorts after `smoke.spec.ts`, which sets the admin password; one worker runs the files in name order)
- Modify: `docs/smoke-test.md`, `README.md`, `docker-compose.yml` (comments only)

**Context.** The Playwright suite drives the release binary with the real models (`web/e2e/global-setup.ts`; build with `pwsh scripts/build.ps1`, run `cargo xtask fetch-assets` first so `assets/models` holds the extra models). `smoke.spec.ts` shows the helpers for logging in, creating an event from `assets/sample-event` and entering as a guest. The new file creates its own event ("Phase one") from a temp copy of the sample folder and never changes the smoke event.

- [ ] **Step 1.** Write the flows, serial:
  - `settings: expiry, uploads and analysis settings save and survive a reload`.
  - `expiry: a closed album shows its closing date and comes back when extended`: set "Link works until" to a minute ago; the guest page shows "This album closed on"; the events list shows "Closed"; clear it; the guest's old session lists photos again without the password.
  - `expiry: downloads close before the link`: with "Downloads close at" in the past the gallery has no download control and `GET …/download` is 403.
  - `uploads: a guest adds a photo, the host approves it, it appears`: turn uploads on; as a guest choose `assets/samples/t1.jpg`; the sheet shows "1 of 50 added"; the Uploads tab badge shows 1; approve; within 30 s the guest's All photos count is one higher and the new tile opens.
  - `uploads: a rejected photo never appears and a text file is refused`.
  - `uploads: export writes Guest uploads/<name>/`: export to a temp folder and check the file exists (Node `fs`).
  - `analysis: the extra models switch on and Analyse photos fills the panel`: turn on "Extra photo analysis" in Settings and wait for "On"; run "Analyse photos"; open a photo's Analysis: a face row shows a sharpness number and eyes other than "not measured".
  - `analysis: a burst shows in the panel`: before indexing, copy one sample photo three times into the event folder with modified times 1 s apart (Node `fs.utimes`); after indexing the "In a burst" filter lists 3 and the panel's strip has three frames with one "Best".
  - `ids are stable across the backfill`: record a photo's thumbnail URL before "Analyse photos"; the same URL serves the same bytes after.
- [ ] **Step 2.** Run `pwsh scripts/build.ps1; npm --prefix web/e2e test`. All pass, the smoke tests included.
- [ ] **Step 3.** `docs/smoke-test.md`: add a "Phase 1" section listing the manual checks of Task 13. `README.md`: new sections "Closing the link on a date", "Letting guests add photos" (where files live: `data/uploads`; the photo folder is never written; how to export; JPEG and PNG only), "Photo analysis" (what the extra models are, 28 MB, the licence caveat with a pointer to `THIRD-PARTY-NOTICES.md`, "Analyse photos" for older events, that thresholds are untuned defaults); extend "Model licence". `docker-compose.yml`: a comment on the data volume that guest uploads are stored under `/data/uploads` and that an export destination must be a path inside the container, for example `/data/export`.
- [ ] **Step 4.** Run the wave gate and commit `test(e2e): settings, expiry, uploads and analysis; docs for phase 1`.

## Wave 5

### Task 13: Phase 1 checkpoint (gate for Phase 2)

**Depends on:** Task 12. No code. Phase 2 does not start until every box is ticked and the user has seen the result.

- [ ] **Fixture tests.** `cargo test --workspace` and `cargo test -p pf-inference -p photofinder --release -- --ignored` pass; `npm --prefix web test` and `npm --prefix web/e2e test` pass.
- [ ] **Computer-use test** (the `orca-computer-use` or `claude-in-chrome` skill against `target\release\photofinder.exe` with a fresh `--data-dir` and the sample event; a phone-sized window for the guest):
  1. Event settings: every Phase 1 control saves, shows its note, and reads back after a reload; a refused date shows the server's sentence.
  2. Expiry: set the link to close in two minutes; watch an open guest page change to "This album closed on …" within one heartbeat of the time passing; extend; the page works again.
  3. Uploads: add three photos from the guest page (one a renamed text file); the queue shows two; approve one, reject one; the approved one appears for the guest; the photo folder's file list is unchanged; export works.
  4. Analysis: turn the extra models on, run "Analyse photos", open ten photos' panels including a group photo and a burst made by copying a file. Boxes sit on faces; background faces are dashed; the eye column is "Open" on clearly open eyes.
  5. With the user's own photos if they offer some: one known blink and one known blurry face read as "Closed" and low sharpness. Write the observed `eye_ratio` and `blur` values in the checkpoint notes; if the defaults look wrong, change only the constants in `pf_core::config` in a follow-up commit, with the observations in the message.
  6. Tunnel budget: with the free link running, "Live now" stays under the soft limit while four phones upload.
- [ ] **Report** to the user: what passed, the observed signal values, and any constant changed. Wait for the go-ahead.

---

# Phase 2

Starts only after Task 13's go-ahead. The analysis data Phase 2 builds on is the data the user checked there.

## Phase 2 shared contract (final names)

### Constants, `pf_core::config` (Task 14)

```rust
/// Two faces closer than this cosine may be one person: [Strict, Normal, Loose].
pub const PEOPLE_COS: [f32; 3] = [0.50, 0.45, 0.40];
pub const PEOPLE_KNN: usize = 30;
/// A good face starts a person when this many good faces, itself included, are within the threshold.
pub const PEOPLE_MIN_CORE: usize = 3;
/// A face may start a person ("seed") only at or above these.
pub const SEED_MIN_DET: f32 = 0.70;
pub const SEED_MIN_FACE_PX: f32 = 80.0;        // box short side
pub const SEED_MAX_YAW: f32 = 0.25;
pub const SEED_MIN_BLUR: f32 = 40.0;
pub const SEED_MIN_QUALITY: f32 = 0.35;        // only when quality was measured
/// A face may join a person ("attach") only at or above these; below, it stays ungrouped.
pub const ATTACH_MIN_DET: f32 = 0.50;
pub const ATTACH_MIN_EYE_PX: f32 = 10.0;       // distance between the eyes
/// Two people whose centres are within the threshold minus this are suggested as one.
pub const MERGE_SUGGEST_BELOW: f32 = 0.08;
/// A correction finds its face again in a re-indexed photo at or above this cosine.
pub const PIN_REATTACH_MIN: f32 = 0.60;
/// Faces remembered per correction.
pub const PIN_FACES_PER_ACTION: usize = 20;
/// Photos with more people than this say nothing about families.
pub const FAMILY_MAX_PEOPLE_IN_PHOTO: usize = 12;
/// Two people are family candidates once their shared-photo weight reaches this.
pub const FAMILY_MIN_WEIGHT: f32 = 1.5;
/// Family members a guest may add.
pub const FAMILY_MEMBERS_MAX: usize = 6;
/// "Group" on a person's page: this many main subjects or more. "With others": 2 up to this minus 1.
pub const GROUP_MIN_FACES: u32 = 5;
pub const LINK_TOKEN_BYTES: usize = 24;
```

### Database, `010_people.sql` (Task 14)

```sql
CREATE TABLE persons (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  name TEXT, hidden INTEGER NOT NULL DEFAULT 0, is_couple INTEGER NOT NULL DEFAULT 0,
  pinned INTEGER NOT NULL DEFAULT 0,          -- the owner corrected, named or shared it: survives regrouping
  created_at INTEGER NOT NULL);
ALTER TABLE faces ADD COLUMN person_id INTEGER;   -- cleared by the store when its person is deleted
CREATE INDEX faces_person ON faces(person_id);
-- A correction: "the face in the photo at rel_path that looks like embedding is / is not person_id".
-- Keyed on the path and the embedding, so it survives new photo and face ids.
CREATE TABLE person_pins (
  id INTEGER PRIMARY KEY,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('is', 'is_not')),
  rel_path TEXT NOT NULL, embedding BLOB NOT NULL);
CREATE INDEX person_pins_event ON person_pins(event_id);
CREATE TABLE person_distinct (               -- "not the same person" (a dismissed suggestion), a < b
  a INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  b INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE, PRIMARY KEY (a, b)) WITHOUT ROWID;
CREATE TABLE merge_suggestions (             -- replaced by every regroup, a < b
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  a INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  b INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  score REAL NOT NULL, PRIMARY KEY (a, b)) WITHOUT ROWID;
CREATE TABLE families (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  name TEXT, status TEXT NOT NULL CHECK (status IN ('suggested', 'accepted', 'dismissed')),
  created_at INTEGER NOT NULL);
CREATE TABLE family_members (
  family_id INTEGER NOT NULL REFERENCES families(id) ON DELETE CASCADE,
  person_id INTEGER NOT NULL REFERENCES persons(id) ON DELETE CASCADE,
  PRIMARY KEY (family_id, person_id)) WITHOUT ROWID;
CREATE TABLE share_links (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  token TEXT NOT NULL UNIQUE,
  person_id INTEGER REFERENCES persons(id) ON DELETE CASCADE,
  family_id INTEGER REFERENCES families(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL, revoked_at INTEGER,
  CHECK ((person_id IS NULL) <> (family_id IS NULL)));
ALTER TABLE guests ADD COLUMN link_id INTEGER;
CREATE TABLE guest_not_me (
  guest_id INTEGER NOT NULL REFERENCES guests(id) ON DELETE CASCADE,
  photo_id INTEGER NOT NULL, PRIMARY KEY (guest_id, photo_id)) WITHOUT ROWID;
-- A hidden photo the owner chose to show. Keyed on the path so it survives re-analysis and re-indexing.
CREATE TABLE photo_unhide (
  event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, PRIMARY KEY (event_id, rel_path)) WITHOUT ROWID;
-- Goes up with every correction; a regroup that started on an older value throws its result away.
ALTER TABLE events ADD COLUMN people_rev INTEGER NOT NULL DEFAULT 0;
```

Task 14 also makes `update_event` add one to `exclusion_rev` when `cleanup` or `cleanup_strictness` changes, so open guest pages reload their lists on the next heartbeat (the existing `X-Exclusion-Rev` mechanism).

### DTOs, `pf_core::api` (Task 14; new fields on existing DTOs are `#[ts(optional)]` and omitted when `None`)

```rust
pub enum Scope { Mine, All, Family, Together, Link }
pub struct PhotosQuery { /* existing */ pub show_hidden: Option<bool> }
pub struct PhotoItem { /* existing */
    /// The other frames of this tile's burst, in list order. Present only on a collapsed tile.
    pub similar: Option<Vec<PhotoItem>>,
    /// A hidden shot, listed because the guest asked to see hidden ones.
    pub hidden: Option<bool> }
pub struct PhotoPage { /* existing; `total` counts tiles */
    /// Photos hidden as bad shots in this list (whether or not they are being shown).
    pub hidden_count: Option<u32>,
    /// Every frame, collapsed ones included.
    pub all_count: Option<u32> }
pub struct GuestSessionInfo { /* existing */ pub family_count: Option<u32>, pub link_label: Option<String> }
pub struct EventPublic { /* existing */ pub guest_family: Option<bool>, pub cleanup: Option<CleanupMode>,
    /// Present when the request carried `k`: whether that link is live.
    pub link_ok: Option<bool> }
pub struct EnterRequest { /* existing */ #[serde(default)] pub link: Option<String> }
pub struct NotMeRequest { pub photo_id: i64, pub not_me: bool }
pub struct FamilyInfo { pub count: u32, pub max: u32 }

pub struct PersonSummary { pub id: i64, pub name: Option<String>, pub photo_count: u32, pub face_count: u32,
    pub hidden: bool, pub is_couple: bool, pub pinned: bool, pub cover_face_id: Option<i64> }
pub struct MergeSuggestion { pub a: i64, pub b: i64, pub score: f32 }
pub enum FamilyStatus { Suggested, Accepted, Dismissed }
pub struct FamilySummary { pub id: i64, pub name: Option<String>, pub status: FamilyStatus, pub person_ids: Vec<i64> }
pub struct PeopleList { pub people: Vec<PersonSummary>, pub suggestions: Vec<MergeSuggestion>,
    pub families: Vec<FamilySummary>, pub regrouping: bool, pub ungrouped_faces: u32 }
pub struct PersonPatch { /* all optional; name uses double_option */ pub name: Option<Option<String>>, pub hidden: Option<bool>, pub is_couple: Option<bool> }
pub struct MergeRequest { pub into: i64, pub from: Vec<i64> }
pub enum SplitTo { New, Nobody, Person }
pub struct SplitRequest { pub face_ids: Vec<i64>, pub to: SplitTo, pub person_id: Option<i64> }
pub struct SplitResult { pub person_id: Option<i64> }
pub struct DistinctRequest { pub a: i64, pub b: i64 }
pub enum PersonGroupFilter { Any, Alone, WithOthers, Group }
pub struct PersonFace { pub face_id: i64, pub photo_id: i64 }
pub struct PersonFacePage { pub items: Vec<PersonFace>, pub total: u32, pub next_offset: Option<u32> }
pub struct FamilyPatch { pub status: Option<FamilyStatus>, pub name: Option<Option<String>> }
pub enum LinkKind { Person, Family }
pub struct LinkCreate { pub kind: LinkKind, pub target_id: i64 }
pub struct ShareLink { pub id: i64, pub kind: LinkKind, pub target_id: i64, pub label: String,
    /// `/e/{slug}/?k={token}`; the dashboard puts the public address in front.
    pub path: String, pub created_at: i64, pub revoked: bool, pub visits: u32 }
pub struct UnhideRequest { pub photo_ids: Vec<i64>, pub unhidden: bool }
pub struct UnhideResult { pub changed: u32 }
pub struct AdminPhoto { /* existing */ pub unhidden: Option<bool> }
```

### `pf_indexer` (Task 14 adds both as no-ops; Task 19 fills them)

```rust
impl IndexManager {
    /// Regroups the event's people in the background. While one runs, another call asks for one more run after it.
    pub fn regroup(self: &Arc<Self>, event: EventId);
    pub fn regrouping(&self, event: EventId) -> bool;
}
```

### HTTP

Guest (`/e/{slug}/api`):

| Route | Auth | Response |
|---|---|---|
| `GET /event[?k=token]` | none | `EventPublic` with `guest_family`, `cleanup`, and `link_ok` when `k` was sent |
| `POST /enter` with `link` | none | as today; 410 `link_gone`, "This link is no longer active. Ask the hosts for a new one.", when the password is right and the link is revoked, unknown, or person links are off |
| `GET /photos?scope=…&show_hidden=…` | session | `PhotoPage` with `similar`, `hidden`, `hidden_count`, `all_count`. `family`, `together`: 403 `family_off`, 409 `no_selfie`, 409 `no_family`. `link`: 404 without a link, 410 `link_gone` |
| `GET /photo-ids?scope=…&show_hidden=…` | session | `all`, `link`: the ids of the tiles' shown frames. `mine`, `family`, `together`: every frame |
| `POST /selfie?member=1` | session | as `/selfie`; adds a family member; 403 `family_off`, 409 `no_selfie`, 409 `family_full` |
| `GET /family`, `POST /family/clear` | session | `FamilyInfo` |
| `POST /not-me` | session | 204 |

Admin (`/admin/api`, admin session):

| Route | Body | Response |
|---|---|---|
| `GET /events/{id}/people` | none | `PeopleList` |
| `POST /events/{id}/people/regroup` | none | `PeopleList` (with `regrouping: true`) |
| `PATCH /events/{id}/people/{pid}` | `PersonPatch` | `PersonSummary` |
| `GET /events/{id}/people/{pid}/photos?group=&with=1,2&main_only=&offset=&limit=` | none | `AdminPhotoPage` |
| `GET /events/{id}/people/{pid}/faces?offset=&limit=` | none | `PersonFacePage` |
| `POST /events/{id}/people/merge` | `MergeRequest` | `PersonSummary` of `into` |
| `POST /events/{id}/people/split` | `SplitRequest` | `SplitResult` |
| `POST /events/{id}/people/distinct` | `DistinctRequest` | 204 |
| `PATCH /events/{id}/families/{fid}` | `FamilyPatch` | `FamilySummary` |
| `GET /events/{id}/faces/{fid}/crop` | none | JPEG, 160 px square |
| `GET /events/{id}/links`, `POST /events/{id}/links` | `LinkCreate` | `Vec<ShareLink>`, `ShareLink`; 409 `links_off`; 409 `family_not_accepted` |
| `POST /events/{id}/links/{lid}/revoke` | none | `ShareLink` |
| `POST /events/{id}/photos/unhide` | `UnhideRequest` | `UnhideResult` |

### Web (Task 14)

```ts
// AdminApi
people(id: number): Promise<PeopleList>;
regroupPeople(id: number): Promise<PeopleList>;
patchPerson(id: number, personId: number, patch: PersonPatch): Promise<PersonSummary>;
personPhotos(id: number, personId: number, q?: { group?: PersonGroupFilter; with?: number[]; mainOnly?: boolean; offset?: number; limit?: number }): Promise<AdminPhotoPage>;
personFaces(id: number, personId: number, q?: { offset?: number; limit?: number }): Promise<PersonFacePage>;
mergePeople(id: number, into: number, from: number[]): Promise<PersonSummary>;
splitFaces(id: number, body: SplitRequest): Promise<SplitResult>;
markDistinct(id: number, a: number, b: number): Promise<void>;
patchFamily(id: number, familyId: number, patch: FamilyPatch): Promise<FamilySummary>;
faceCropUrl(id: number, faceId: number): string;
links(id: number): Promise<ShareLink[]>;
createLink(id: number, body: LinkCreate): Promise<ShareLink>;
revokeLink(id: number, linkId: number): Promise<ShareLink>;
setUnhidden(id: number, photoIds: number[], unhidden: boolean): Promise<UnhideResult>;

// GuestApi (changed and new)
event(linkToken?: string): Promise<EventPublic>;
photos(q: { scope: Scope; offset: number; limit: number; adjust: number; showHidden?: boolean }): Promise<PhotoPage>;
photoIds(scope: Scope, adjust: number, showHidden?: boolean): Promise<PhotoIds>;
uploadSelfie(jpeg: Blob, opts?: { member?: boolean }): Promise<SelfieTicket>;
family(): Promise<FamilyInfo>;
clearFamily(): Promise<FamilyInfo>;
notMe(photoId: number, notMe: boolean): Promise<void>;
```

---

## Wave 6

### Task 14: Phase 2 contract and plumbing

**Depends on:** Task 13.

**Context.** The same job Task 0 did for Phase 1: everything the Phase 2 tasks share, so they never edit the same file. Nothing a guest or owner can use changes; every new route answers 501 and the People tab is an empty placeholder.

**Files:**
- Modify: `crates/pf-core/src/{config.rs,api.rs}`, `crates/pf-core/tests/contract.rs`
- Create: `crates/pf-store/migrations/010_people.sql`, `crates/pf-store/src/{people.rs,cleanup.rs}` (module docs only); modify `crates/pf-store/src/{lib.rs,rows.rs,guests.rs,events.rs}`, `crates/pf-store/tests/store.rs`
- Modify: `crates/pf-people/{Cargo.toml,src/lib.rs}` (dependencies `pf-core`, `pf-analysis`; the five `pub mod` lines); create empty `crates/pf-people/src/{knn,cluster,pins,suggest,families}.rs`; modify `crates/pf-indexer/Cargo.toml` (add `pf-people`), `Cargo.lock`
- Modify: `crates/pf-indexer/src/manager.rs` (the two no-op methods)
- Modify: `crates/pf-server/src/guest/mod.rs` and `crates/pf-server/src/admin/mod.rs` (routes); create `crates/pf-server/src/guest/{family,link,not_me,collapse}.rs`, `crates/pf-server/src/admin/{people,links,cleanup}.rs`, `crates/pf-server/src/faces.rs` with placeholder handlers; modify `crates/pf-server/src/lib.rs`, `crates/pf-server/src/admin/tests.rs` (route rows), `crates/pf-server/src/guest/photos.rs` (the three new `Scope` arms answer 501; `show_hidden` is read and ignored), `crates/pf-server/src/guest/enter.rs` (`link_id: None` in `NewGuest`)
- Regenerate `web/shared/src/generated/`; modify `web/shared/src/index.ts`, `web/admin/src/{api.ts,mock.ts}`, `web/guest/src/{api.ts,mock.ts}`
- Create: `web/admin/src/components/{PeoplePanel,PersonPage,FamilyList,LinkList}.tsx` and `web/guest/src/components/SimilarStack.tsx` returning `null`; modify `web/admin/src/screens/EventDetail.tsx` (tab `{ id: 'people', label: 'People' }` after Photos, rendering `<PeoplePanel event={event} />`, shown only when `event.features.people_enabled`)

**Interfaces:** Produces everything under "Phase 2 shared contract", and in `pf-store`: `GuestRow.link_id: Option<i64>`, `NewGuest.link_id: Option<i64>`, `EventRow.people_rev: i64`.

Component props (final): `PeoplePanel({ event })`, `PersonPage({ event, person, people, onBack, onChange })`, `FamilyList({ event, families, people, onChange })`, `LinkList({ event })`, `SimilarStack({ count, open, onToggle })`.

- [ ] **Step 1 (tests first).** `crates/pf-core/tests/contract.rs`: `scope_has_five_values` (`"family"`, `"together"`, `"link"` parse); `collapsed_items_serialise_without_empty_fields` (a `PhotoItem` with the new fields `None` has exactly today's keys; with `similar` it nests items); `split_request_json` (`{"face_ids":[1],"to":"new"}` parses with `person_id: None`); `person_patch_tells_null_from_absent`; `people_thresholds_are_ordered` (`PEOPLE_COS` falls from Strict to Loose and every value is within 0.35..=0.55; `ATTACH_MIN_DET < SEED_MIN_DET`; `PIN_REATTACH_MIN > PEOPLE_COS[0]`).
- [ ] **Step 2.** `crates/pf-store/tests/store.rs`: `migration_010_keeps_existing_rows` (open a database made with migrations 001 to 009 holding an event, a photo with a face and a guest; after 010 the face has `person_id` NULL, the guest `link_id` NULL, `people_rev == 0`); `changing_cleanup_bumps_the_list_revision` (`exclusion_rev` goes up by one when `cleanup` or `cleanup_strictness` changes and not for another feature).
- [ ] **Step 3.** `admin/tests.rs`: rows for the new admin routes in `every_route_requires_admin_session`. In `guest/not_me.rs` tests: `people_routes_need_a_session` (`/family`, `/family/clear`, `/not-me` are 401 without a cookie).
- [ ] **Step 4.** Run them: they fail. Implement everything in **Files**.
- [ ] **Step 5.** Run the wave gate: passes, existing tests changed only where a struct literal gained a field.
- [ ] **Step 6.** Commit `feat: contract and plumbing for people, links and cleanup`.

---

## Wave 7 (4 parallel)

### Task 15: Clustering

**Depends on:** Task 14.

**Context.** `pf-people` is a pure crate: no database, no files. This task groups an event's faces into people. The method is the one Immich documents (reimplemented from the description, not from its AGPL code): an exact kNN graph over the L2-normalised embeddings, then DBSCAN-style growth where only good faces may start a person and weaker faces may only join one. On top come three constraints: two faces of one photo are never one person; a face the owner pinned to a person stays with that person and pulls its look-alikes along; a face the owner moved out of a person never rejoins it. A wedding has 5,000 to 50,000 faces, so the kNN is brute force, split over threads with `std::thread::scope`.

**Files:**
- Modify: `crates/pf-people/src/{lib.rs,knn.rs,cluster.rs,pins.rs,suggest.rs}`; create `crates/pf-people/tests/cluster.rs`

**Interfaces:**
- Consumes: `FaceSignals`, `FaceId`, `PhotoId`, the Task 14 constants, `pf_analysis::eye_distance`.
- Produces:

```rust
pub type PersonKey = i64;
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Grade { Seed, Attach, Skip }
/// Whether a face may start a person, only join one, or is left out. A face without signals can at most attach.
pub fn grade(det_score: f32, box_short_side: f32, signals: Option<&FaceSignals>) -> Grade;

pub struct FaceIn { pub id: FaceId, pub photo: PhotoId, pub embedding: Vec<f32>, pub grade: Grade,
    /// The owner pinned this face to this person.
    pub fixed: Option<PersonKey>,
    /// People this face must never join.
    pub never: Vec<PersonKey> }
pub struct Group { /** The pinned person this group is, if any. */ pub person: Option<PersonKey>, pub faces: Vec<FaceId> }
/// Faces that are in no returned group are ungrouped. Deterministic for a given input.
pub fn cluster(faces: &[FaceIn], cos_min: f32, threads: usize) -> Vec<Group>;

// knn.rs
/// For each vector its `k` nearest others by cosine, best first (the vectors are unit length).
pub fn knn(embeddings: &[&[f32]], k: usize, threads: usize) -> Vec<Vec<(u32, f32)>>;

// pins.rs
pub struct Pin { pub person: PersonKey, pub is: bool, pub rel_path: String, pub embedding: Vec<f32> }
/// For each pin the face it names now: the face of the photo at `rel_path` with the highest cosine to
/// the pin's embedding, when that is at least PIN_REATTACH_MIN. `faces` is `(id, rel_path, embedding)`.
pub fn resolve_pins(pins: &[Pin], faces: &[(FaceId, &str, &[f32])]) -> Vec<Option<FaceId>>;

// suggest.rs
/// Which earlier person each new unpinned group continues: the one it shares the most faces with,
/// each person used once, largest overlap first. `None` = a new person.
pub fn keep_ids(old: &HashMap<FaceId, PersonKey>, groups: &[Vec<FaceId>]) -> Vec<Option<PersonKey>>;
/// Pairs that look like one person: centre cosine at least `cos_min - MERGE_SUGGEST_BELOW`, never
/// in one photo together, not marked distinct. Best first, `a < b`.
pub fn merge_suggestions(centres: &[(PersonKey, Vec<f32>)], share_a_photo: &dyn Fn(PersonKey, PersonKey) -> bool,
    distinct: &HashSet<(PersonKey, PersonKey)>, cos_min: f32) -> Vec<(PersonKey, PersonKey, f32)>;
/// Where one new face goes during live indexing: the person of its nearest grouped neighbour at or above
/// `cos_min` that is not already in the new face's photo. `neighbours` is best first.
pub fn attach_one(neighbours: &[(FaceId, f32)], person_of: &dyn Fn(FaceId) -> Option<PersonKey>,
    in_same_photo: &HashSet<PersonKey>, cos_min: f32) -> Option<PersonKey>;
```

The rules:

- **Grade.** `Skip` when `det_score < ATTACH_MIN_DET`, or signals are present and the eye distance is under `ATTACH_MIN_EYE_PX`. `Seed` when signals are present and `det_score >= SEED_MIN_DET`, `box_short_side >= SEED_MIN_FACE_PX`, `|yaw| <= SEED_MAX_YAW`, `blur >= SEED_MIN_BLUR` and (quality not measured or `>= SEED_MIN_QUALITY`). Otherwise `Attach`.
- **Graph.** `knn` with `k = PEOPLE_KNN` over the `Seed` and `Attach` faces; keep edges with cosine at least `cos_min`.
- **Cores.** A `Seed` face with at least `PEOPLE_MIN_CORE - 1` `Seed` neighbours on kept edges, or any face with `fixed`.
- **A face may join a group** only when the group holds no face of the same photo, the group's person is not in the face's `never`, and the face's `fixed` (if any) equals the group's person or the group has none yet (then the group takes it).
- **Growth.** Visit cores in ascending face id. An ungrouped core starts a group and grows it breadth-first over kept edges between cores, neighbours in best-first order, adding each core that may join. A core that may not join stays free to start its own group.
- **Joining.** Then every ungrouped non-core `Seed` or `Attach` face, in order of falling best edge, joins the group of its best grouped neighbour that it may join. Non-core faces never pull anything else in.
- **Pinned people.** Groups with the same `person` are returned as one group. If that would put two faces of one photo together, the pinned face stays and the other becomes ungrouped.

**Tests** (`tests/cluster.rs`; a local `fn emb(person: usize, wobble: u64) -> Vec<f32>` makes a 512-dim unit vector whose cosine to the same person's other vectors is about 0.75 and to other people's about 0.0; `fn bridge(a, b)` makes one with about 0.5 to both):

- [ ] `two_people_make_two_groups`: 10 seed faces each in different photos: two groups of 10.
- [ ] `weak_faces_join_but_never_start`: 5 `Attach` faces of a third person and no seeds: ungrouped; add 3 seeds of that person: one group of 8.
- [ ] `a_weak_bridge_does_not_merge_two_people`: an `Attach` face made with `bridge(a, b)` joins one group and the groups stay two.
- [ ] `same_photo_faces_never_share_a_person`: two look-alike faces (cosine 0.8) in one photo, each with seeds in other photos: two groups, also when a chain of look-alikes in other photos links them.
- [ ] `a_pin_holds_a_face_and_names_the_group`: a face with `fixed: Some(7)` gives a group with `person: Some(7)` holding its look-alikes; two separate clusters each with a face fixed to 7 come back as one group.
- [ ] `two_pinned_people_in_one_cluster_stay_two`: faces of one tight cluster, one fixed to 7 and one to 8: two groups, every face in exactly one.
- [ ] `never_keeps_a_face_out`: a face with `never: vec![7]` is not in the group of person 7 although it is its nearest; it may start or join another group.
- [ ] `grades_follow_the_gates`: a table over det score, box size, yaw, blur, quality and missing signals.
- [ ] `the_result_is_deterministic`: the same input shuffled gives the same groups (compare as sets of sets) and `threads` 1 and 8 agree.
- [ ] `knn_is_exact`: on 300 random unit vectors `knn(.., 5, 4)` equals a naive computation.
- [ ] `pins_find_their_face_again`: a pin whose embedding has cosine 0.9 to one face of its photo and 0.2 to the other resolves to the first; with only a 0.4 face it resolves to `None`; a pin for a path with no faces is `None`.
- [ ] `ids_continue_by_overlap`: old people {A: f1..f5, B: f6..f8}, new groups [f1..f4, f9] and [f6..f8] and [f10, f11]: `[Some(A), Some(B), None]`; two new groups that both overlap A: the larger overlap keeps A.
- [ ] `suggestions_skip_people_seen_together_and_dismissed_pairs`.
- [ ] `attach_one_respects_the_photo`: the nearest neighbour's person is already in the photo: the next one that is not is chosen; nothing at or above the threshold: `None`.
- [ ] Run `cargo test -p pf-people`, the gate, and commit `feat: group faces into people with gates and constraints`.

### Task 16: Families

**Depends on:** Task 14.

**Context.** A family suggestion comes from who is photographed together. For each photo, every pair of its people gets weight `1 / (k - 1)` where `k` is the number of people in the photo, so one big group shot does not tie everyone to everyone. The couple are in almost every photo and are left out. The resulting graph is split into communities with the Louvain method, written here (a few hundred nodes; no crate). Suggestions are shown to the owner, who accepts or dismisses them.

**Files:**
- Modify: `crates/pf-people/src/families.rs`; create `crates/pf-people/tests/families.rs`

**Interfaces:**
- Produces:

```rust
/// Family suggestions: groups of two or more people, each sorted, the list sorted by first member.
/// `photos` holds the people who are main subjects of each photo.
pub fn family_groups(photos: &[Vec<PersonKey>], couple: &[PersonKey]) -> Vec<Vec<PersonKey>>;
/// The two people in the most photos (ties to the lower id); fewer when there are fewer people.
pub fn likely_couple(photos: &[Vec<PersonKey>]) -> Vec<PersonKey>;
```

Rules: drop the couple from every photo, and duplicates within a photo; skip photos with fewer than 2 or more than `FAMILY_MAX_PEOPLE_IN_PHOTO` people; add `1 / (k - 1)` to each pair; drop pairs whose total is under `FAMILY_MIN_WEIGHT`. Louvain: every node starts alone; visit nodes in ascending id and move each to the neighbouring community with the largest positive modularity gain (resolution 1.0, ties to the lowest community id); repeat until a full pass moves nothing; merge communities into nodes and repeat until nothing changes. Communities of one are not returned.

**Tests:**
- [ ] `two_families_and_one_big_group_photo`: families {1,2,3,4} and {5,6,7,8}, each together in 5 photos, plus one photo of all 8 and 4 strangers: exactly those two groups.
- [ ] `the_couple_does_not_glue_everyone_together`: the same with people 90 and 91 in every photo and passed as `couple`: the same two groups; without passing them, `likely_couple` returns `[90, 91]`.
- [ ] `one_photo_together_is_not_a_family`: two people alone in a single photo: no group; in two photos: a group.
- [ ] `huge_photos_are_ignored`: thirteen people in three photos: no group.
- [ ] `the_result_is_deterministic_and_sorted`.
- [ ] Run `cargo test -p pf-people --test families`, the gate, and commit `feat: family suggestions from who is photographed together`.

### Task 17: Cleanup on the server

**Depends on:** Task 14.

**Context.** Phase 1 stored, for every photo, its burst, whether it is the burst's best frame, its score and `auto_hidden`. This task makes the guest lists use them, driven by the event's `features.cleanup`: `off` (lists as today), `collapse` (a burst is one tile with the other frames inside it), `collapse_hide` (also leaves hidden shots out unless the guest asks). Everything rides in `GET /photos`; there is no new request. A guest's own matches (`mine`, and later `family` and `together`) may collapse but never hide. The owner can show one hidden photo again; that is stored by path. None of this changes which photos a guest may open.

**Files:**
- Modify: `crates/pf-store/src/cleanup.rs`; create `crates/pf-store/tests/cleanup.rs`
- Modify: `crates/pf-server/src/guest/{collapse.rs,photos.rs,tests/exclusion.rs}`, `crates/pf-server/src/admin/cleanup.rs`

**Interfaces:**
- Produces:

```rust
// pf-store/src/cleanup.rs
#[derive(Clone, Debug, PartialEq)]
pub struct ListRow { pub photo: PhotoRow, pub burst_id: Option<PhotoId>, pub burst_best: bool, pub score: Option<f32>,
    /// `auto_hidden` and not shown again by the owner.
    pub hidden: bool }
impl Store {
    /// The event's shared photos with their cleanup columns, by `rel_path`.
    pub fn list_shared_cleanup(&self, event: EventId) -> Result<Vec<ListRow>>;
    /// The same for the listed ids, in the order given; ids that are not shared are left out.
    pub fn shared_cleanup_by_ids(&self, event: EventId, ids: &[PhotoId]) -> Result<Vec<ListRow>>;
    /// Shows hidden photos again (or undoes that). Bumps `exclusion_rev` when anything changed.
    pub fn set_unhidden(&self, event: EventId, ids: &[PhotoId], unhidden: bool) -> Result<u32>;
}

// guest/collapse.rs
pub(super) struct Tile { pub lead: ListRow, pub similar: Vec<ListRow>, /** `lead` is a hidden shot being shown. */ pub lead_hidden: bool }
pub(super) struct Collapsed { pub tiles: Vec<Tile>, pub hidden_count: u32, pub all_count: u32 }
/// `rows` in list order. `own` = the guest's own matches.
pub(super) fn collapse(rows: Vec<ListRow>, mode: CleanupMode, own: bool, show_hidden: bool) -> Collapsed;
pub(super) fn to_item(tile: &Tile, score_of: &dyn Fn(PhotoId) -> Option<f32>) -> PhotoItem;
```

`collapse`:
- `all_count` is `rows.len()`.
- **Hiding** applies only when `mode` is `CollapseHide` and `own` is false. `hidden_count` is the number of hidden rows. Without `show_hidden` they are removed; with it they stay and are marked. If removing would leave nothing of a burst (all of its listed frames are hidden, for instance because its best frame is not shared), the highest-scored of them stays as a normal, unmarked frame and is not counted in `hidden_count`.
- **Collapsing** applies when `mode` is not `Off`: the remaining rows with the same `burst_id` become one tile at the position of the first of them in list order. Its lead is the frame with `burst_best`, else the highest score, else the first; `similar` holds the rest in list order. A burst with one remaining frame is a plain tile.
- With `mode` `Off`: one tile per row, nothing hidden, `hidden_count` 0.

`photos.rs`: `all` builds the list from `list_shared_cleanup`, `mine` from `shared_cleanup_by_ids` over the matches (order by match score, `own` true); pages are cut over tiles, `total` is the number of tiles, `next_offset` counts tiles, and `hidden_count` and `all_count` are sent when the mode is not `Off`. `photo_ids`: `all` gives the lead ids of the tiles under the same `show_hidden`; `mine` gives every matched id, as today. The file keeps reading photos only through shared queries: in `crates/pf-server/src/guest/tests/exclusion.rs`, `guest_code_uses_only_shared_photo_queries` gets `collapse.rs` added to its list and accepts the two new store methods as shared queries.

`POST /events/{id}/photos/unhide`: `set_unhidden` for the ids that belong to the event; `GET /events/{id}/photos` items carry `unhidden` (Task 14 added the field; fill it here in `admin/cleanup.rs` through a helper the photo list calls).

**Tests:**

`crates/pf-store/tests/cleanup.rs`:
- [ ] `rows_carry_cleanup_columns_and_skip_excluded_photos`; `unhiding_is_by_path_and_survives_reindexing` (un-hide a photo, replace it with `insert_photo` at the same path with `auto_hidden` set again through `apply_cleanup`: `hidden == false`); `unhide_bumps_the_list_revision_once`.

`crates/pf-server/src/guest/collapse.rs` (pure; `fn row(id, burst, best, score, hidden)`):
- [ ] `off_changes_nothing`.
- [ ] `a_burst_becomes_one_tile_led_by_its_best_frame`: rows 1..=5 with 2, 3, 4 in a burst, 3 best: tiles `[1, 3(+2, 4), 5]`, `all_count == 5`.
- [ ] `hidden_shots_leave_and_are_counted`: `CollapseHide`, frame 4 hidden and a lone hidden photo 5: tiles `[1, 3(+2)]`, `hidden_count == 2`; with `show_hidden` tiles `[1, 3(+2, 4 marked), 5 marked]`.
- [ ] `own_matches_collapse_but_never_hide`: the same rows with `own` true: `[1, 3(+2, 4), 5]`, nothing marked, `hidden_count == 0`.
- [ ] `collapse_mode_never_hides`.
- [ ] `a_burst_never_disappears_whole`: a burst whose listed frames are all hidden (its best frame is absent from `rows`): one tile led by the highest score, not marked, `hidden_count` counts the others only.
- [ ] `a_burst_split_by_the_list_keeps_its_place`: frames of one burst at positions 1 and 4: one tile at position 1.

`crates/pf-server/src/guest/photos.rs` tests (fixture bursts built with `apply_cleanup` on the test app's store):
- [ ] `all_photos_collapse_and_page_over_tiles`: 3 tiles from 6 photos with `limit=2`: page one has 2 tiles and `next_offset: 2`, `total: 3`, `all_count: 6`; a lead's `similar` items have ids, sizes and no nested `similar`.
- [ ] `show_hidden_lists_hidden_shots_marked`; `hidden_count_is_sent_either_way`.
- [ ] `my_photos_never_lose_a_frame`: with `collapse_hide`, a matched hidden frame is in `mine` (inside its tile or alone) and `photo-ids?scope=mine` holds every matched id.
- [ ] `select_all_in_browse_is_what_is_visible`: `photo-ids?scope=all` equals the lead ids; with `show_hidden=true` it also holds the lone hidden photos.
- [ ] `hidden_photos_still_open_by_id`: a hidden photo's thumbnail, preview, download and zip answer exactly as before for a guest who may open it.
- [ ] `cleanup_off_is_todays_payload`: with `cleanup: off` the JSON of `/photos` has exactly today's keys.

`crates/pf-server/src/admin/cleanup.rs`:
- [ ] `the_owner_shows_a_hidden_photo_again`: after `unhide`, the guest list shows it, the admin item has `unhidden: true` and still `hidden: true` (it is still a bad shot by the numbers), and `recompute_cleanup` does not hide it again.
- [ ] Run `cargo test -p pf-store -p pf-server`, the gate, and commit `feat: collapse bursts and hide bad shots in guest lists`.

### Task 18: People in the store

**Depends on:** Task 14.

**Context.** The tables of migration 010 exist; this task is every query over them, in one file. Three ideas hold it together. (1) A face belongs to at most one person (`faces.person_id`). (2) Everything the owner does to a person (rename, hide, mark as couple, merge, split, share as a link, accept into a family) *pins* it: the person's row survives regrouping, and the action is remembered as pins, each the path of a photo plus the embedding of the face it meant, so it can find that face again after the file is re-indexed under new ids. (3) Every such action adds one to `events.people_rev` in the same transaction, and the regroup job's write is refused when the number moved since it read its input.

**Files:**
- Modify: `crates/pf-store/src/people.rs`; create `crates/pf-store/tests/people.rs`

**Interfaces:**
- Produces (all on `Store`; `pf-store` does not depend on `pf-people`, so plain tuples and these row types cross the boundary):

```rust
pub struct FaceFeat { pub id: FaceId, pub photo_id: PhotoId, pub rel_path: String, pub bbox: BBox, pub det_score: f32,
    pub embedding: Vec<f32>, pub signals: Option<FaceSignals>, pub person_id: Option<i64> }
pub struct PersonRow { pub id: i64, pub name: Option<String>, pub hidden: bool, pub is_couple: bool, pub pinned: bool, pub created_at: i64 }
pub struct PinRow { pub person_id: i64, pub is: bool, pub rel_path: String, pub embedding: Vec<f32> }
pub struct PeopleInputs { pub rev: i64, pub faces: Vec<FaceFeat>, pub people: Vec<PersonRow>, pub pins: Vec<PinRow>, pub distinct: Vec<(i64, i64)> }
pub struct GroupWrite { /** An existing person, or `None` to create one. */ pub person: Option<i64>, pub faces: Vec<FaceId> }
pub struct LinkRow { pub id: i64, pub event_id: EventId, pub token: String, pub person_id: Option<i64>, pub family_id: Option<i64>,
    pub created_at: i64, pub revoked_at: Option<i64> }
pub struct PersonQuery { pub group: PersonGroupFilter, pub with: Vec<i64>, pub main_only: bool, pub offset: u32, pub limit: u32 }

// regroup
pub fn people_inputs(&self, event: EventId) -> Result<PeopleInputs>;
/// Writes a regroup result in one transaction, unless `people_rev` is no longer `expect_rev` (then `None`
/// and nothing is written). Faces in no group lose their person. Unpinned people left without faces are
/// deleted. `merge_pairs` and `families` index into `groups`. Suggested families are replaced, except a
/// set of members that already exists as accepted or dismissed. Returns each group's person id.
pub fn apply_grouping(&self, event: EventId, expect_rev: i64, groups: &[GroupWrite],
    merge_pairs: &[(usize, usize, f32)], families: &[Vec<usize>], now: i64) -> Result<Option<Vec<i64>>>;
/// Live indexing: gives new faces a person. Does not bump `people_rev`.
pub fn attach_faces(&self, pairs: &[(FaceId, i64)]) -> Result<()>;

// corrections (each pins what it touches and bumps `people_rev`)
pub fn patch_person(&self, event: EventId, person: i64, patch: &PersonPatch) -> Result<PersonRow>;
/// Moves the faces, pins, links and family memberships of `from` to `into` and deletes `from`.
pub fn merge_people(&self, event: EventId, into: i64, from: &[i64]) -> Result<PersonRow>;
/// Takes faces out of their person: an `is_not` pin each, then into a new person, an existing one, or none.
pub fn split_faces(&self, event: EventId, faces: &[FaceId], to: SplitTo, person: Option<i64>, now: i64) -> Result<Option<i64>>;
pub fn mark_distinct(&self, event: EventId, a: i64, b: i64) -> Result<()>;
pub fn patch_family(&self, event: EventId, family: i64, patch: &FamilyPatch) -> Result<FamilySummary>;

// reading
pub fn list_people(&self, event: EventId, bg_face_ratio: f32) -> Result<Vec<PersonSummary>>;
pub fn list_merge_suggestions(&self, event: EventId) -> Result<Vec<MergeSuggestion>>;
pub fn list_families(&self, event: EventId) -> Result<Vec<FamilySummary>>;
pub fn count_ungrouped_faces(&self, event: EventId) -> Result<u32>;
pub fn person_photos(&self, event: EventId, person: i64, bg_face_ratio: f32, q: &PersonQuery) -> Result<(Vec<PhotoRow>, u32)>;
pub fn person_faces(&self, event: EventId, person: i64, offset: u32, limit: u32) -> Result<(Vec<PersonFace>, u32)>;
/// What a face crop needs: the photo, the box in pixels and the photo's size.
pub fn face_box(&self, event: EventId, face: FaceId) -> Result<Option<(PhotoId, BBox, u32, u32)>>;

// links
pub fn create_link(&self, event: EventId, kind: LinkKind, target: i64, token: &str, now: i64) -> Result<LinkRow>;
pub fn list_links(&self, event: EventId) -> Result<Vec<(LinkRow, String /* label */, u32 /* visits */)>>;
pub fn revoke_link(&self, event: EventId, link: i64, now: i64) -> Result<Option<LinkRow>>;
pub fn link_by_token(&self, event: EventId, token: &str) -> Result<Option<LinkRow>>;
/// Not revoked, and its person or family still exists.
pub fn link_live(&self, link: i64) -> Result<bool>;
/// Shared photos in which the link's person (or any member of its family) is a main subject, by `rel_path`.
pub fn link_photo_ids(&self, link: i64, bg_face_ratio: f32) -> Result<Vec<PhotoId>>;
pub fn link_label(&self, link: i64) -> Result<Option<String>>;

// guests
pub fn set_not_me(&self, guest: GuestId, photo: PhotoId, not_me: bool) -> Result<()>;
pub fn not_me_ids(&self, guest: GuestId) -> Result<HashSet<PhotoId>>;
```

Rules:
- **Pinning a person** sets `pinned = 1` and, when it has no `is` pin yet, writes one for each of its `PIN_FACES_PER_ACTION` strongest faces (by `det_score * sqrt(box area)`), with the face's photo path and embedding.
- **Merge**: pin `into`; repoint `from`'s faces, pins, `family_members` (ignoring duplicates) and `share_links` to `into`; write `is` pins to `into` for `from`'s strongest faces; delete `from`. A person cannot be merged into itself; `from` ids of another event are refused (`Error::NotFound`).
- **Split**: for each face an `is_not` pin against its current person; then `New` creates a pinned person and writes `is` pins for the faces; `Person` moves them to that person with `is` pins (refused if that person is the one they leave); `Nobody` clears `person_id`. Returns the target person.
- **`person_photos`**: photos that hold a face of the person (a main-subject face when `main_only`), further kept by `group` on the photo's number of main subjects (`Alone` 1, `WithOthers` 2 to `GROUP_MIN_FACES - 1`, `Group` at least `GROUP_MIN_FACES`) and by `with` (every listed person is also a main subject of the photo). Ordered by `rel_path`; the second value is the total.
- **`list_people`**: `photo_count` counts photos where the person is a main subject; `cover_face_id` is the person's strongest face; hidden people are listed (the dashboard shows them apart).
- **Labels**: a person link's label is the person's name or "Photos picked for you"; a family link's is the family's name or "Family photos".
- **`create_link`** pins the person, or needs an accepted family (`Error::Invalid("family_not_accepted")`).
- Accepting a family pins every member.

**Tests** (`tests/people.rs`; `fn seed(store) -> (event, faces)` inserts photos with one-hot embeddings and signals):
- [ ] `apply_grouping_creates_people_and_assigns_faces`; `faces_in_no_group_lose_their_person`; `unpinned_people_without_faces_are_deleted_and_pinned_ones_stay`.
- [ ] `a_stale_regroup_writes_nothing`: read inputs, `patch_person`, then `apply_grouping` with the old `rev`: `None`, and the rename is intact.
- [ ] `every_correction_bumps_the_revision_and_pins`: rename, hide, couple, merge, split, distinct, accept family, create link: `people_rev` rises by one each; the touched people have `pinned` and `is` pins holding the right path and embedding.
- [ ] `merge_moves_everything`: faces, pins, a link and a family membership of `from` now belong to `into`; `from` is gone; `link_live` is still true and `link_photo_ids` are the merged person's photos.
- [ ] `split_writes_is_not_pins_and_can_target_new_existing_or_nobody`.
- [ ] `deleting_a_photo_drops_its_faces_from_people_without_touching_pins`: after `delete_photos` the person's `face_count` falls and its pins remain.
- [ ] `person_photo_filters`: a person alone, with one other, in a group of 6, and as a background face: `Alone`, `WithOthers`, `Group`, `with`, `main_only` each return the expected ids.
- [ ] `suggested_families_are_replaced_but_decisions_stay`: a dismissed set is not suggested again; an accepted family survives a regroup that no longer suggests it.
- [ ] `links`: `link_by_token` finds only this event's links; a revoked link is not live; deleting the person kills the link; `link_photo_ids` leaves out excluded photos and photos where the person is a background face; `visits` counts guests with that `link_id`.
- [ ] `not_me_is_per_guest_and_goes_with_the_guest`.
- [ ] Run `cargo test -p pf-store --test people`, the gate, and commit `feat: store for people, corrections, families and links`.

---

## Wave 8 (4 parallel)

### Task 19: Regroup job and live attach

**Depends on:** Tasks 15, 16 and 18.

**Context.** This task connects the pure grouping code (`pf-people`) to the database (`pf-store/src/people.rs`) inside the index manager. A **regroup** reads every face of the event, turns the owner's pins into constraints, clusters, keeps existing person ids where the faces overlap, computes merge and family suggestions, and writes the result in one transaction, unless the owner made a correction meanwhile (`people_rev` moved), in which case it runs again. It runs after an indexing pass that changed something, after a backfill, and when asked (`IndexManager::regroup`, already called nowhere; Task 21 calls it). During indexing, each new photo's faces are **attached** at once to an existing person when one is close enough, so the People tab is not empty until the import ends. Both do nothing while `features.people_enabled` is off.

**Files:**
- Create: `crates/pf-indexer/src/people.rs`, `crates/pf-indexer/tests/people.rs`; modify `crates/pf-indexer/src/{worker.rs,manager.rs,analyse.rs}`
- Modify: `crates/pf-search/src/index.rs`, `crates/pf-search/tests/search.rs`

**Interfaces:**
- Consumes: Task 15 and 16's functions, Task 18's `people_inputs`, `apply_grouping`, `attach_faces`, `pf_analysis::is_main`.
- Produces: `IndexManager::{regroup, regrouping}` (contract) and

```rust
// pf-search
impl EventIndex {
    /// The `k` stored faces nearest to `query` by cosine, best first.
    pub fn nearest_faces(&self, query: &[f32], k: usize) -> Vec<(FaceId, PhotoId, f32)>;
}
// pf-indexer/src/people.rs
/// One regroup, blocking. `Ok(false)` when people grouping is off for the event.
pub(crate) fn regroup_once(store: &Store, event: EventId, threads: usize) -> Result<bool>;
/// Gives the faces of a just-indexed photo a person where one is near. Blocking; errors are logged by the caller.
pub(crate) fn attach_new(store: &Store, index: &EventIndex, event: &EventRow, photo: PhotoId, faces: &[(FaceId, &NewFace)]) -> Result<()>;
```

`regroup_once`:
1. `people_inputs`. `cos_min = PEOPLE_COS[people_strictness.idx()]`.
2. `resolve_pins` over the faces. A resolved `is` pin sets that face's `fixed`; a resolved `is_not` pin adds to its `never`. When two `is` pins of different people resolve to one face, the pin with the higher cosine wins.
3. `grade` every face, `cluster`.
4. Groups with a `person` keep it. For the others, `keep_ids` against the faces' current unpinned people; the rest are new.
5. Centres (mean of a group's embeddings, normalised) feed `merge_suggestions`, with "share a photo" read from the groups' photo ids and `distinct` from the inputs.
6. Families: per photo the groups that have a main-subject face in it (`is_main` with the event's ratio); couple = the people marked `is_couple`, or `likely_couple` when fewer than two are marked; `family_groups`.
7. `apply_grouping(event, rev, ..)`. On `None` start again from step 1, at most 3 times; after that leave the data as it is and log a warning (the next trigger tries again).

`attach_new`: for each new face whose `grade` is not `Skip`, `nearest_faces(embedding, 8)` without the faces of the same photo, then `attach_one` with the people already given to this photo's faces; collect and `attach_faces`.

Manager: one regroup per event at a time on the blocking pool; `regroup` during a run sets a flag that starts one more when it ends. `forget` waits for it. Triggers: after `recompute_cleanup` at the end of an indexing pass that indexed or dropped something, and at the end of a backfill that analysed something. Worker: after the photo's faces are in the search index, call `attach_new` (a failure is logged; the photo stays indexed).

**Tests:**

`crates/pf-search/tests/search.rs`:
- [ ] `nearest_faces_are_best_first_and_capped`.

`crates/pf-indexer/tests/people.rs` (fake analyzer: each colour is one person; photos are written so each person appears in at least three photos; helpers copied from `tests/indexer.rs`):
- [ ] `indexing_ends_with_people`: after a run, RED's faces share one person, GREEN's another; a photo with RED and GREEN has both people.
- [ ] `new_photos_attach_while_indexing`: with people already grouped, add one photo and watch the store between the photo's insert and the end of the run (a slow analyzer on a second photo holds the run open): the new face already has RED's person.
- [ ] `people_off_means_no_people`: with `people_enabled: false` no person row is created by indexing or by `regroup`.
- [ ] `corrections_survive_a_regroup`: rename RED's person, merge a split-off cluster into it, move one face out to a new person: after `regroup` the name, the merged faces and the moved face are as the owner left them, and the person id of RED is unchanged.
- [ ] `corrections_follow_a_reindexed_photo`: rename RED's person; rewrite one of its photos (same people, new size) and rescan so it gets new photo and face ids; after the run the new face belongs to the renamed person. Delete every RED photo and rescan: the person row and its name remain (pinned) with 0 faces; put a RED photo back: it attaches again.
- [ ] `a_correction_during_regroup_is_not_lost`: call `people_inputs`, then `merge_people`, then run the rest of a regroup with the stale inputs through a test seam (`regroup_with(store, event, threads, inputs)`): nothing is written; a following `regroup_once` keeps the merge.
- [ ] `person_ids_are_stable_across_regroups`: two regroups in a row, and one after adding ten photos, keep every existing person's id.
- [ ] `a_split_face_does_not_drift_back`: a face moved out of RED's person stays out after three regroups.
- [ ] `families_are_suggested_after_a_run`: two sets of people who share photos twice or more appear as two `suggested` families; a dismissed one does not come back.
- [ ] `regroup_runs_one_at_a_time_and_once_more_when_asked_again`: three `regroup` calls during a run give exactly one more run.
- [ ] Run `cargo test -p pf-search -p pf-indexer`, the gate, and commit `feat: regroup people after imports and attach new faces live`.

### Task 20: Cleanup in the web apps

**Depends on:** Task 17.

**Context.** `GET /photos` now returns tiles: a `PhotoItem` may carry `similar` (the other frames of its burst) and `hidden`, and a page carries `hidden_count` and `all_count`. The guest gallery (`web/guest/src/screens/Gallery.tsx`, `components/PhotoGrid.tsx`) shows one tile per item today, keeps a `Selection`, and has "Select all" through `api.photoIds`. The owner's Photos tab got a "Hidden" filter in Task 11.

**Files:**
- Modify: `web/guest/src/{screens/Gallery.tsx,components/PhotoGrid.tsx,components/SimilarStack.tsx,lib/selection.ts,lib/selection.test.ts}`; create `web/guest/src/components/SimilarStack.test.tsx`, `web/guest/src/cleanup.test.tsx`
- Modify: `web/admin/src/components/PhotosPanel.tsx`; create `web/admin/src/components/PhotosPanel.hidden.test.tsx`

**Interfaces:**
- Consumes: `photos({ …, showHidden })`, `photoIds(scope, adjust, showHidden)`, `setUnhidden`.
- Produces: `export function flatten(items: PhotoItem[], open: ReadonlySet<number>): PhotoItem[]` in `lib/selection.ts`: the items in order, each followed by its `similar` when its id is in `open`.

Guest behaviour:
- A tile with `similar` shows a "+N similar" control (`SimilarStack`, a button with `aria-expanded`). Tapping it puts the similar frames right after the tile, in place, and the control reads "Show fewer". Nothing is fetched. Opening the tile itself opens the viewer on that frame as today.
- The viewer steps through `flatten(items, open)`: similar frames are reachable only while their burst is open.
- In All photos, when `hidden_count > 0`: a toggle "Show hidden ({hidden_count})" under the tab strip; turning it on reloads the list with `showHidden`, and hidden frames carry a small "Hidden" label. It is not shown in Your photos.
- Headings use `all_count` when present ("38 photos").
- **Select all**: in Your photos (and the family views later) every frame is selected: `photoIds(scope, adjust)` as today. In All photos: `photoIds('all', adjust, showHidden)` plus the `similar` ids of every burst that is open. Selecting a collapsed tile by hand selects only its shown frame.
- The zip form posts the selection as today.
- With `cleanup: 'off'` (no `similar`, no counts) the gallery behaves exactly as today.

Admin: in the "Hidden" filter each photo has "Show to guests" (calls `setUnhidden(id, [photoId], true)`), and photos with `unhidden` show "Shown again by you" with "Hide again".

**Tests:**
- [ ] `selection.test.ts`: `flatten keeps order and opens only the asked bursts`.
- [ ] `SimilarStack.test.tsx`: `says +3 similar and Show fewer`; `is a button with aria-expanded`.
- [ ] `cleanup.test.tsx` (the gallery with a mock API): `a burst is one tile until it is opened`; `opening a burst fetches nothing`; `the viewer skips closed bursts`; `Show hidden asks the server again and labels hidden shots`; `Show hidden is absent in Your photos`; `select all in All photos covers visible tiles and open bursts`; `select all in Your photos covers every frame`; `with cleanup off nothing changes`.
- [ ] `PhotosPanel.hidden.test.tsx`: `Show to guests un-hides one photo`; `an un-hidden photo can be hidden again`.
- [ ] Run `npm --prefix web run build`, `npm --prefix web test`, and commit `feat: +N similar and Show hidden in the gallery`.

### Task 21: People and links in the admin API

**Depends on:** Task 18.

**Context.** The handlers behind the People tab: the list of people with suggestions and families, a person's photos and faces, the corrections, face crops, and share links. The store does the work (Task 18); these handlers check that ids belong to the event, map errors, and ask for a regroup when a setting that changes grouping is saved. Placeholder handlers for every route exist (Task 14).

**Files:**
- Modify: `crates/pf-server/src/admin/{people.rs,links.rs,events.rs}`, `crates/pf-server/src/faces.rs`

**Interfaces:**
- Consumes: Task 18's store methods, `IndexManager::{regroup, regrouping}`, `auth::new_token` (for the pattern), `pf_indexer::cache_paths`.
- Produces: the admin rows of the Phase 2 HTTP table, and `pub(crate) async fn face_crop(state: &AppState, event: EventId, face: FaceId) -> ApiResult<Response>` in `faces.rs`.

Behaviour:
- `people`: `PeopleList` from the store with `regrouping` from the manager. `regroup`: calls `state.indexer.regroup(id)` and returns the list with `regrouping: true`; 409 `people_off` when the setting is off.
- `patch`, `merge`, `split`, `distinct`, family `patch`: straight to the store. Names are trimmed, at most 80 characters, empty means no name. `merge` with `into` in `from`, an empty `from`, or an unknown id is 422 `invalid`. `split` with `to: person` and no `person_id` is 422.
- `face_crop`: the face's box grown by 30% on each side, made square, clamped to the photo, cut from the cached preview (scaled from photo pixels to preview pixels), resized to 160 px, JPEG quality 80, stored at `<cache>/<event>/face/<photo id>_<face id>.jpg` and served with `private, max-age=86400`. A face of another event, or a missing preview, is 404.
- Links: the token is `LINK_TOKEN_BYTES` random bytes, URL-safe base64 without padding. `create` is 409 `links_off` ("Person links are turned off for this event.") when `features.person_links` is off, 409 `family_not_accepted` for a family that is only suggested. `ShareLink.path` is `/e/{slug}/?k={token}`.
- `events.rs` `patch`: when `people_enabled`, `people_strictness` or `bg_face_ratio` changed, call `state.indexer.regroup(id)` after saving.

**Tests** (in each file's test module, with `crate::testing`; people are made by seeding photos and calling `apply_grouping` directly):
- [ ] `people.rs`: `the_list_has_people_suggestions_and_families`; `rename_hide_and_couple`; `merge_and_split_change_the_list` (and each bumps `people_rev`); `bad_merge_and_split_requests_are_422`; `person_photos_apply_the_filters` (`group=alone`, `with=`, `main_only=true`); `ids_of_another_event_are_404`; `regroup_is_refused_when_people_are_off`; `dismissing_a_suggestion_removes_it`.
- [ ] `faces.rs`: `a_crop_is_a_160_px_jpeg_of_the_face` (decode it: 160x160; the centre pixel has the face's colour in a two-colour fixture); `the_crop_is_cached` (the second request serves the stored file; delete the preview and it still answers); `a_face_of_another_event_is_404`.
- [ ] `links.rs`: `a_person_link_is_created_listed_and_revoked` (`path` starts with `/e/<slug>/?k=`, the token is at least 32 characters, listing shows `visits: 0`, revoking sets `revoked: true`); `links_off_refuses_new_links`; `a_suggested_family_cannot_be_shared`; `tokens_are_unique` (100 creations, 100 distinct).
- [ ] `events.rs`: `changing_grouping_settings_asks_for_a_regroup` (after the patch `state.indexer.regrouping(id)` is true or the people changed; poll up to 2 s).
- [ ] Run `cargo test -p pf-server admin:: faces::`, the gate, and commit `feat: admin API for people, corrections, face crops and share links`.

### Task 22: People on the guest API

**Depends on:** Tasks 17 and 18.

**Context.** Three guest-side features, none of which shows a guest any list of people. (1) **Person and family links**: a visitor opens `/e/{slug}/?k=<token>`, enters the event password and a name like anyone, becomes an ordinary guest row that remembers the link (`guests.link_id`), and gets `scope=link`: that person's or family's photos, no selfie needed. They may still take a selfie, and browse everything if the event allows all photos. (2) **Add a family member**: after their own selfie a guest takes another one; the embedding is kept only in `GuestMemory`, and two more scopes appear: `family` (photos with me or any of them) and `together` (photos with all of us). (3) **Not me**: a guest removes a photo from their own results; the photo ids are stored per guest. The access rule today is `may_open` and `accessible_photo(s)` in `guest/mod.rs`; matches come from `refresh_matches`.

**Files:**
- Modify: `crates/pf-server/src/guest/{mod.rs (not `router()`),enter.rs,event.rs,selfie.rs,photos.rs,family.rs,link.rs,not_me.rs,tests/exclusion.rs}`, `crates/pf-server/src/guest_mem.rs`

**Interfaces:**
- Consumes: Task 18's link and not-me store methods, Task 17's `collapse`, `GuestRow.link_id`.
- Produces: the guest rows of the Phase 2 HTTP table, and

```rust
// guest_mem.rs
impl GuestMemory {
    /// Adds a family member's embedding. `Err(())` when FAMILY_MEMBERS_MAX are held.
    pub fn add_family(&self, g: GuestId, embedding: Vec<f32>) -> Result<usize, ()>;
    pub fn family(&self, g: GuestId) -> Vec<Arc<Vec<f32>>>;
    pub fn clear_family(&self, g: GuestId);
    /// The photos the guest's link grants (replaced whenever the link's list is read).
    pub fn set_link_allowed(&self, g: GuestId, ids: HashSet<PhotoId>);
    pub fn link_allowed(&self, g: GuestId, photo: PhotoId) -> bool;
    pub fn clear_link_allowed(&self, g: GuestId);
}
```

Behaviour:
- **Link is live** means: `link_live` in the store, the link belongs to this event, and `features.person_links` is on. Expiry and Closed are already handled by the session and enter checks.
- `event_info`: `guest_family` and `cleanup` always; `link_ok` when the query has `k`; for a session, `family_count` and, when the guest has a live link, `link_label`.
- `enter`: with `link`, after the password is verified, a link that is not live is 410 `link_gone` (no guest row is made). Otherwise the guest row gets `link_id`, the log row's detail is `{"link_id": n}`, and the link's photo set is put in `set_link_allowed`.
- `scope=link`: no `link_id` is 404; not live is 410 `link_gone` and `clear_link_allowed`; else `link_photo_ids`, refresh `set_link_allowed`, list through `shared_cleanup_by_ids` and `collapse` with `own: false`.
- **Access**: `may_open` is `allow_all_photos || allowed || link_allowed`. When a photo is opened on the strength of `link_allowed` alone, the database call that reads the photo also checks the link is live; if not, the answer is 404 and `clear_link_allowed` runs. After a restart `link_allowed` is empty until the guest's page lists `scope=link` again (it does on load).
- `POST /selfie?member=1`: 403 `family_off` when `features.guest_family` is off; 409 `no_selfie` without an own selfie; 409 `family_full` at the cap; otherwise the usual job, which stores the largest face with `add_family` instead of `set_selfie` and reports that member's match count. The selfie rate limits apply.
- `scope=family`: the union of the matches of the guest's own embedding and each member's (a photo's score is its highest); `scope=together`: the photos every one of those embeddings matches (score: the lowest). Both 409 `no_family` with no member. The guest's allowed set becomes the union of every embedding's matches at the loosest threshold (`refresh_matches` gains the members).
- **Not me**: `POST /not-me` stores or removes the id (only for a photo the guest may open, else 404). `mine`, `family` and `together`, their totals and their `photo-ids` leave those ids out. `all` and `link` are not affected, and the photo still opens by id.
- `GET /family` and `POST /family/clear` report and empty the members; clearing also narrows the allowed set on the next list call.
- Revoking a guest, a password change and deleting the event forget the new memory too (`forget` already drops the whole entry).

**Tests** (in each handler file's test module; `guest/tests/exclusion.rs` only gains `family.rs`, `link.rs` and `not_me.rs` in the list of `guest_code_uses_only_shared_photo_queries`):
- [ ] `link.rs`: `a_link_visitor_sees_the_persons_photos_without_a_selfie` (enter with the token, `scope=link` lists exactly `link_photo_ids`, each opens; `scope=mine` is 409 `no_selfie`); `a_link_visitor_is_an_ordinary_guest` (a `guests` row with `link_id`, an `enter` log row with the link id, downloads follow the event's download mode); `a_link_grants_its_photos_when_all_photos_is_off` and nothing else; `a_link_follows_a_merge` (merge the person into another: the same cookie's `scope=link` now lists the merged person's photos); `a_dead_link_grants_nothing` (revoke it: `scope=link` is 410, a photo only the link granted is 404 on thumb, preview, download, batch and zip; the same with `person_links` turned off; entering with it is 410 and makes no guest); `a_wrong_password_with_a_good_link_is_still_refused`; `an_expired_event_closes_links_too` (410 `event_expired`); `link_photos_leave_out_excluded_photos`.
- [ ] `family.rs`: `a_member_adds_two_views` (own selfie RED, member GREEN: `family` lists RED and GREEN photos, `together` only the photo with both, `mine` only RED); `members_need_an_own_selfie_and_the_setting`; `seven_members_is_one_too_many`; `clearing_members_removes_the_views`; `member_photos_open_when_all_photos_is_off` and stop opening after `clear` and one list call; `family_selfies_never_touch_the_database` (row counts of every table are equal before and after adding a member, except `access_log`).
- [ ] `not_me.rs`: `not_me_removes_a_photo_from_my_views_only` (gone from `mine`, its total and `photo-ids`; still in `all`; still opens); `not_me_survives_a_new_selfie` (retake the selfie: still gone; `not_me: false` brings it back); `not_me_on_a_photo_i_cannot_open_is_404`; `another_guest_is_not_affected`.
- [ ] `event.rs`: `event_info_reports_family_cleanup_and_link_state` (`link_ok` true, false for a revoked token, absent without `k`).
- [ ] `mod.rs` tests: `guest_routes_never_expose_people`: walk every guest GET route as a link visitor and as a selfie guest and assert no JSON key anywhere is `person_id`, `people`, `face_id` or `faces`, and the only person name present is `session.link_label`.
- [ ] Run `cargo test -p pf-server guest::`, the gate, and commit `feat: person links, family views and Not me for guests`.

---

## Wave 9 (2 parallel)

### Task 23: People tab

**Depends on:** Task 21.

**Context.** The owner's view of people, in the event page's People tab (`PeoplePanel`, already mounted by Task 14). It is owner-only: nothing here is reachable from the guest app. API methods and mock data exist (Task 14). Face pictures come from `api.faceCropUrl(eventId, faceId)`.

**Files:**
- Modify: `web/admin/src/components/{PeoplePanel,PersonPage,FamilyList,LinkList}.tsx`; create `web/admin/src/components/{People.css,PeoplePanel.test.tsx,PersonPage.test.tsx,FamilyList.test.tsx,LinkList.test.tsx}`

**Interfaces:**
- Consumes: the Phase 2 `AdminApi` methods; `SharePanel`'s way of building the public address for a path (reuse its helper for `ShareLink.path`).

Screens:
- **People grid** (`PeoplePanel`): a card per person with the face crop, the name or "Unnamed", and "{photo_count} photos"; people marked hidden sit in a collapsed "Hidden people" section. Above it: "{ungrouped_faces} faces are not in any group", "Regroup" (disabled with "Grouping…" while `regrouping`; the panel polls every 2 s while it is true), and a multi-select mode with "Merge" (the first picked person is kept; confirm text "Merge {n} people into {name}?").
- **Suggestions**: a row per `MergeSuggestion` with both crops, "Same person" (merges `b` into `a`) and "Different people" (`markDistinct`).
- **Person page** (`PersonPage`, opened from a card): rename (saves on blur), "Hide this person", "One of the couple", the filters Alone / With others / Group (5+), "Together with…" (pick other people; sends `with`), "Main subject only" (on by default), the photo grid from `personPhotos`, and "Faces": the person's face crops with checkboxes and "Not this person" offering "Someone new", "Nobody", or another person from a list (`splitFaces`).
- **Families** (`FamilyList`): suggested families as cards with their members' crops, "Accept" and "Dismiss"; accepted ones with a name field.
- **Links** (`LinkList`, shown on a person page and on an accepted family): "Create link", then the address with "Copy", the visit count, and "Revoke" (confirm: "Guests with this link will no longer see these photos."). When `features.person_links` is off: "Person links are turned off in Event settings."

**Tests** (mock API):
- [ ] `PeoplePanel.test.tsx`: `shows people with counts and hides hidden ones`; `merge keeps the first picked person`; `a suggestion can be accepted or dismissed`; `Regroup is disabled while grouping and the list refreshes when it ends`; `says how many faces are ungrouped`.
- [ ] `PersonPage.test.tsx`: `renaming saves on blur`; `filters ask the server with group, with and main_only`; `moving faces out offers new, nobody and an existing person`; `marks one of the couple`.
- [ ] `FamilyList.test.tsx`: `accept and dismiss`; `an accepted family can be named`.
- [ ] `LinkList.test.tsx`: `creates and shows the full address`; `revoke asks first`; `says when links are turned off`.
- [ ] Run `npm --prefix web run build`, `npm --prefix web test`, and commit `feat: People tab with corrections, families and share links`.

### Task 24: Guest family views, "Not me" and link landing

**Depends on:** Tasks 20 and 22.

**Context.** The guest app (`web/guest/src/app.tsx`, `screens/{Landing,Selfie,Gallery}.tsx`, `components/Viewer.tsx`) has two tabs today, "Your photos" (`mine`) and "All photos" (`all`). This task adds what Task 22 serves. No screen lists people.

**Files:**
- Modify: `web/guest/src/{app.tsx,app.test.tsx,screens/Gallery.tsx,screens/Selfie.tsx,screens/Landing.tsx,screens/Landing.test.tsx,components/Viewer.tsx,components/Viewer.test.tsx}`; create `web/guest/src/people.test.tsx`

**Interfaces:**
- Consumes: `event(linkToken)`, `enter({ …, link })`, `uploadSelfie(jpeg, { member: true })`, `family()`, `clearFamily()`, `notMe()`, the scopes `family`, `together`, `link`, `EventPublic.guest_family`, `session.family_count`, `session.link_label`.

Behaviour:
- **Link landing.** `app.tsx` reads `k` from the address once, keeps it in memory for the page's life, and passes it to `event()` and `enter()`. `link_ok === false` shows the message view "This link is no longer active. Ask the hosts for a new one." A `link_gone` error from any call shows the same. After entering through a link the gallery opens on a first tab titled with `link_label` (scope `link`), with no selfie step; "Find my photos" in the menu leads to the selfie screen as usual.
- **Family.** When `guest_family` is on and the guest has a selfie, the gallery menu has "Add a family member". It opens the selfie screen in member mode (heading "Take a photo of your family member", the upload sent with `member: true`). With `family_count > 0` the Your photos tab gets a three-way switch "Me / My family / All of us together" (scopes `mine`, `family`, `together`), and the menu gets "Remove family members" (`clearFamily`, then back to "Me"). The show more / fewer control applies to all three.
- **Not me.** In the viewer, while the photo came from `mine`, `family` or `together`: a "Not me" button. It calls `notMe(id, true)`, drops the photo from the open list, closes to the next photo, and shows a toast "Removed from your photos." with "Undo" (`notMe(id, false)` and a reload of the list). It is not shown for photos opened from All photos or a link.
- Select all in `family` and `together` selects every frame, as in `mine`.

**Tests:**
- [ ] `app.test.tsx`: `a link in the address is sent with event and enter`; `a dead link shows its message`; `a link visitor lands on the link's photos without a selfie`.
- [ ] `people.test.tsx`: `Add a family member appears only with the setting and a selfie`; `adding a member sends member and reveals the switch`; `the switch lists family and together`; `Remove family members goes back to Me`; `no element anywhere offers a list of people` (the rendered gallery in every state has no text from the mock's person names except the link label).
- [ ] `Viewer.test.tsx`: `Not me removes the photo and offers Undo`; `Not me is absent for All photos and for link photos`.
- [ ] `Landing.test.tsx`: `the password form is the same with a link`.
- [ ] Run `npm --prefix web run build`, `npm --prefix web test`, and commit `feat: family views, Not me and person links in the guest app`.

---

## Wave 10

### Task 25: Phase 2 browser tests and docs

**Depends on:** Tasks 14 to 24.

**Files:**
- Create: `web/e2e/tests/suite-phase2.spec.ts`
- Modify: `web/admin/src/components/FeatureSettings.tsx` (`FEATURES_LIVE = { people: true, cleanupMode: true }`) and `FeatureSettings.test.tsx` (the "hidden until live" test now asserts both groups are shown)
- Modify: `docs/smoke-test.md`, `README.md`

- [ ] **Step 1.** Turn the two settings groups on. Run the web tests.
- [ ] **Step 2.** Write the flows against the release binary and the real models, on a new event ("Phase two") made from a temp copy of `assets/sample-event` (several LFW people with 25 or more photos each), with three copies of one photo 1 s apart added before indexing:
  - `people: the tab lists people after indexing`: at least 5 people, each with a face picture and a count.
  - `people: merge and split`: merge two people (the count of people drops by one, the photo counts add up); on the person page move one face out to "Someone new" (a new person appears); press Regroup and wait: both corrections are still there.
  - `people: rename survives a rescan`: rename a person, touch one of their files (rewrite it with a changed byte count), rescan: the name is still on the person and the photo is still theirs.
  - `people: a person link opens that person's photos with only the password`: create a link, open it in a new browser context, enter the password and a name: the first tab shows that person's photos and no selfie was asked for; revoke it: the page shows "This link is no longer active."
  - `families: accept a suggestion and share it` (skipped with a note if the sample event produces no suggestion: assert through the API that `families` is empty).
  - `guest: add a family member and switch views`: selfie of person A, member selfie of person B: "My family" has more photos than "Me".
  - `guest: Not me removes a photo and Undo brings it back`.
  - `cleanup: a burst is one tile with +2 similar that opens in place` and `no extra request is made when it opens` (count requests as the batch test in `smoke.spec.ts` does).
  - `cleanup: select all in Your photos includes every frame of a collapsed burst` (the zip's entry count).
  - `cleanup: with Collapse and hide, Show hidden appears in All photos only when something is hidden` (assert through the admin API which case applies, then the page).
  - `privacy: the guest page never requests a people or faces address` (watch every request of a full guest session).
- [ ] **Step 3.** Run `pwsh scripts/build.ps1; npm --prefix web/e2e test`: all pass, the smoke and Phase 1 files included.
- [ ] **Step 4.** `README.md`: sections "People" (owner-only, how to correct, that grouping is a best guess and children and heavy make-up split into several people, strictness), "Sharing a person or a family", "Family views and Not me for guests", "Tidying similar and bad shots" (nothing is deleted, a guest's own photos are never hidden, how to show a hidden photo). `docs/smoke-test.md`: a "Phase 2" section with Task 26's checks.
- [ ] **Step 5.** Run the wave gate and commit `test(e2e): people, links, family views and cleanup; docs for phase 2`.

## Wave 11

### Task 26: Phase 2 checkpoint

**Depends on:** Task 25. No code.

- [ ] **Fixture tests.** The wave gate, the ignored real-model tests and the whole Playwright suite pass.
- [ ] **Computer-use test** on the release binary with the sample event (and the user's photos if offered):
  1. People tab: the grid loads; open five people and judge whether each is one person; note wrong merges and splits and at which strictness they go away.
  2. Merge, split, rename, hide, mark the couple; press Regroup; rescan after touching a file: every correction is still there.
  3. Accept a family; create a person link and a family link; open each in a private window on a phone-sized viewport; revoke one and watch the open page stop.
  4. As a guest: selfie, add a family member, switch the three views, "Not me" and Undo.
  5. Cleanup: in All photos a burst is one tile; "+N similar" opens in place; with "Collapse and hide bad shots" the hidden toggle works; in Your photos every frame is reachable and a zip of select-all holds every frame.
  6. Confirm in the browser's network panel that opening a burst and showing hidden shots add no per-photo request beyond thumbnails, and that no guest request names people or faces.
  7. Set the link to expire: person links stop too.
- [ ] **Report** to the user what passed, what looked wrong and at which settings. Then use superpowers:finishing-a-development-branch.

---

## Spec coverage

| Spec item | Task |
|---|---|
| 1. Per-event settings, defaults, app-wide extra models switch | 0, 6, 8, 25 |
| 2. Analysis: capture time, dHash | 1, 5 |
| 2. Landmarks, norm, blur | 0, 2, 5 |
| 2. Size, main subject, roll and yaw | 1, 5 |
| 2. Eyes (2d106det), quality (eDifFIQA), smile (HSEmotion), downloads, licences | 2, 6 |
| 2. Tier 2 only on main subjects past the size gate; NULL fallback | 5 |
| 2. "Can't tell" eyes | 1 |
| 2. Bursts, photo score, best frame | 1, 5 |
| 2. Backfill with stable ids | 9 |
| Phase 2 gate: per-photo analysis panel | 9, 11, 13 |
| 3. Clustering, seeding gates, same-photo rule | 15 |
| 3. Corrections that survive regrouping and re-indexing | 18, 19 |
| 3. Live attach and background regroup | 19 |
| 3. Families as suggestions | 16, 18, 19, 23 |
| 3. People tab, filters, merge suggestions | 21, 23 |
| 3. Person and family links | 18, 21, 22, 23, 24 |
| 3. "Add a family member", "Not me" | 22, 24 |
| 4. Burst collapse, hide bad shots, Show hidden, un-hide, zip and select-all rules | 17, 20 |
| 5. Link expiry, downloads close, event list badge | 3, 8 |
| 6. Uploads: receive, caps, queue, approve, reject, export, log | 7, 10 |
| 6. Second source, reserved prefix, approve queues indexing | 4, 7 |
| Testing: fixtures, e2e, computer-use per phase | 12, 13, 25, 26 |
