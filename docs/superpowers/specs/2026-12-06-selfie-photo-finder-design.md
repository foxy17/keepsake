# Selfie Photo Finder: Design

Date: 2026-12-06
Status: approved direction (owner: ArcFace, SCRFD, own engagement); proceed to plan

## Intent

Wedding and event photographers deliver galleries through paid services
(Kwikpic, Samaro, FotoOwl) where a guest takes a selfie and instantly sees
every photo they appear in. The owner wants the same thing **free and fully
self-hosted**: one lightweight app on their own PC (or a VPS) that they point
at an event folder, and that hands them a public, password-protected link
anyone in the world can open. The gallery is only reachable while the app is
running. That is intended, not a limitation.

Success looks like: drop in 5,000–10,000 photos, wait for a background scan,
share a link + password, and guests on their phones find their own photos in
seconds with accuracy good enough that they don't miss themselves in group
shots.

## Goals

- Selfie search over large events (5k–10k photos, roughly 20k–60k faces).
- Highest-accuracy face models available, run locally. No cloud AI, no
  per-photo fees.
- Public link with **zero networking setup**: no port forwarding, no domain,
  no router config.
- Lightweight: a single native binary plus model files. Docker is optional,
  for VPS use.
- Full owner dashboard: configuration, passwords, live visitors, access log.
- Full guest experience: their photos by default, browse all, select,
  download.

## Non-goals

- Not a public photo-hosting service or multi-tenant SaaS.
- No cloud storage or sync. Photos stay where the owner put them.
- No editing, culling, album design, or photo selling.
- No native mobile apps. The guest side is a mobile-first web page.
- No always-on hosting guarantees. The link dies when the app stops.

## Anti-goals (would make it a failure even if it "works")

- Needs Python, CUDA, manual dependency installs, or networking knowledge to
  run.
- Guests can reach photos without the password, or one event's password
  opens another event.
- Selfies or face data leak beyond the owner's machine.
- Search misses people in group photos often enough that guests give up
  (low recall is worse than a few extra false matches).
- Slow, heavy UI on phones over mobile data (full-res images served in the
  grid).

## Constraints

- **Owner's machine:** Windows 11, Ryzen 9 9900X (12 cores), 31 GB RAM,
  AMD RX 9070 XT, Docker 29 installed. No NVIDIA GPU, so CUDA is unavailable.
- **Also runs on a Linux VPS** (CPU only), via binary or Docker image.
- **Licensing:** the best face models (InsightFace SCRFD/ArcFace, LVFace,
  AdaFace) ship weights licensed for **non-commercial use only**. The owner
  **confirmed this is for their own engagement**, not paid client work, so
  these models are allowed. If that ever changes, the model must be swapped
  (see Models).
- Guests are worldwide, mostly on phones.

## Decided by the owner

- Fully self-hosted. Sharing works only while the PC/VPS is running.
- Lightweight standalone app; Rust is welcome; Docker acceptable.
- Minimal networking config: share a link, guests worldwide get in with a
  password.
- Use the best models available, running on this PC.
- Guests default to "photos I'm in" and can also browse all photos.
- Guests can select photos and download them.
- An owner UI for all configuration: passwords, settings, who accessed and
  who is accessing now.

## The design

### Architecture (*my call*)

One Rust binary (`photofinder`) containing:

- **HTTP server** (axum + tokio) serving the guest site, the admin
  dashboard, and a JSON API. Both front ends are embedded in the binary
  (built static assets via `rust-embed` or similar). The front-end framework
  is the builder's choice; keep the guest bundle small.
- **Indexer**: a background worker pool that scans an event folder,
  detects faces, computes embeddings, makes thumbnails, and stores results.
  Resumable and incremental: re-scanning only processes new or changed files.
- **Inference** via ONNX Runtime (`ort` crate). Execution provider order:
  DirectML on Windows (to use the RX 9070 XT) → CPU fallback. CPU must work
  well on its own, because the VPS and Docker paths are CPU-only.
- **Storage**: SQLite (events, photos, faces, guests, sessions, access
  log, settings) in a data folder next to the binary. Embeddings live in
  SQLite as blobs and are loaded into memory per event for search.
- **Search**: brute-force cosine similarity over in-memory normalized
  vectors (60k × 512 floats ≈ 120 MB, well under 50 ms on this CPU). No
  vector database.
