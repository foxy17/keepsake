# People groups, guest uploads, link expiry and photo cleanup: design

Date: 2026-12-07. Status: awaiting the user's approval.
Research behind it: `reports/Keepsake feature ideas.md`, `reports/Models for group and people photos.md` (untracked, in the main checkout).

## Why

Keepsake today answers one question for a guest: "show me photos with my face", via a selfie. Couples asked for more of what competitors do, without giving up being free, local and private:

- find people **without** anyone taking a selfie (grandparents, kids, guests who never open the link), and share a person or a family as a link;
- let guests **add** their own phone photos, with the couple deciding what goes in;
- make the link **stop working** after a date the couple picks;
- stop a 2,500-photo album being a wall of near-identical burst frames and blurry or blinking shots.

All of it must be **configurable per event**.

## Goals

1. A per-event **Settings** area that holds every switch below, with safe defaults.
2. A **photo analysis** stage in indexing that records per-face and per-photo signals (tier 0, 1 and 2 of the research pipeline), plus a backfill for photos indexed before this change.
3. **People groups** the couple sees in the dashboard, can correct, and can share.
4. **Burst and bad-shot cleanup** for guest browsing.
5. **Link expiry**.
6. **Guest uploads** with a couple-approved queue.

## Non-goals

- Tier 3 models (6DRepNet, RTMO/RTMPose body keypoints, TOPIQ aesthetics, DINOv2). Not now.
- Aesthetic "highlights" ranking.
- Video uploads; anything other than photos.
- Naming people automatically, or any cloud service.
- Guest-visible face grid of everyone at the event.

## Anti-goals (a failure even if it works)

- A learned score **removes a photo from a guest's own selfie matches**. Cleanup may collapse a burst in *browse*; a guest's own matches always show every frame (collapsed behind "+N similar" at most, never gone).
- Anything is **deleted** from the couple's folder because of a score. Hiding is reversible and per event.
- Guests can see other people's faces as a browsable list (privacy).
- New per-photo network requests that break the quick-tunnel budget (see the tunnel-request-budget work). Hidden/burst info rides on the existing list payloads; uploads are throttled.
- A new model under AGPL or with a commercial-only licence. Licence of each downloaded model is recorded in `THIRD-PARTY-NOTICES.md`.
- Photo ids or face ids change for already-indexed photos (guest image URLs are immutable-cached by photo id; people groups key on face ids).

## Approaches considered

- **A. One design, one plan, one build.** Fastest end to end; biggest review, and people groups/cleanup would be built on analysis data no one has checked yet.
- **B. Four separate cycles.** Safest, slowest; the settings surface and analysis stage get designed piecemeal.
- **C. Shared base first, then the features. (Chosen by the user.)** Phase 1 builds the per-event settings surface and the analysis stage and is tested on its own; link expiry and guest uploads don't need analysis, so they are built in phase 1 alongside it. Phase 2 builds people groups and cleanup on top of verified data. Each phase gets its own review and computer-use test. At most 4 agents run at once.

One design (this doc), one plan with phases.

## Decisions made with the user

- Build approach C.
- Pipeline: tiers 0, 1 and 2 of the research ("all 3"); tier 3 out.
- People groups are **owner-only** in the dashboard; guests get people only through links the couple shares, plus their own "add a family member".
- Everything configurable per event.
- Approved guest uploads live in Keepsake's data folder, with an export button; the photo folder is never written to.
- Keep the HSEmotion smile model, with the licence caveat recorded.
- No real wedding set is available for calibration: ship the research defaults, with the strictness settings and the analysis panel as the way to adjust them.
- Workflow: Fable 5.2 plans and reviews, Opus 5.5 implements (≤ 4 at once), then a computer-use test.

## Constraints from the project

- Single Rust binary on a home PC; ONNX Runtime with DirectML or CPU; SQLite with numbered migrations (next is 007).
- Faces today store only bbox, det_score and an L2-normalised embedding (`faces` table, `AnalyzedFace`). Landmarks and the raw embedding norm are not stored and must be added.
- Models are fetched by `pf-core::models` + `pf-inference::download` with pinned URL and sha256.
- `kamadak-exif` is already a dependency (capture time comes from there).
- Quick tunnel: 200 in-flight cap, soft limit 150, ~100 MB request body limit on Cloudflare free.
- Owner-only commercial restriction already applies (InsightFace non-commercial).

## Design

### 1. Per-event settings

A **Settings** section on the event page (admin `EventDetail`), grouped: *Access* (expiry), *People*, *Cleanup*, *Guest uploads*. Stored as typed columns on `events` (migration 007+). Defaults:

| Setting | Default |
|---|---|
| Link works until | none |
| Downloads close at | none (same as link if set) |
| People grouping | on |
| Grouping strictness | Normal (maps to cosine threshold; Strict / Normal / Loose within the 0.35–0.55 sweep, exact values from calibration) |
| Background faces | hide faces smaller than ~1/3 of the largest face in the photo (slider) |
| Guests can add a family member | on |
| Person links allowed | on |
| Cleanup | "Collapse similar shots" (options: Off / Collapse similar / Collapse and hide bad shots) |
| Cleanup strictness | Normal |
| Guest uploads | off |
| Uploads per guest | 50 |
| Max upload size | 40 MB per photo |
| Uploads open until | same as link |

App-wide (existing Settings screen): **Extra photo analysis models** on/off with a download button and size, like the face models today.

### 2. Analysis stage (phase 1)

Runs inside the existing indexing worker after detection, plus a **backfill job** ("Analyse photos") for photos indexed before this change. The backfill reuses the rebuild job's patterns (mutual exclusion with indexing, progress, stop) and must **not** change photo or face ids: it re-detects and matches new detections to stored faces by box overlap, filling signals onto the existing rows.

Per photo: capture time (EXIF DateTimeOriginal, fallback file mtime), 64-bit dHash.

Per face:
- 5 landmarks and raw embedding norm (stored going forward);
- size relative to the photo's largest face and **main-subject flag** (from the background setting);
- Laplacian blur on the aligned crop;
- roll and yaw from the 5 landmarks;
- **eyes open** from InsightFace **2d106det** eye contours (tier 1; licence already accepted). Intel open-closed-eye is *not* used (licence unconfirmed);
- **face quality** from **eDifFIQA(T)** (OpenCV zoo, CC-BY-4.0);
- **smile** from **HSEmotion EfficientNet-B0** (~16 MB). The user chose to keep it: its code is Apache-2.0, its weights carry no stated licence and were trained on AffectNet (research-only). Keepsake is free, open source and non-commercial, and `THIRD-PARTY-NOTICES.md` records this caveat.

Tier 2 and 2d106det run only on faces that pass the size gate and are main subjects (budget ~8 min CPU for 2,500 photos). If the extra models are not downloaded, the signals that need them are NULL and features fall back to tier 0 signals (blur, pose, size).

Side-on or looking-down faces (by yaw/pitch) get eyes = "can't tell", never "closed".

Bursts: consecutive photos within a short time gap whose dHash is close **or** whose main-subject faces are the same people in about the same positions. Burst id stored per photo; recomputed after each indexing batch.

Photo score inside a burst: size-weighted average of main-subject face scores (quality, eyes, smile, blur), with a worst-face penalty for a blink. Compared **only within a burst**. Each burst marks a best frame.

### 3. People groups (phase 2)

- Clustering over the event's faces: kNN graph + DBSCAN-style grouping (Immich-like); only "good" faces (size, quality, blur, pose gates) can **seed** a person; others attach to the nearest person if close enough. Faces in the same photo never merge.
- Couple's corrections are constraints that survive regrouping: merge, split (move faces out), hide person, rename. New photos during live indexing attach incrementally; a full regroup runs in the background after an import.
- **Families**: co-occurrence graph (weights 1/(k−1) per photo with k people, couple removed), Leiden or similar; shown as *suggestions* the couple accepts.
- Admin **People** tab: grid of people (face crop, photo count), person page with filters *Alone / With others / Group (5+)*, *Together with…*, main subject vs anywhere; merge suggestions.
- **Share a person or family as a link**: a revocable token link to the event that, after the event password, opens straight to that set of photos with no selfie needed.
- Guest side: after the selfie, **"Add a family member"** (another selfie) gives views *Me / My family / Photos with all of us*; **"Not me"** removes a photo from that guest's matches.

### 4. Cleanup (phase 2)

- Browse (all photos) shows a burst's best frame with a "+N similar" control that expands in place.
- "Collapse and hide bad shots" also hides frames clearly worse than the burst's best (blink, heavy blur) and lone photos with severe blur, behind a "Show hidden (N)" toggle.
- A guest's own matches: bursts may collapse, nothing is hidden.
- The couple sees what is hidden and can un-hide one photo (stored, survives re-analysis). Existing photo exclusion stays separate.
- Burst and hidden data come in the existing photo list payloads, no extra requests.

### 5. Link expiry (phase 1)