- **Tunnel**: the app manages a `cloudflared` child process to open a
  Cloudflare quick tunnel (`*.trycloudflare.com`, free, no account) and
  shows the resulting URL in the dashboard. It downloads `cloudflared` on
  first use if missing. The owner can optionally use a named tunnel or their
  own domain/reverse proxy instead (e.g. on a VPS).

Running it: double-click the exe (or `photofinder` on Linux). It opens the
admin dashboard on `http://localhost:<port>` and prints the URL. First run
asks the owner to set an admin password. Models download on first run to
the data folder, with progress shown in the dashboard.

### Models

Researched December 2026. Accuracy figures are the authors' own.

| Role | Primary | Why | Fallback |
|---|---|---|---|
| Face detection + 5 landmarks | **SCRFD-10G** (InsightFace, from the `antelopev2` pack) | Strongest open detector on WIDER FACE "hard" (small, distant, angled faces), which matters for group and stage shots | SCRFD-2.5G for speed |
| Face embedding | **ArcFace R100 (`glintr100`)** from `antelopev2`, 512-d | **Owner's decision.** Proven, the standard in face-search products, ~97% IJB-C TAR @ 1e-4, faster and smaller (~250 MB) than LVFace | none needed for v1 |

- LVFace-B (ICCV 2025, slightly higher benchmarks, ~456 MB, slower ViT) was
  considered and **not chosen** by the owner. The recognizer stays behind
  one trait so it could be added later.
- Pipeline: detect → 5-point similarity-transform alignment to 112×112
  (standard ArcFace template) → embed → L2-normalize.
- Get `antelopev2` from a stable mirror (e.g. the `immich-app/antelopev2`
  Hugging Face repo or the InsightFace release). The builder confirms the
  input names, shapes and normalization from the ONNX files (ArcFace
  typically uses `(x − 127.5)/127.5` on RGB).
- **Threshold tuning (*my call*):** the plan includes a small evaluation
  harness: given a folder of photos plus a labels file (person → selfie +
  photo list), it reports recall and false matches across thresholds and
  per-face speed on CPU vs DirectML. The owner will run it on their
  engagement photos. Until then, defaults come from a public set (e.g. LFW
  pairs) and the common ArcFace cosine range (~0.35–0.45).
- Commercial use would require swapping to a permissively licensed pair
  (e.g. YuNet + SFace, both from OpenCV Zoo). That is out of scope for now,
  but the swappable recognizer keeps it possible.

### Indexing