- `Link works until` (date-time, local) and optional earlier `Downloads close at`.
- After expiry, guest routes return a friendly "This album closed on …" page (and 410-style JSON for APIs); downloads closed means browsing works but original/zip routes refuse with a message.
- The couple can extend or clear at any time; the event list shows "Closes in 3 days" / "Closed".
- Interacts with existing `status` (Open / Locked / Closed): see "Calls made after the builder check".

### 6. Guest uploads (phase 1)

- When on, the guest gallery has "Add your photos". Photos only (JPEG, PNG, HEIC, as indexing accepts).
- Uploads go to the data folder under a pending area, **not** the couple's folder, until approved. One upload at a time per phone, a small global concurrency cap so uploads cannot eat the tunnel budget, per-guest count cap and size cap from settings, and the request body limit stays under Cloudflare's 100 MB.
- Admin **Uploads** queue: thumbnails, guest name, approve / reject (single and bulk), with a badge count.
- **Approve** moves the file into Keepsake's data folder as an approved upload (decided with the user: the couple's photo folder is never written to, and Docker keeps mounting it read-only). Approved uploads are a **second source** for the event's album: the indexer, photo paths and exclusions must handle both the photo folder and the uploads folder (for example a reserved path prefix for uploads that cannot clash with a real folder path). Reject deletes the pending file.
- **"Export guest uploads"** on the Uploads screen copies the approved files to a folder the couple picks, as `Guest uploads/<guest name>/…`.
- Each upload is logged in the access log.

## Calls made after the builder check (my calls, correct me)

- **Upload file types:** JPEG and PNG only. Guest bytes must never reach libheif; `decode_oriented` already refuses HEIC for that reason. iPhones convert HEIC to JPEG when uploading through a browser file picker, so little is lost. This replaces "JPEG, PNG, HEIC" in section 6.
- **Upload request size:** `MAX_REQUEST_BYTES` is 12 MB today, so the upload route gets its own body limit, the size setting plus headroom, still under 100 MB.
- **Guest-side people state:**
  - A family member's selfie embedding lives in `GuestMemory`, like the guest's own selfie. Nothing biometric goes to disk; after a restart the guest retakes the selfies.
  - "Not me" is stored per guest as a list of photo ids, which is not biometric.
- **The couple's corrections survive changed files:** each merge, split, hide or rename keeps the embeddings of the faces it named. When a file is re-indexed with new ids, the correction re-attaches to the nearest matching face in that photo.
- **Person and family links:**
  - The visitor enters the event password and a name, and becomes an ordinary `guests` row, logged like any guest.
  - They land on that person's or family's photos. They can still take a selfie, and can browse everything if the event allows all photos.
  - They download like any guest.
  - The link stops working when it is revoked, when the event expires, or when the event is Closed.
- **Expiry and status:**
  - Expiry is checked on each request and never changes `status`, so extending or clearing it takes effect at once.
  - An expired link behaves like Closed.
  - Locked and Closed keep their current meaning and take precedence.
  - If "Downloads close at" is unset, downloads close when the link expires.
- **Show hidden and bulk actions:**
  - Guests get the "Show hidden (N)" toggle in browse, and so does the couple.
  - In browse, select-all and zip cover what is visible, which includes expanded bursts and hidden shots when the toggle is on.
  - Select-all and zip of a guest's own matches always include every frame.
- **Approving an upload** queues indexing for that event. If indexing, a rebuild or a backfill is already running, the file is picked up when that finishes.
- **Phase 2 gate:**
  - Phase 1 passes its fixture tests and the computer-use test.
  - The couple can see the analysis signals in the dashboard: a per-photo "analysis" panel on the event page showing bursts, blur, eyes and smile. That panel is also how defaults get calibrated by eye.

## Left to the builder

- Exact table and column names, migration split.
- Clustering library choice (`hdbscan` crate or hand-written DBSCAN on a kNN graph) and the Leiden implementation, licence-checked.
- Pinned URLs and sha256 for 2d106det, eDifFIQA(T) and HSEmotion; licence text for each in `THIRD-PARTY-NOTICES.md`.
- Burst time gap and dHash distance; quality/eyes/smile weightings; threshold values for Strict/Normal/Loose. Start from the research numbers and make them constants in `pf-core::config`.
- UI layout details, following the existing admin and guest styles.

## Testing

- Unit and integration tests per crate as today; e2e Playwright flows for settings, expiry page, upload → approve → appears, people tab merge/split, burst collapse.
- A small labelled fixture set (a few photos with known bursts, a blink, a blurry face) for the analysis stage.
- Computer-use test at the end of each phase.
- Calibration on a real wedding (a few hundred tagged faces) is recommended before trusting defaults; the strictness settings exist for that reason.