- Formats: JPEG, PNG, HEIC/HEIF if a pure-Rust or bundled decoder is
  practical (otherwise JPEG/PNG first, HEIC later; *builder's call*).
  RAW is out of scope.
- Respect EXIF orientation before detection.
- Detection runs on a downscaled copy (long edge ~1600–2000 px, *tunable*)
  so tiny faces in large group photos still get found. The original file is
  never modified.
- Ignore faces below a minimum size (*tunable*, default ~40 px in the
  original) to avoid garbage matches.
- Generate a grid thumbnail (~400 px) and a viewer preview (~1600–2000 px)
  per photo, cached in the data folder. Originals are served only for
  downloads.
- Progress (photos done, faces found, ETA, errors) shows live in the
  dashboard. Indexing runs while the gallery is already live: guests can
  search what's indexed so far.
- Adding photos later: "Rescan folder" picks up new files.

### Matching

- Guest selfie → detect → if 0 faces: ask to retake. If more than 1 face:
  use the largest (*my call*).
- Score every face in the event; a photo matches if any face in it is ≥
  threshold. Results are sorted by best score.
- Threshold: an event-level default set by the owner (strictness slider),
  plus a guest-side "show more / fewer" control that loosens or tightens
  within a bounded range.
- **Query expansion** (*my call*, cheap recall boost): after the first
  search, take the top few very-confident matching faces, average them with
  the selfie embedding, and search again. This helps with angles and
  lighting the selfie doesn't cover.
- The selfie image is used for the search and then **discarded**. Only its
  embedding is kept for the guest's session, so results survive a page
  reload. It is never written to disk.

### Guest experience (mobile-first web)

1. **Open link** → event landing page (event name, optional cover photo).
2. **Enter**: name (required), phone or email (optional), event password
   (*my call*: the owner's question about identifying guests was open, so
   name is required so the access log is useful).
3. **Selfie**: open the front camera in the browser, with upload as a
   fallback. Shows "Finding your photos…".
4. **"Your photos"** tab (default): grid of matches. "Not you? Retake
   selfie." "Show more / fewer" control.
5. **"All photos"** tab: whole event, paginated or virtual-scrolled
   (owner can disable it).
6. **Viewer**: tap a photo → full-screen preview, swipe between photos,
   download the original.
7. **Select mode**: tap to select, select all, and "Download selected" →
   streamed zip of originals (no temp file; streams as it zips). Owner can
   disable downloads or limit them to previews.

Must feel fast on mobile data: thumbnails in grids, previews in the viewer,
lazy loading, HTTP caching headers.

### Owner dashboard (desktop web, localhost by default)

- **Admin login**: password set on first run. The dashboard is bound to
  localhost by default. Exposing it through the tunnel is an opt-in
  setting, and it always requires the admin password (*my call*, for
  safety).
- **Events**: create, rename, delete (deleting removes the index, never the
  original photos). Each event has a photo folder, guest password, cover
  photo, and its own link path (`/e/<slug>`). Multiple events are supported,
  each with its own password.
- **Indexing**: start, pause, rescan, progress, errors list.
- **Sharing**: start/stop the public tunnel, show and copy the link, QR code
  (link + optionally the password), one-click "copy invite message".
- **Live now**: guests currently active (name, device, rough location from
  IP if available, current page, last seen), driven by heartbeats or
  WebSocket.
- **Access log**: every entry (name, contact, time, IP, device or browser,
  country if resolvable), searches made, number of matches, photos viewed,
  photos and zips downloaded. Filter by event and guest, export CSV.
- **Guest controls**: revoke a guest's session, change the event password
  (kicks everyone out), and lock or close the event.
- **Settings per event**: match strictness, allow "All photos", allow
  downloads (originals / previews / none), require contact info.
- **Global settings**: port, data folder, model choice, CPU threads used for
  indexing, DirectML on/off, admin password.

### Security

- Event password checked server-side; sessions as HTTP-only signed cookies,
  scoped per event.
- Rate-limit password attempts and searches per IP.
- All photo and thumbnail URLs require a valid session for that event. No
  guessable public file paths.
- Passwords stored as Argon2 hashes.
- The tunnel gives HTTPS automatically. Plain HTTP is only on localhost.

### Load (*my call*)

- Expect bursts: 200+ guests scanning a QR code within minutes.
- Selfie inference goes through a bounded queue with a small worker pool.
  Guests see "You're #N in line" instead of timeouts. Indexing pauses or
  yields while selfie requests are waiting.
- The home upload speed is the real limit on downloads. The dashboard shows
  current bandwidth use. Zips stream at whatever speed the connection allows.
  The owner can switch downloads to previews (~2000 px) if the connection
  can't keep up.

### Docker / VPS (*my call*)

- **First release targets the owner's PC.** The VPS path is the same binary
  in a slim Linux Docker image. Mounts: photos (read-only) and data.
- The data folder is self-contained and portable: the owner can index on the
  PC (fast) and copy the photos folder and data folder to the VPS to serve
  from there, so a small VPS doesn't have to index. Paths are stored relative
  to the event's photo folder so the copy works. No sync or upload feature in
  the first release.
- On a VPS the owner can use the quick tunnel or a real domain behind a
  reverse proxy. Both are documented, neither is required.

## Left to the builder

- Front-end framework and styling (keep the guest bundle light; must look
  good on phones).
- Exact crate choices (image decoding, zip streaming, SQLite layer).
- Exact default thresholds and size limits, tuned from the accuracy check.
- Thread pool sizing, batching for inference, and the DirectML-vs-CPU
  default, decided from measurements.
- Whether to fetch IP-to-country data (an offline GeoLite-style DB) or skip
  the country column.
- Cross-compilation and release packaging (Windows exe, Linux binary,
  Docker image).

## Open questions

None blocking.

- *My call:* the default link is the free quick tunnel, whose URL changes
  on restart. That fits sharing the link after the engagement. The
  dashboard shows a clear "link changed, re-share" notice. A permanent link
  (named tunnel with the owner's own domain) is a documented manual option,
  not built into v1.
