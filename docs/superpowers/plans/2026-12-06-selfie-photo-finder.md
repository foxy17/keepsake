# Selfie Photo Finder Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `photofinder`, one self-hosted Rust binary that indexes an event photo folder with SCRFD + ArcFace, serves a password-protected mobile guest gallery with selfie search, and gives the owner a localhost dashboard with a one-click Cloudflare quick tunnel.

**Architecture:** A Cargo workspace of small crates (core contract, store, imaging, inference, search, tunnel, services, indexer, eval, server) linked into one binary. Two Preact front ends (guest, admin) are built with Vite and embedded with `rust-embed`. The server listens twice on localhost: a *local* listener (admin + guest) and a *public* listener (guest only) that `cloudflared` forwards to.

**Tech Stack:** Rust stable (MSVC), axum 0.8 + tokio, rusqlite (bundled SQLite, WAL), `ort` =2.0.0-rc.15 (ONNX Runtime; DirectML on Windows, CPU elsewhere), `image` + `fast_image_resize`, `async_zip`, `argon2`, `ts-rs`; Preact + Vite + TypeScript + Vitest; Playwright for E2E; Docker for the Linux/VPS path.

**Spec:** `docs/superpowers/specs/2026-12-06-selfie-photo-finder-design.md` (read it before any task).

## Global Constraints

- Models: detector **SCRFD-10G** and recognizer **ArcFace R100 `glintr100`**, both from `antelopev2`. Non-commercial weights; allowed because this is the owner's own engagement. The recognizer and detector stay behind the `FaceEmbedder` / `FaceDetector` traits.
- Running the app must never need Python, CUDA, manual dependency installs, or networking knowledge. Python may not appear in any build, test, or run step.
- CPU-only must work well on its own (VPS and Docker are CPU-only). DirectML is an optimization on Windows with automatic CPU fallback.
- No cloud AI, no vector database, no cloud storage. Photos stay where the owner put them; originals are never modified, moved, or deleted by any code path.
- A selfie image is never written to disk. Only its embedding is kept, in process memory, for the guest's session.
- Every photo, thumbnail, preview, and zip URL requires a valid session for that event (the only exception is the cover image the owner picks for the landing page). One event's password or cookie never opens another event.
- Passwords are stored only as Argon2 hashes.
- Grids serve thumbnails (long edge 400 px), the viewer serves previews (long edge 1920 px), originals are served only for downloads.
- Low recall is worse than a few extra false matches: when tuning, prefer the looser threshold.
- Formats in v1: JPEG and PNG. HEIC/HEIF and RAW are skipped (see Decisions). (HEIC part superseded by 2026-12-06-heic-support.md.)
- Photo paths are stored relative to the event's photo folder, with forward slashes, so the data folder is portable between PC and VPS.
- Machine: Windows 11, Ryzen 9 9900X (12 cores), 31 GB RAM, AMD RX 9070 XT (no CUDA), Docker 29.5, Node 20.19 / npm 10.8, cloudflared on PATH. Rust 1.100.1 (stable, `x86_64-pc-windows-msvc`) is installed. Shells: PowerShell 7 and Git Bash. If `cargo` is not found in a shell, prepend `$env:USERPROFILE\.cargo\bin` to `PATH`.
- Dependency manifests (`Cargo.toml` files, `Cargo.lock`, `web/**/package.json`, `web/package-lock.json`) are frozen after Task 2. A parallel task that needs a new dependency asks the orchestrator, who adds it on `main` between waves.
- A task edits only the files in its **Files** block. Shared contract files (`crates/pf-core/**`, `web/shared/**`) change only in Tasks 2, 3 and 19.
- Scope is the spec. Do not add features.

## Review Focus

Failure modes the spec implies but does not spell out. Each has a test in the task that owns the code.

1. **Venue Wi-Fi puts 200 guests behind one public IP.** Per-IP rate limits must not lock out real guests: only *failed* password attempts count, and search limits are per session with a high per-IP ceiling. (Test: Task 16 `fifty_guests_from_one_ip_all_enter`.)
2. **The photo folder is unavailable at rescan** (external drive unplugged, path typo, empty mount). The index must not be wiped; the dashboard shows an error. (Tests: Task 13 `missing_folder_does_not_wipe_index`, `empty_folder_does_not_wipe_index`.)
3. **"All photos" is disabled but photo IDs are sequential integers.** A guest must not reach non-matching photos by guessing IDs in thumb, preview, download, or zip URLs. (Test: Task 16 `all_photos_off_blocks_non_matching_ids`.)
4. **Bad files in a real event folder:** truncated JPEG, zero-byte file, a `.jpg` that is really HEIC, 100-megapixel panorama, Unicode and spaces in names. Each bad file becomes one row in the errors list, indexing continues, nothing panics, and an unchanged bad file is not retried on every rescan. (Tests: Task 5 decode tests; Task 13 `corrupt_file_recorded_and_skipped`, `unicode_and_spaces_in_paths`.)
5. **Large or interrupted zip downloads:** more than 4 GB selected (needs zip64), the guest's phone drops the connection mid-zip (server must stop reading files), an original was moved after indexing. (Tests: Task 16 `zip64_over_4gb` (ignored, run once), `zip_stops_when_client_disconnects`, `zip_lists_missing_files`.)

## Decisions made in this plan (builder's calls the spec left open)

| Topic | Decision |
|---|---|
| Front end | Preact + Vite + TypeScript, hand-written CSS, no UI library. Admin uses `qrcode-generator` for QR. Hash routing in admin; guest is a single page at `/e/<slug>/`. |
| Admin stays on localhost | Two listeners. Local `127.0.0.1:8470` serves admin + guest. Public `127.0.0.1:8471` serves guest only and is the tunnel target. Admin routes on the public listener return 404 unless the `expose_admin` setting is on (then they still need the admin password). First-run setup is refused on the public listener always. |
| HEIC | Not in v1. No practical pure-Rust decoder; bundling libheif breaks "single lightweight binary". The guest page re-encodes any selfie to JPEG in the browser, so iPhone selfies still work. Superseded by 2026-12-06-heic-support.md. |
| Country column | Read Cloudflare's `Cf-Ipcountry` header on the public listener. No GeoLite database. Empty when absent. |
| QR "with password" | The server only has the Argon2 hash, so the Sharing panel has an "include password" field the owner types into. The QR/invite link becomes `<url>/e/<slug>/#pw=<password>`; the guest page prefills from the fragment (fragments are not sent to servers). |
| Selfie embedding | Held in process memory only. A server restart means guests retake the selfie. |
| Event states | `open`; `locked` = no new guests can enter, existing sessions keep working; `closed` = all guest requests refused. |
| Live viewers | Guest heartbeat POST every 15 s; admin polls every 5 s. No WebSocket. "Active" = seen in the last 45 s. |
| Selfie queue | Ticket + polling so guests see "You're #N in line". 2 workers, capacity 256. |
| Rate limits | Guest password: 20 failures per 10 min per (IP, event). Admin login: 10 failures per 10 min per IP. Selfie search: 6 per minute per session and 120 per minute per IP. |
| Settings that need a restart | Port, detector model, indexing threads, DirectML on/off. The dashboard says "restart to apply". Data folder is shown read-only; it is chosen with `--data-dir` (default `data` next to the exe). |
| Model choice | Detector: SCRFD-10G (default) or SCRFD-2.5G (faster). One recognizer. |
| Inference concurrency | One ONNX session per model behind a mutex, ONNX intra-op threads do the parallel work. Decode/resize/thumbnail run on a worker pool. Selfie jobs pre-empt indexing through `InferenceGate`. |
| Zip | Stored (no compression), streamed, entries named by relative path, zip64. |
| Changed files | A file whose size or mtime changed is re-indexed as a new photo row (new id), so image URLs can be cached as immutable. |
| Cover photo | The event cover is the one image served without a session (it is on the landing page, before the password). It is only served when the owner has picked a cover. |
| Test fixtures | Models from `immich-app/antelopev2` on Hugging Face (SHA-256 pinned). Sample faces: InsightFace `t1.jpg` (6 faces) and LFW. A 293-photo sample event is built from LFW for E2E and the smoke test. |

## Execution model (parallel waves)

Each parallel task runs in its own git worktree and branch (`task/NN-name`) created from `main` at the start of its wave. At the end of a wave the orchestrator merges all task branches into `main` and runs the wave gate before starting the next wave. Because every task owns disjoint files and manifests are frozen, merges are conflict-free.

Set `PF_ASSETS_DIR=C:\Users\arnav\orca\projects\PhotoAI\assets` for every worker so worktrees share the downloaded models and sample images (the folder is git-ignored and filled by Task 3).

| Wave | Tasks (parallel within a wave) | Needs |
|---|---|---|
| 0 (sequential) | 1 Verify toolchain → 2 Foundation → 3 Fetch helper + test assets | — |
| 1 (8 parallel) | 4 Store · 5 Imaging · 6 Inference · 7 Search · 8 Tunnel · 9 Services · 10 Guest UI · 11 Admin UI | Wave 0 (10 and 11 need only Task 2) |
| 2a (sequential, minutes) | 12 Indexer API skeleton, committed on `main` | T4, T7 |
| 2b (3 parallel) | 13 Indexer · 14 Eval harness · 15 Server core + binary | 13: T4,5,7,12 · 14: T5,6,7 · 15: T4,7,8,9,12 |
| 3 (3 parallel) | 16 Guest API · 17 Admin API · 18 Docker + packaging + README | 16,17: T13,15 · 18: T15 |
| 4 (sequential) | 19 Real-model integration + tuning → 20 Playwright E2E → 21 Windows release run + smoke checklist | everything |

Tasks 10 and 11 depend only on Task 2 and are the longest; they may keep running through Wave 2 as long as they merge before Wave 4. Tasks 16 and 17 both work inside `crates/pf-server` but in separate folders (`src/guest/**`, `src/admin/**`); Task 15 creates both `mod.rs` files and the shared state so neither touches the other's files.

**Wave gate** (run on `main` after each merge):

```powershell
cargo fmt --all --check; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace
npm --prefix web run build; npm --prefix web test
```

Expected: all pass. From Wave 1 on, also `cargo test --workspace --release -- --ignored --skip zip64 --skip real_tunnel --skip lfw_full` (needs `PF_ASSETS_DIR`; these are the real-model tests).

## File structure

```
Cargo.toml                 workspace, [workspace.dependencies] pins
rust-toolchain.toml  .cargo/config.toml  .gitignore
crates/
  pf-core/       contract: constants, types, traits, DTOs, InferenceGate, FakeAnalyzer, fetch helper, model manifest
  pf-store/      SQLite schema + typed queries
  pf-imaging/    decode, EXIF orientation, resize, JPEG encode, thumb/preview
  pf-inference/  ort sessions, SCRFD, ArcFace, alignment, FaceEngine, model download
  pf-search/     in-memory per-event index, cosine search, query expansion
  pf-tunnel/     cloudflared process manager
  pf-services/   rate limiter, presence, bandwidth meter, ticketed job queue, device label, slugify
  pf-indexer/    folder scan/diff, worker pool, progress, pause/resume
  pf-eval/       threshold and speed evaluation harness (library)
  pf-server/     axum app: state, auth, static assets, guest API, admin API
  photofinder/   the binary (CLI, startup)
  xtask/         `cargo xtask fetch-assets`
web/
  package.json   npm workspaces: shared, guest, admin
  shared/        generated API types (ts-rs) + re-export
  guest/         guest SPA (Vite base /_g/)
  admin/         admin SPA (Vite base /admin/)
  e2e/           Playwright (Task 20)
docker/Dockerfile  docker-compose.yml  scripts/build.ps1  scripts/package.ps1  README.md
docs/eval-baseline.md  docs/smoke-test.md
assets/          git-ignored: models/, samples/, lfw/, sample-event/
```

Data folder at runtime: `photofinder.db`, `models/`, `cache/<event_id>/{thumb,preview}/<photo_id>.jpg`, `bin/cloudflared[.exe]`.

---

## Shared contract

Task 2 writes the constants, types, traits, model manifest and DTOs below into `pf-core` (and generates the TypeScript); Task 4 owns the SQL file. Every other task codes against this section. Names here are final.

### Constants (`pf_core::config`)

```rust
pub const EMBED_DIM: usize = 512;
pub const THUMB_LONG_EDGE: u32 = 400;      pub const THUMB_QUALITY: u8 = 80;
pub const PREVIEW_LONG_EDGE: u32 = 1920;   pub const PREVIEW_QUALITY: u8 = 85;
pub const DETECT_LONG_EDGE: u32 = 1920;    pub const SELFIE_DETECT_LONG_EDGE: u32 = 640;
pub const MIN_FACE_PX: u32 = 40;           pub const DET_THRESHOLD: f32 = 0.5;   pub const NMS_IOU: f32 = 0.4;
pub const MAX_DECODE_PIXELS: u64 = 200_000_000;  pub const MAX_SELFIE_PIXELS: u64 = 50_000_000;
pub const DEFAULT_MATCH_THRESHOLD: f32 = 0.40;   // Task 19 may change after measurement
pub const THRESHOLD_MIN: f32 = 0.25;       pub const THRESHOLD_MAX: f32 = 0.60;
pub const GUEST_ADJUST_STEP: f32 = 0.03;   pub const GUEST_ADJUST_MAX: i8 = 2;   // "show more" = +1 = threshold - 0.03
pub const EXPAND_MIN_SCORE: f32 = 0.55;    pub const EXPAND_TOP_K: usize = 5;
pub const DEFAULT_PORT: u16 = 8470;        // public listener = port + 1
pub const HEARTBEAT_SECS: u64 = 15;        pub const LIVE_WINDOW_SECS: u64 = 45;
pub const SELFIE_MAX_BYTES: usize = 10 * 1024 * 1024;
pub const SELFIE_WORKERS: usize = 2;       pub const SELFIE_QUEUE_CAP: usize = 256;
pub const PAGE_DEFAULT: u32 = 60;          pub const PAGE_MAX: u32 = 200;
pub const PW_FAIL_LIMIT: u32 = 20;         pub const ADMIN_FAIL_LIMIT: u32 = 10;  pub const FAIL_WINDOW_SECS: u64 = 600;
pub const SELFIE_PER_SESSION_PER_MIN: u32 = 6;   pub const SELFIE_PER_IP_PER_MIN: u32 = 120;
pub const ADMIN_SESSION_DAYS: i64 = 30;
```

### Core types and traits (`pf_core::{types, traits, gate, error}`)

```rust
pub type EventId = i64; pub type PhotoId = i64; pub type FaceId = i64; pub type GuestId = i64;

pub struct BBox { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }           // pixels in the image passed in
pub struct DetectedFace { pub bbox: BBox, pub score: f32, pub landmarks: [[f32; 2]; 5] }
pub struct AnalyzedFace { pub bbox: BBox, pub det_score: f32, pub embedding: Vec<f32> } // len 512, L2-normalized
pub struct AnalyzeOpts { pub detect_long_edge: u32, pub min_face_px: u32, pub det_threshold: f32 }
impl AnalyzeOpts { pub const INDEX: Self; /* 1920, 40, 0.5 */  pub const SELFIE: Self; /* 640, 0, 0.5 */ }

pub trait FaceDetector: Send + Sync {   // detects on a copy downscaled to `long_edge`; returns coords in `img` pixels
    fn detect(&self, img: &image::RgbImage, long_edge: u32, det_threshold: f32) -> Result<Vec<DetectedFace>>;
}
pub trait FaceEmbedder: Send + Sync {   // input: aligned 112x112 crops; output: one L2-normalized 512-vector each
    fn embed(&self, aligned: &[image::RgbImage]) -> Result<Vec<Vec<f32>>>;
}
pub trait FaceAnalyzer: Send + Sync {   // detect -> drop faces whose bbox short side < min_face_px -> align -> embed
    fn analyze(&self, img: &image::RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>>;
}
pub type AnalyzerSlot = std::sync::Arc<std::sync::OnceLock<std::sync::Arc<dyn FaceAnalyzer>>>;

pub struct InferenceGate;               // selfie jobs pre-empt indexing
impl InferenceGate {
    pub fn new() -> Arc<Self>;
    pub fn selfie_guard(self: &Arc<Self>) -> SelfieGuard;   // pending += 1; Drop: pending -= 1 and wake waiters
    pub fn pending(&self) -> usize;
    pub async fn wait_idle(&self);                          // resolves when pending == 0
}

#[derive(thiserror::Error)] pub enum Error { Io(#[from] std::io::Error), Image(String), Db(String),
    Inference(String), Net(String), NotFound, Invalid(String) }   // Invalid carries a machine code, e.g. "slug_taken"
pub type Result<T> = std::result::Result<T, Error>;
```

`pf_core::fake::FakeAnalyzer` (always compiled; used by tests and the hidden `--fake-analyzer` flag): quantize a pixel to bits `(r>=128, g>=128, b>=128)`; all-false is "no face". Sample pixel `(0,0)` → face A with bbox = left two-thirds of the image; sample pixel `(w-1,0)` → face B with bbox = right third, only if its bits differ from A's. Embedding = one-hot at index `r + 2g + 4b` (1..=7). `det_score` 0.99. Faces whose bbox short side < `min_face_px` are dropped. `pf_core::testing::write_color_png(path, w, h, left: [u8;3], right: [u8;3])` writes a split-colour PNG; `pf_core::testing::assets_dir() -> PathBuf` returns `$PF_ASSETS_DIR` or `<workspace root>/assets`.

### Model manifest (`pf_core::models`)

```rust
pub struct RemoteFile { pub name: &'static str, pub url: &'static str, pub sha256: Option<&'static str>, pub size: Option<u64> }
pub const SCRFD_10G: RemoteFile = RemoteFile { name: "scrfd_10g_bnkps.onnx",
    url: "https://huggingface.co/immich-app/antelopev2/resolve/main/detection/model.onnx",
    sha256: Some("5838f7fe053675b1c7a08b633df49e7af5495cee0493c7dcf6697200b85b5b91"), size: Some(16_923_827) };
pub const GLINTR100: RemoteFile = RemoteFile { name: "glintr100.onnx",
    url: "https://huggingface.co/immich-app/antelopev2/resolve/main/recognition/model.onnx",
    sha256: Some("4ab1d6435d639628a6f3e5008dd4f929edf4c4124b1a7169e1048f9fef534cdf"), size: Some(260_665_334) };
pub const SCRFD_2_5G: RemoteFile = RemoteFile { name: "scrfd_2.5g_bnkps.onnx",
    url: "https://huggingface.co/immich-app/buffalo_m/resolve/main/detection/model.onnx",
    sha256: Some("041f73f47371333d1d17a6fee6c8ab4e6aecabefe398ff32cca4e2d5eaee0af9"), size: Some(3_292_009) };
pub fn required(detector: DetectorModel) -> [&'static RemoteFile; 2];   // [detector, GLINTR100]
```

(URLs, sizes and hashes were verified on 2026-12-06.)

### HTTP API

All bodies are JSON unless noted. Errors are `ApiErrorBody { error, message, retry_after_secs? }`. Timestamps are unix seconds. Error codes: `unauthorized` 401, `wrong_password` 401, `rate_limited` 429, `event_locked` 403, `event_closed` 403, `all_photos_disabled` 403, `downloads_disabled` 403, `not_found` 404, `file_missing` 404, `no_selfie` 409, `setup_done` 409, `name_required` 422, `contact_required` 422, `folder_not_found` 422, `invalid` 422, `queue_full` 503, `models_not_ready` 503.

**Guest** — base `/e/{slug}/api`. Cookie `pf_guest`: signed, HttpOnly, SameSite=Lax, `Path=/e/{slug}`, `Secure` when the request arrived over HTTPS. "Session" means a valid cookie for this event.

| Method + path | Auth | Request | Response |
|---|---|---|---|
| `GET /event` | none | — | `EventPublic` (404 `not_found` for unknown slug) |
| `GET /cover` | none | — | JPEG preview of the cover photo, or 404 |
| `POST /enter` | none | `EnterRequest` | `GuestSessionInfo` + Set-Cookie; `wrong_password`, `rate_limited`, `event_locked`, `event_closed`, `name_required`, `contact_required` |
| `POST /selfie` | session | multipart, field `selfie`, ≤ 10 MB | 202 `SelfieTicket`; `rate_limited`, `queue_full`, `models_not_ready` |
| `GET /selfie/{ticket}` | session | — | `SelfieStatus` |
| `GET /photos?scope&offset&limit&adjust` | session | `PhotosQuery` | `PhotoPage`; `no_selfie` (scope=mine), `all_photos_disabled` (scope=all) |
| `GET /photo-ids?scope&adjust` | session | — | `PhotoIds` (same order as `/photos`) |
| `GET /photos/{id}/thumb` | session | — | JPEG, `Cache-Control: private, max-age=31536000, immutable` |
| `GET /photos/{id}/preview` | session | — | JPEG, same caching; logs `view` |
| `GET /photos/{id}/download` | session | — | attachment: original (`originals`), preview (`previews`), or `downloads_disabled`; logs `download` |
| `POST /zip` | session | form-urlencoded `ids=1,2,3` | streamed `application/zip`, `Content-Disposition: attachment; filename="<slug>-photos.zip"`; logs `zip` |
| `POST /heartbeat` | session | `Heartbeat` | 204 |

`scope=mine` order: best score first. `scope=all` order: `rel_path` ascending. `adjust` is clamped to −2..=2; effective threshold = `event.match_threshold − adjust × 0.03`.

**Admin** — base `/admin/api`. Cookie `pf_admin`: signed, HttpOnly, SameSite=Strict, `Path=/admin`. All routes need an admin session except `GET /state`, `POST /setup`, `POST /login`.

| Method + path | Request | Response |
|---|---|---|
| `GET /state` | — | `AdminState` |
| `POST /setup` | `PasswordBody` | 204 + cookie; `setup_done`; 404 on the public listener |
| `POST /login` · `POST /logout` | `PasswordBody` · — | 204 (+cookie); `wrong_password`, `rate_limited` |
| `GET /events` · `POST /events` | — · `EventCreate` | `EventAdmin[]` · `EventAdmin`; `folder_not_found` |
| `GET /events/{id}` · `PATCH /events/{id}` · `DELETE /events/{id}` | — · `EventPatch` · — | `EventAdmin` · `EventAdmin` · 204 |
| `GET /events/{id}/index` · `POST /events/{id}/index` | — · `IndexCommand` | `IndexStatus`; `models_not_ready` |
| `GET /events/{id}/index/errors` | — | `IndexErrorItem[]` |
| `GET /events/{id}/photos?offset&limit` | — | `AdminPhotoPage` |
| `GET /events/{id}/photos/{pid}/thumb` | — | JPEG |
| `GET /tunnel` · `POST /tunnel` · `POST /tunnel/ack` | — · `TunnelCommand` · — | `TunnelStatus` · `TunnelStatus` · 204 |
| `GET /live` | — | `LiveStatus` |
| `GET /guests?event_id` · `POST /guests/{id}/revoke` | — | `GuestAdmin[]` · 204 |
| `GET /log?event_id&guest_id&offset&limit` · `GET /log.csv?event_id&guest_id` | — | `LogPage` · `text/csv` |
| `GET /settings` · `PATCH /settings` · `POST /settings/password` | — · `GlobalSettingsPatch` · `ChangePassword` | `GlobalSettings` · `GlobalSettings` · 204 |
| `GET /models` | — | `ModelsStatus` |

**Static:** `GET /e/{slug}/` → guest `index.html` (`Cache-Control: no-cache`); `GET /_g/*` → guest assets (immutable); `GET /admin/` → admin `index.html`; `GET /admin/assets/*` → admin assets; local `GET /` → 302 `/admin/`; public `GET /` → 404.

### DTOs (`pf_core::api`)

Every type derives `Serialize, Deserialize, Clone, Debug, ts_rs::TS` with `#[ts(export)]`. Enums use `#[serde(rename_all = "snake_case")]`. Every `i64`/`u64` field carries `#[ts(type = "number")]`. Option fields serialize as `null`.

```rust
pub struct ApiErrorBody { pub error: String, pub message: String, pub retry_after_secs: Option<u32> }
pub enum EventStatus { Open, Locked, Closed }
pub enum DownloadMode { Originals, Previews, None }
pub enum DetectorModel { #[serde(rename = "scrfd_10g")] Scrfd10g, #[serde(rename = "scrfd_2_5g")] Scrfd2_5g }

// guest
pub struct GuestSessionInfo { pub name: String, pub has_selfie: bool }
pub struct EventPublic { pub slug: String, pub name: String, pub has_cover: bool, pub status: EventStatus,
    pub require_contact: bool, pub allow_all_photos: bool, pub download_mode: DownloadMode,
    pub session: Option<GuestSessionInfo> }
pub struct EnterRequest { pub name: String, pub contact: Option<String>, pub password: String }
pub struct SelfieTicket { pub ticket: String }
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SelfieStatus { Queued { position: u32 }, Processing, Done { match_count: u32 }, Failed { reason: SelfieFailure } }
pub enum SelfieFailure { NoFace, BadImage, NotReady }
pub enum Scope { Mine, All }
pub struct PhotosQuery { pub scope: Scope, pub offset: Option<u32>, pub limit: Option<u32>, pub adjust: Option<i8> }
pub struct PhotoItem { pub id: i64, pub width: u32, pub height: u32, pub score: Option<f32> }
pub struct PhotoPage { pub items: Vec<PhotoItem>, pub total: u32, pub next_offset: Option<u32> }
pub struct PhotoIds { pub ids: Vec<i64> }
pub enum GuestPage { Landing, Selfie, Mine, All, Viewer }
pub struct Heartbeat { pub page: GuestPage }

// admin
pub struct AdminState { pub needs_setup: bool, pub authenticated: bool, pub version: String }
pub struct PasswordBody { pub password: String }
pub struct ChangePassword { pub current: String, pub new: String }
pub struct EventAdmin { pub id: i64, pub slug: String, pub name: String, pub photo_dir: String, pub status: EventStatus,
    pub cover_photo_id: Option<i64>, pub match_threshold: f32, pub allow_all_photos: bool,
    pub download_mode: DownloadMode, pub require_contact: bool, pub created_at: i64,
    pub photo_count: u32, pub face_count: u32, pub guest_count: u32 }
pub struct EventCreate { pub name: String, pub photo_dir: String, pub password: String }
pub struct EventPatch { pub name: Option<String>, pub photo_dir: Option<String>, pub password: Option<String>,
    pub cover_photo_id: Option<Option<i64>>, pub status: Option<EventStatus>, pub match_threshold: Option<f32>,
    pub allow_all_photos: Option<bool>, pub download_mode: Option<DownloadMode>, pub require_contact: Option<bool> }
pub enum IndexState { Idle, Scanning, Running, Paused, Done, Error }
pub struct IndexStatus { pub state: IndexState, pub total: u32, pub done: u32, pub faces: u32, pub errors: u32,
    pub photos_per_sec: f32, pub eta_secs: Option<u32>, pub message: Option<String> }
pub enum IndexAction { Start, Pause }           // Start also means resume and rescan
pub struct IndexCommand { pub action: IndexAction }
pub struct IndexErrorItem { pub rel_path: String, pub message: String, pub ts: i64 }
pub struct AdminPhoto { pub id: i64, pub rel_path: String, pub face_count: u32 }
pub struct AdminPhotoPage { pub items: Vec<AdminPhoto>, pub total: u32, pub next_offset: Option<u32> }
pub enum TunnelPhase { Stopped, Downloading, Starting, Running, Error }
pub struct TunnelStatus { pub state: TunnelPhase, pub url: Option<String>, pub url_changed: bool, pub error: Option<String> }
pub enum TunnelAction { Start, Stop }
pub struct TunnelCommand { pub action: TunnelAction }
pub struct LiveGuest { pub guest_id: i64, pub event_id: i64, pub event_name: String, pub name: String,
    pub device: String, pub country: Option<String>, pub page: GuestPage, pub last_seen: i64 }
pub struct LiveStatus { pub guests: Vec<LiveGuest>, pub bandwidth_bps: u64, pub selfie_queue: u32 }
pub struct GuestAdmin { pub id: i64, pub event_id: i64, pub name: String, pub contact: Option<String>,
    pub first_seen: i64, pub last_seen: i64, pub ip: Option<String>, pub country: Option<String>,
    pub device: String, pub revoked: bool, pub searches: u32, pub views: u32, pub downloads: u32 }
pub enum LogKind { Enter, EnterFailed, Search, View, Download, Zip }
pub struct LogEntry { pub id: i64, pub ts: i64, pub event_id: i64, pub event_name: String,
    pub guest_id: Option<i64>, pub guest_name: Option<String>, pub contact: Option<String>,
    pub kind: LogKind, pub detail: serde_json::Value, pub ip: Option<String>, pub country: Option<String>, pub device: String }
pub struct LogPage { pub items: Vec<LogEntry>, pub next_offset: Option<u32> }
pub struct GlobalSettings { pub port: u16, pub data_dir: String, pub detector_model: DetectorModel,
    pub index_threads: u32, pub use_directml: bool, pub expose_admin: bool }
pub struct GlobalSettingsPatch { pub port: Option<u16>, pub detector_model: Option<DetectorModel>,
    pub index_threads: Option<u32>, pub use_directml: Option<bool>, pub expose_admin: Option<bool> }
pub enum ModelsState { Missing, Downloading, Loading, Ready, Error }
pub struct ModelFileStatus { pub name: String, pub done: u64, pub total: u64 }
pub struct ModelsStatus { pub state: ModelsState, pub files: Vec<ModelFileStatus>, pub provider: Option<String>, pub error: Option<String> }
```

Log `detail` by kind: `enter` `{}` · `enter_failed` `{"name": "..."}` · `search` `{"matches": n}` · `view` `{"photo_id": n}` · `download` `{"photo_id": n, "mode": "originals"}` · `zip` `{"count": n, "mode": "originals"}`.

### Database schema (`crates/pf-store/migrations/001_init.sql`, owned by Task 4)

```sql
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- keys: admin_password_hash, cookie_key, port, detector_model, index_threads, use_directml, expose_admin, last_shared_url
CREATE TABLE events (
  id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, photo_dir TEXT NOT NULL,
  password_hash TEXT NOT NULL, password_version INTEGER NOT NULL DEFAULT 1, cover_photo_id INTEGER,
  status TEXT NOT NULL DEFAULT 'open', match_threshold REAL NOT NULL DEFAULT 0.40,
  allow_all_photos INTEGER NOT NULL DEFAULT 1, download_mode TEXT NOT NULL DEFAULT 'originals',
  require_contact INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL);
CREATE TABLE photos (
  id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, file_size INTEGER NOT NULL, mtime_ms INTEGER NOT NULL,
  width INTEGER NOT NULL, height INTEGER NOT NULL, face_count INTEGER NOT NULL, indexed_at INTEGER NOT NULL,
  UNIQUE(event_id, rel_path));
CREATE TABLE faces (
  id INTEGER PRIMARY KEY, photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
  event_id INTEGER NOT NULL, x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
  det_score REAL NOT NULL, embedding BLOB NOT NULL);          -- 512 little-endian f32 = 2048 bytes
CREATE INDEX faces_event ON faces(event_id);
CREATE TABLE index_errors (
  id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL, file_size INTEGER NOT NULL, mtime_ms INTEGER NOT NULL, message TEXT NOT NULL,
  ts INTEGER NOT NULL, UNIQUE(event_id, rel_path));
CREATE TABLE guests (
  id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  name TEXT NOT NULL, contact TEXT, token_hash BLOB NOT NULL UNIQUE, password_version INTEGER NOT NULL,
  ip TEXT, country TEXT, user_agent TEXT, created_at INTEGER NOT NULL, last_seen INTEGER NOT NULL, revoked_at INTEGER);
CREATE TABLE access_log (
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  guest_id INTEGER, kind TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '{}', ip TEXT, country TEXT, user_agent TEXT);
CREATE INDEX access_log_event_ts ON access_log(event_id, ts DESC);
CREATE TABLE admin_sessions (token_hash BLOB PRIMARY KEY, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL);
```

---

# Wave 0 — sequential

### Task 1: Verify the Rust toolchain and MSVC linker

Rust is already installed (checked 2026-12-06: `rustc 1.100.1`, `cargo 1.100.1`, default `stable-x86_64-pc-windows-msvc`; Visual Studio 18 Community with the C++ tools is present). This task proves a real compile + link works and pins the toolchain. It installs nothing unless a check fails.

**Files:**
- Create: `rust-toolchain.toml`, `.gitignore`

**Interfaces:**
- Produces: a verified `cargo` (stable, `x86_64-pc-windows-msvc`, rustc ≥ 1.92 — the `ort` MSRV) for every later task.

- [ ] **Step 1: Check the toolchain** (a shell opened before the install may have a stale `PATH`; the first line refreshes it)

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;" + [Environment]::GetEnvironmentVariable('Path','User') + ";" + $env:Path
rustc -vV; cargo --version; rustup show active-toolchain
```

Expected: `release: 1.92` or newer, `host: x86_64-pc-windows-msvc`, active toolchain `stable-x86_64-pc-windows-msvc`. If the host or default is not MSVC: `rustup default stable-x86_64-pc-windows-msvc`.

- [ ] **Step 2: Check for the MSVC linker**

```powershell
& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -all -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
```

Expected: at least one path (on 2026-12-06: `C:\Program Files\Microsoft Visual Studio\18\Community`).

- [ ] **Step 3: Prove compile + link with a hello-world build** (in the temp folder, not the repo)

```powershell
$d = Join-Path $env:TEMP "pf-toolcheck"; Remove-Item -Recurse -Force $d -ErrorAction SilentlyContinue
cargo new --bin $d; cargo run --manifest-path "$d\Cargo.toml"
```

Expected: `Hello, world!`.

Only if Step 2 printed nothing, or this step fails with `link.exe not found` (rustc not detecting Visual Studio 18), install the 2022 build tools and repeat Step 3:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

- [ ] **Step 4: Add `rust-toolchain.toml` and `.gitignore`**

`rust-toolchain.toml`: `channel = "stable"`, `components = ["rustfmt", "clippy"]`. `.gitignore`: `target/`, `node_modules/`, `/assets/`, `/data/`, `/dist/`, `web/*/dist/*`, `!web/*/dist/.gitkeep`, `web/e2e/test-results/`, `web/e2e/playwright-report/`.

- [ ] **Step 5: Commit** — `git add rust-toolchain.toml .gitignore; git commit -m "chore: pin Rust toolchain"`

**Done when:** Step 3 prints `Hello, world!` from PowerShell, `~/.cargo/bin/cargo --version` works in Git Bash, and `cargo fmt --version` and `cargo clippy --version` both print a version.

---

### Task 2: Foundation — workspace, `pf-core` contract, web scaffold

**Files:**
- Create: `Cargo.toml`, `.cargo/config.toml`, `crates/pf-core/{Cargo.toml,src/{lib,config,types,traits,gate,error,api,models,fake,testing}.rs}`
- Create: `crates/{pf-store,pf-imaging,pf-inference,pf-search,pf-tunnel,pf-services,pf-indexer,pf-eval,pf-server}/{Cargo.toml,src/lib.rs}`, `crates/photofinder/{Cargo.toml,src/main.rs}`, `crates/xtask/{Cargo.toml,src/main.rs}`
- Create: `web/package.json`, `web/package-lock.json`, `web/tsconfig.base.json`, `web/shared/{package.json,src/index.ts,src/generated/*.ts}`, `web/{guest,admin}/{package.json,tsconfig.json,vite.config.ts,index.html,src/main.tsx,src/smoke.test.ts,dist/.gitkeep}`
- Test: `crates/pf-core/tests/{contract,fake,gate}.rs`

**Interfaces:**
- Consumes: Task 1 toolchain.
- Produces: everything in **Shared contract** above, exactly as written; the frozen dependency manifests; `web/shared` exporting every DTO as a TypeScript type.

- [ ] **Step 1: Create the workspace and all manifests**

Root `Cargo.toml`: `resolver = "3"`, `edition = "2024"` via `[workspace.package]`, every third-party crate declared once in `[workspace.dependencies]` at its latest stable version (use `cargo add`), with one exact pin: `ort = { version = "=2.0.0-rc.15" }`. Add `[profile.dev.package."*"] opt-level = 2` so dependencies (Argon2, image decoding, ndarray) are fast in debug test runs. `.cargo/config.toml`: `[alias] xtask = "run -p xtask --"` and `[env] TS_RS_EXPORT_DIR = { value = "web/shared/src/generated", relative = true }`.

Per-crate dependencies (declare all of them now so `Cargo.lock` never changes again):

| Crate | Dependencies (dev in brackets) |
|---|---|
| pf-core | serde, serde_json, thiserror, image (jpeg, png only), ts-rs (serde-json-impl), tokio (sync), ureq, sha2, hex [tokio full, httpmock, tempfile] |
| pf-store | pf-core, rusqlite (bundled), parking_lot, serde_json [tempfile] |
| pf-imaging | pf-core, image, fast_image_resize, kamadak-exif [tempfile] |
| pf-inference | pf-core, ort, ndarray 0.17, image, parking_lot, tracing; `[target.'cfg(windows)'.dependencies] ort = { features = ["directml"] }` [pf-imaging] |
| pf-search | pf-core, parking_lot [rand] |
| pf-tunnel | pf-core, tokio (process, io-util, sync, time, rt), regex, tracing; feature `testing` [tokio full, tempfile, reqwest] |
| pf-services | pf-core, tokio, parking_lot, rand [tokio full] |
| pf-indexer | pf-core, pf-store, pf-imaging, pf-search, tokio, walkdir, parking_lot, tracing [tempfile] |
| pf-eval | pf-core, pf-imaging, pf-inference, pf-search, clap (derive), serde, serde_json, walkdir [tempfile] |
| pf-server | pf-core, pf-store, pf-imaging, pf-inference, pf-search, pf-tunnel, pf-services, pf-indexer, axum (multipart), axum-extra (cookie-signed), tokio full, tokio-util (io), tower, tower-http (compression-gzip, compression-br, trace), rust-embed, mime_guess, argon2, async_zip (tokio), futures-util, serde, serde_json, rand, sha2, base64, csv, time, tracing [tempfile, zip, http-body-util, pf-tunnel/testing] |
| photofinder | pf-server, pf-eval, pf-core, clap (derive, env), tokio, tracing-subscriber, open, anyhow [reqwest (multipart, json, cookies), tempfile, serde_json] |
| xtask | pf-core, clap, tar, flate2, serde_json, anyhow |

- [ ] **Step 2: Write the failing contract tests**

```rust
// tests/contract.rs
#[test] fn selfie_status_json() {
    assert_eq!(json(&SelfieStatus::Queued { position: 3 }), json!({"state":"queued","position":3}));
    assert_eq!(json(&SelfieStatus::Failed { reason: SelfieFailure::NoFace }), json!({"state":"failed","reason":"no_face"}));
}
#[test] fn enum_wire_names() {
    assert_eq!(json(&DownloadMode::Previews), json!("previews"));
    assert_eq!(json(&DetectorModel::Scrfd2_5g), json!("scrfd_2_5g"));
    assert_eq!(json(&LogKind::EnterFailed), json!("enter_failed"));
}
#[test] fn event_patch_distinguishes_absent_from_null_cover() {
    let p: EventPatch = serde_json::from_str(r#"{"cover_photo_id":null}"#).unwrap();
    assert_eq!(p.cover_photo_id, Some(None));
    let p: EventPatch = serde_json::from_str("{}").unwrap();
    assert_eq!(p.cover_photo_id, None);
}
#[test] fn analyze_opts_presets() {
    assert_eq!((AnalyzeOpts::INDEX.detect_long_edge, AnalyzeOpts::INDEX.min_face_px), (1920, 40));
    assert_eq!((AnalyzeOpts::SELFIE.detect_long_edge, AnalyzeOpts::SELFIE.min_face_px), (640, 0));
}
#[test] fn model_manifest() { assert_eq!(required(DetectorModel::Scrfd10g)[1].name, "glintr100.onnx"); }

// tests/fake.rs  (RED=[255,0,0] GREEN=[0,255,0] BLACK=[0,0,0]; images 300x200)
#[test] fn solid_colour_is_one_face()      { assert_eq!(analyze(RED, RED).len(), 1); }
#[test] fn split_colours_are_two_faces()   { let f = analyze(RED, GREEN); assert_eq!(f.len(), 2); assert_eq!(dot(&f[0].embedding, &f[1].embedding), 0.0); assert!(f[0].bbox.w > f[1].bbox.w); }
#[test] fn black_has_no_face()             { assert!(analyze(BLACK, BLACK).is_empty()); }
#[test] fn same_colour_same_identity()     { assert_eq!(dot(&analyze(RED, RED)[0].embedding, &analyze(RED, GREEN)[0].embedding), 1.0); }
#[test] fn survives_jpeg_noise()           { /* pixel [250,6,9] quantizes like RED */ }
#[test] fn min_face_px_drops_small_faces() { /* 60x40 image, opts.min_face_px = 40 -> right-third face (20 px wide) dropped, left kept */ }

// tests/gate.rs
#[tokio::test] async fn wait_idle_blocks_while_selfie_pending() {
    let gate = InferenceGate::new(); let g = gate.selfie_guard(); assert_eq!(gate.pending(), 1);
    assert!(timeout(Duration::from_millis(100), gate.wait_idle()).await.is_err());
    drop(g); timeout(Duration::from_millis(100), gate.wait_idle()).await.unwrap();
}
```

- [ ] **Step 3: Run** `cargo test -p pf-core` — Expected: FAIL (items not defined).

- [ ] **Step 4: Implement `pf-core`** exactly per **Shared contract**. `EventPatch.cover_photo_id` needs a double-option deserializer (`#[serde(default, deserialize_with = ...)]`).

- [ ] **Step 5: Create the other crates as empty libraries** — each `src/lib.rs` is one `//!` doc line. `photofinder/src/main.rs` prints `photofinder <version>`; `xtask/src/main.rs` prints usage.

- [ ] **Step 6: Scaffold `web/`** — npm workspaces `shared`, `guest`, `admin`. Dependencies at latest stable: `preact`, `@preact/preset-vite`, `vite`, `typescript`, `vitest`, `jsdom`, `@testing-library/preact`; admin also `qrcode-generator`. Guest `vite.config.ts`: `base: '/_g/'`, dev proxy `^/e/[^/]+/api` → `http://127.0.0.1:8470`. Admin: `base: '/admin/'`, dev proxy `/admin/api` → `http://127.0.0.1:8470`. Each app: `src/main.tsx` renders a placeholder heading, `src/smoke.test.ts` asserts `1 + 1 === 2`, scripts `dev`, `dev:mock` (`vite --mode mock`, with a committed `.env.mock` containing `VITE_MOCK=1`), `build` (`tsc --noEmit && vite build`), `test` (`vitest run`). Root scripts `build` and `test` run all workspaces. `web/shared/src/index.ts` re-exports every file in `generated/`.

- [ ] **Step 7: Run and generate**

```powershell
cargo test -p pf-core          # also writes web/shared/src/generated/*.ts via ts-rs
cargo build --workspace; cargo clippy --workspace --all-targets -- -D warnings
npm --prefix web install; npm --prefix web run build; npm --prefix web test
```

Expected: all pass; `web/shared/src/generated/EventPublic.ts` exists and contains `has_cover: boolean`; `git grep -n bigint -- web/shared` prints nothing.

- [ ] **Step 8: Commit** — `git add -A; git commit -m "feat: workspace foundation and shared contract"`

**Done when:** Step 7 passes from a clean clone, and `Cargo.lock` + `web/package-lock.json` are committed.

---

### Task 3: Download helper and test assets (`cargo xtask fetch-assets`)

**Files:**
- Create: `crates/pf-core/src/fetch.rs` (add `pub mod fetch;` to `lib.rs`), `crates/pf-core/tests/fetch.rs`
- Modify: `crates/xtask/src/main.rs`

**Interfaces:**
- Consumes: `pf_core::models::{RemoteFile, SCRFD_10G, SCRFD_2_5G, GLINTR100}`, `pf_core::testing::assets_dir`.
- Produces:
  - `pf_core::fetch::download_verified(file: &RemoteFile, dest_dir: &Path, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<PathBuf>` — blocking. Writes `<dest_dir>/<name>.part`, resumes with a `Range` header if a `.part` exists, verifies SHA-256 when given, then renames to `<dest_dir>/<name>`. Returns immediately if the final file exists and (when `size` is given) has that size. Hash mismatch → delete the `.part`, `Err(Error::Net)`.
  - Assets on disk under `assets_dir()`:
    - `models/{scrfd_10g_bnkps.onnx, scrfd_2.5g_bnkps.onnx, glintr100.onnx}`
    - `samples/t1.jpg` (6 faces; sha256 `47f682e945b659f93a9e490b9c9c4a2a864abe64dace9e1a2893845ddfd69489`) and `samples/Tom_Hanks_54745.png` (sha256 `8545da294e8c7c79911169c3915fed8528f1960cd0ed99b92453788ca4275083`), from `https://raw.githubusercontent.com/deepinsight/insightface/c6c3af7bd2d0a0bf4b78c78437357f3521aa5d52/python-package/insightface/data/images/<name>`
    - `lfw/lfw/<Person>/<Person>_NNNN.jpg` from `https://ndownloader.figshare.com/files/5976018` (`lfw.tgz`, 180,566,744 bytes) and `lfw/pairs.txt` from `https://ndownloader.figshare.com/files/5976006` (sha256 `ea42330c62c92989f9d7c03237ed5d591365e89b3e649747777b70e692dc1592`)
    - `sample-event/` built from LFW: people = `George_W_Bush, Colin_Powell, Tony_Blair, Donald_Rumsfeld, Gerhard_Schroeder, Ariel_Sharon, Hugo_Chavez, Serena_Williams`. For each: `selfies/<Person>.jpg` = image `_0001`; `photos/<Person>_0002.jpg` … `_0025.jpg` (24 files). `photos/distractors/` = image `_0001` of the first 100 LFW people (alphabetical) who have exactly one image. `photos/group/t1.jpg`. Total 293 photos. `labels.json` = `{"people":[{"name","selfie":"selfies/<Person>.jpg","photos":["<Person>_0002.jpg",…]}]}` (selfie paths relative to the labels file's folder, photo paths relative to the photos folder).

- [ ] **Step 1: Write the failing tests** (`httpmock` server; plain `#[test]`)

```rust
#[test] fn downloads_and_verifies_hash()        { /* body b"hello" + its sha256 -> Ok, file content == b"hello", no .part left */ }
#[test] fn wrong_hash_is_error_and_leaves_nothing() { /* Err(Error::Net(_)); neither file nor .part exists */ }
#[test] fn resumes_partial_file()               { /* pre-create x.part = b"hel"; mock requires header Range: bytes=3-, returns 206 b"lo"; result b"hello" */ }
#[test] fn skips_when_present_with_expected_size() { /* existing 5-byte file, size Some(5); mock.hits() == 0 */ }
#[test] fn reports_progress()                   { /* last callback == (5, Some(5)) */ }
```

- [ ] **Step 2: Run** `cargo test -p pf-core --test fetch` — Expected: FAIL.
- [ ] **Step 3: Implement `download_verified`** with `ureq` (follow redirects; figshare and Hugging Face both redirect).
- [ ] **Step 4: Run** `cargo test -p pf-core --test fetch` — Expected: PASS.
- [ ] **Step 5: Implement `cargo xtask fetch-assets`** — downloads the files above with `download_verified` (one progress line per file), extracts `lfw.tgz` with `flate2` + `tar`, builds `sample-event/`. Idempotent: a second run downloads nothing.
- [ ] **Step 6: Run it for real**

```powershell
$env:PF_ASSETS_DIR = "C:\Users\arnav\orca\projects\PhotoAI\assets"; cargo xtask fetch-assets
(Get-ChildItem -Recurse -File assets\sample-event\photos).Count                 # 293
(Get-Content assets\sample-event\labels.json | ConvertFrom-Json).people.Count   # 8
(Get-Item assets\models\glintr100.onnx).Length                                  # 260665334
```

- [ ] **Step 7: Commit** — `git commit -am "feat: verified downloader and test asset fetcher"`

**Done when:** Step 6 prints the three expected numbers and a second `cargo xtask fetch-assets` finishes in seconds.

---

# Wave 1 — eight parallel tasks

### Task 4: `pf-store` — SQLite schema and queries

**Files:**
- Create: `crates/pf-store/migrations/001_init.sql`, `crates/pf-store/src/{lib,rows,events,photos,guests,log,settings}.rs`
- Test: `crates/pf-store/tests/store.rs`

**Interfaces:**
- Consumes: `pf_core::{types::*, api::{EventStatus, DownloadMode, LogKind}, Error, Result}`.
- Produces (all methods synchronous; `Store` is `Clone`, wrapping `Arc<parking_lot::Mutex<rusqlite::Connection>>`; async callers use `spawn_blocking`):

```rust
pub struct EventRow { pub id: EventId, pub slug: String, pub name: String, pub photo_dir: String, pub password_hash: String,
    pub password_version: i64, pub cover_photo_id: Option<PhotoId>, pub status: EventStatus, pub match_threshold: f32,
    pub allow_all_photos: bool, pub download_mode: DownloadMode, pub require_contact: bool, pub created_at: i64 }
pub struct NewEvent { pub slug: String, pub name: String, pub photo_dir: String, pub password_hash: String, pub created_at: i64 }
#[derive(Default)] pub struct EventUpdate { pub name: Option<String>, pub photo_dir: Option<String>, pub password_hash: Option<String>,
    pub cover_photo_id: Option<Option<PhotoId>>, pub status: Option<EventStatus>, pub match_threshold: Option<f32>,
    pub allow_all_photos: Option<bool>, pub download_mode: Option<DownloadMode>, pub require_contact: Option<bool> }
pub struct EventCounts { pub photos: u32, pub faces: u32, pub guests: u32 }
pub struct PhotoFile { pub id: PhotoId, pub rel_path: String, pub file_size: u64, pub mtime_ms: i64 }
pub struct NewPhoto { pub event_id: EventId, pub rel_path: String, pub file_size: u64, pub mtime_ms: i64, pub width: u32, pub height: u32, pub indexed_at: i64 }
pub struct NewFace { pub bbox: BBox, pub det_score: f32, pub embedding: Vec<f32> }
pub struct PhotoRow { pub id: PhotoId, pub event_id: EventId, pub rel_path: String, pub file_size: u64, pub width: u32, pub height: u32, pub face_count: u32 }
pub struct FaceRow { pub face_id: FaceId, pub photo_id: PhotoId, pub embedding: Vec<f32> }
pub struct IndexErrorRow { pub rel_path: String, pub file_size: u64, pub mtime_ms: i64, pub message: String, pub ts: i64 }
pub struct NewGuest { pub event_id: EventId, pub name: String, pub contact: Option<String>, pub token_hash: [u8; 32],
    pub password_version: i64, pub ip: Option<String>, pub country: Option<String>, pub user_agent: Option<String>, pub now: i64 }
pub struct GuestRow { pub id: GuestId, pub event_id: EventId, pub name: String, pub contact: Option<String>, pub password_version: i64,
    pub ip: Option<String>, pub country: Option<String>, pub user_agent: Option<String>, pub created_at: i64, pub last_seen: i64, pub revoked_at: Option<i64> }
pub struct GuestSummary { pub guest: GuestRow, pub searches: u32, pub views: u32, pub downloads: u32 }  // downloads = download + zip rows
pub struct NewLogEntry { pub ts: i64, pub event_id: EventId, pub guest_id: Option<GuestId>, pub kind: LogKind,
    pub detail: serde_json::Value, pub ip: Option<String>, pub country: Option<String>, pub user_agent: Option<String> }
pub struct LogRow { pub id: i64, pub ts: i64, pub event_id: EventId, pub event_name: String, pub guest_id: Option<GuestId>, pub guest_name: Option<String>,
    pub contact: Option<String>, pub kind: LogKind, pub detail: serde_json::Value, pub ip: Option<String>, pub country: Option<String>, pub user_agent: Option<String> }
#[derive(Default)] pub struct LogFilter { pub event_id: Option<EventId>, pub guest_id: Option<GuestId>, pub offset: u32, pub limit: u32 }

impl Store {
    pub fn open(path: &Path) -> Result<Store>;            // WAL, foreign_keys=ON, busy_timeout 5 s, runs migrations
    pub fn open_in_memory() -> Result<Store>;
    pub fn get_setting(&self, key: &str) -> Result<Option<String>>;
    pub fn set_setting(&self, key: &str, value: &str) -> Result<()>;
    pub fn create_event(&self, e: NewEvent) -> Result<EventRow>;                 // duplicate slug -> Error::Invalid("slug_taken")
    pub fn list_events(&self) -> Result<Vec<EventRow>>;                          // newest first
    pub fn get_event(&self, id: EventId) -> Result<Option<EventRow>>;
    pub fn get_event_by_slug(&self, slug: &str) -> Result<Option<EventRow>>;
    pub fn update_event(&self, id: EventId, u: EventUpdate) -> Result<EventRow>; // password_hash Some(_) => password_version += 1
    pub fn delete_event(&self, id: EventId) -> Result<()>;
    pub fn event_counts(&self, id: EventId) -> Result<EventCounts>;
    pub fn list_photo_files(&self, event: EventId) -> Result<Vec<PhotoFile>>;
    pub fn insert_photo(&self, p: NewPhoto, faces: &[NewFace]) -> Result<(PhotoId, Vec<FaceId>)>; // one transaction; deletes any index_errors row for this path
    pub fn delete_photos(&self, ids: &[PhotoId]) -> Result<()>;
    pub fn get_photo(&self, event: EventId, id: PhotoId) -> Result<Option<PhotoRow>>;
    pub fn list_photos(&self, event: EventId, offset: u32, limit: u32) -> Result<Vec<PhotoRow>>; // ORDER BY rel_path
    pub fn list_photo_ids(&self, event: EventId) -> Result<Vec<PhotoId>>;                          // ORDER BY rel_path
    pub fn get_photos_by_ids(&self, event: EventId, ids: &[PhotoId]) -> Result<Vec<PhotoRow>>;    // input order, unknown/foreign ids dropped
    pub fn load_faces(&self, event: EventId) -> Result<Vec<FaceRow>>;
    pub fn record_index_error(&self, event: EventId, e: IndexErrorRow) -> Result<()>;             // upsert by (event, rel_path)
    pub fn list_index_errors(&self, event: EventId) -> Result<Vec<IndexErrorRow>>;
    pub fn create_guest(&self, g: NewGuest) -> Result<GuestRow>;
    pub fn find_guest_by_token(&self, token_hash: &[u8; 32]) -> Result<Option<GuestRow>>;
    pub fn get_guest(&self, id: GuestId) -> Result<Option<GuestRow>>;
    pub fn touch_guest(&self, id: GuestId, now: i64) -> Result<()>;
    pub fn revoke_guest(&self, id: GuestId, now: i64) -> Result<()>;
    pub fn list_guests(&self, event: Option<EventId>) -> Result<Vec<GuestSummary>>;               // last_seen DESC
    pub fn log_access(&self, e: NewLogEntry) -> Result<()>;
    pub fn query_log(&self, f: &LogFilter) -> Result<Vec<LogRow>>;                                // ts DESC, id DESC; limit 0 = no limit
    pub fn create_admin_session(&self, token_hash: &[u8; 32], now: i64, expires_at: i64) -> Result<()>;
    pub fn admin_session_valid(&self, token_hash: &[u8; 32], now: i64) -> Result<bool>;
    pub fn delete_admin_session(&self, token_hash: &[u8; 32]) -> Result<()>;
    pub fn delete_admin_sessions_except(&self, keep: Option<&[u8; 32]>) -> Result<()>;
}
```

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn open_twice_is_idempotent_and_wal()       { /* open(file) twice; PRAGMA journal_mode == "wal" */ }
#[test] fn settings_round_trip()                    { /* get missing -> None; set; get -> Some; set again overwrites */ }
#[test] fn duplicate_slug_is_slug_taken()           { /* matches!(err, Error::Invalid(c) if c == "slug_taken") */ }
#[test] fn password_change_bumps_version()          { /* update_event(password_hash: Some) -> password_version == 2; name-only update keeps 1 */ }
#[test] fn cover_can_be_set_and_cleared()           { /* Some(Some(id)) then Some(None) */ }
#[test] fn insert_photo_round_trips_embeddings()    { /* 2 faces, embedding[i] = i as f32 * 0.001; load_faces returns bit-identical f32s; face_count == 2 */ }
#[test] fn insert_photo_clears_previous_error()     { /* record_index_error then insert_photo same path -> list_index_errors empty */ }
#[test] fn list_photos_orders_by_rel_path_and_pages() { /* b.jpg, a.jpg, sub/c.jpg -> a, b, sub/c; offset 1 limit 1 -> b */ }
#[test] fn get_photos_by_ids_keeps_order_drops_foreign() { /* ids [p2, other_event_photo, p1, 999] -> [p2, p1] */ }
#[test] fn delete_photos_cascades_faces()           { /* load_faces empty afterwards */ }
#[test] fn delete_event_leaves_no_rows()            { /* photos, faces, guests, access_log, index_errors all count 0 */ }
#[test] fn guest_token_lookup_and_revoke()          { /* find by hash -> Some; wrong hash -> None; revoke sets revoked_at */ }
#[test] fn guest_summary_counts_by_kind()           { /* 2 search, 3 view, 1 download, 1 zip -> searches 2, views 3, downloads 2 */ }
#[test] fn log_filters_by_event_and_guest_newest_first() {}
#[test] fn admin_session_expiry()                   { /* valid before expires_at, invalid after; delete_admin_sessions_except(Some(k)) keeps k only */ }
```

- [ ] **Step 2: Run** `cargo test -p pf-store` — Expected: FAIL.
- [ ] **Step 3: Implement.** Copy the schema from **Shared contract** into `001_init.sql`; track the applied version with `PRAGMA user_version`. Embeddings are stored as raw little-endian `f32` bytes.
- [ ] **Step 4: Run** `cargo test -p pf-store` — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(store): SQLite schema and queries"`

---

### Task 5: `pf-imaging` — decode, orient, resize, encode

**Files:**
- Create: `crates/pf-imaging/src/{lib,decode,orient,resize,encode}.rs`
- Test: `crates/pf-imaging/tests/imaging.rs`

**Interfaces:**
- Consumes: `pf_core::config::*`, `pf_core::{Error, Result}`.
- Produces:

```rust
pub fn is_supported(path: &Path) -> bool;                                  // extension jpg | jpeg | png, case-insensitive
pub fn load_oriented(path: &Path) -> Result<RgbImage>;                     // decode, apply EXIF orientation 1-8, RGB8; > MAX_DECODE_PIXELS -> Err
pub fn decode_oriented(bytes: &[u8], max_pixels: u64) -> Result<RgbImage>; // same, from memory (selfies)
pub fn resize_long_edge(img: &RgbImage, long_edge: u32) -> RgbImage;       // Lanczos3; never upscales (returns a clone)
pub fn encode_jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>>;
pub struct Derivatives { pub thumb: Vec<u8>, pub preview: Vec<u8> }        // JPEG bytes, no EXIF
pub fn make_derivatives(img: &RgbImage) -> Result<Derivatives>;            // 400 px q80 and 1920 px q85
```

All failures return `Error::Image(message)`; nothing in this crate panics on bad input.

- [ ] **Step 1: Write the failing tests.** Build EXIF fixtures in the test with a helper that inserts this APP1 segment right after the JPEG SOI marker (`<o>` = orientation 1–8):

```
FF E1 00 22  45 78 69 66 00 00  49 49 2A 00 08 00 00 00  01 00  12 01 03 00 01 00 00 00 <o> 00 00 00  00 00 00 00
```

```rust
// source image: 40x20, left half red, right half blue
#[test] fn orientation_1_unchanged()        { /* 40x20, pixel(2,10) reddish, pixel(37,10) bluish */ }
#[test] fn orientation_3_rotates_180()      { /* 40x20, left bluish */ }
#[test] fn orientation_6_rotates_90_cw()    { /* 20x40, top reddish, bottom bluish */ }
#[test] fn orientation_8_rotates_90_ccw()   { /* 20x40, top bluish */ }
#[test] fn mirrored_orientations_2_4_5_7()  { /* 2: 40x20 left bluish; 4: 40x20 left reddish; 5 and 7: 20x40 */ }
#[test] fn decode_oriented_matches_load_oriented() {}
#[test] fn truncated_jpeg_is_err()          { /* first half of a valid JPEG -> Err(Error::Image(_)), no panic */ }
#[test] fn zero_byte_file_is_err()          {}
#[test] fn wrong_extension_content_is_err() { /* file named x.jpg containing b"\0\0\0\x18ftypheic" + zeros -> Err */ }
#[test] fn rgba_and_16bit_png_become_rgb8() {}
#[test] fn over_pixel_limit_is_err()        { /* decode_oriented(png 200x200, max_pixels 10_000) -> Err */ }
#[test] fn resize_never_upscales()          { /* 300x200 with long_edge 400 -> 300x200 */ }
#[test] fn resize_keeps_aspect()            { /* 4000x3000 -> 1920x1440 */ }
#[test] fn derivatives_sizes()              { /* 4000x3000 -> thumb decodes to 400x300, preview 1920x1440 */ }
#[test] fn is_supported_cases()             { /* a.JPG, b.jpeg, c.png true; d.heic, e.cr2, f.txt, noext false */ }
```

- [ ] **Step 2: Run** `cargo test -p pf-imaging` — Expected: FAIL.
- [ ] **Step 3: Implement.** Decode with `image` using `Limits` for the pixel cap; read orientation with `kamadak-exif`; resize with `fast_image_resize`.
- [ ] **Step 4: Run** `cargo test -p pf-imaging` — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(imaging): decode, orientation, resize, derivatives"`

---

### Task 6: `pf-inference` — SCRFD, ArcFace, alignment, engine

**Files:**
- Create: `crates/pf-inference/src/{lib,runtime,scrfd,arcface,align,engine,download}.rs`
- Test: `crates/pf-inference/tests/{unit,real_models}.rs`

**Interfaces:**
- Consumes: `pf_core::{traits::*, types::*, config::*, models::*, fetch::download_verified, api::DetectorModel, testing::assets_dir}`.
- Produces:

```rust
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Provider { DirectMl, Cpu }     // as_str(): "directml" | "cpu"
pub struct EngineConfig { pub models_dir: PathBuf, pub detector: DetectorModel, pub use_directml: bool, pub intra_threads: usize }
pub struct Timing { pub detect_ms: f32, pub embed_ms: f32, pub faces: usize }
pub struct FaceEngine;                         // impl FaceAnalyzer
impl FaceEngine {
    pub fn load(cfg: &EngineConfig) -> Result<Self>;       // falls back to CPU if DirectML cannot be used
    pub fn provider(&self) -> Provider;
    pub fn analyze_timed(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<(Vec<AnalyzedFace>, Timing)>;
}
pub struct ScrfdDetector;   // impl FaceDetector
pub struct ArcFaceEmbedder; // impl FaceEmbedder
pub fn estimate_similarity(src: &[[f32; 2]; 5], dst: &[[f32; 2]; 5]) -> [[f32; 3]; 2];   // Umeyama, no reflection
pub fn align_face(img: &RgbImage, landmarks: &[[f32; 2]; 5]) -> RgbImage;                 // 112x112, bilinear
pub fn models_present(dir: &Path, detector: DetectorModel) -> bool;
pub fn ensure_models(dir: &Path, detector: DetectorModel, progress: &mut dyn FnMut(&str, u64, Option<u64>)) -> Result<()>;
```

- [ ] **Step 1: Inspect the ONNX files and record what you find** as comments at the top of `scrfd.rs` and `arcface.rs`. Write a throwaway `#[ignore]` test that loads each model with `ort` and prints input/output names, shapes and types. Expected (confirm, do not assume): SCRFD input `[1,3,H,W]` f32 with dynamic H/W; nine outputs — for strides 8, 16, 32: scores `[N,1]`, box distances `[N,4]`, landmark offsets `[N,10]`; two anchors per cell. ArcFace input `[N,3,112,112]`, output `[N,512]`. If the ArcFace batch dimension is fixed at 1, embed one crop per run.

- [ ] **Step 2: Write the failing unit tests (no models needed)**

```rust
const TEMPLATE: [[f32; 2]; 5] = [[38.2946, 51.6963], [73.5318, 51.5014], [56.0252, 71.7366], [41.5493, 92.3655], [70.7299, 92.2041]];
#[test] fn similarity_of_template_to_itself_is_identity()   { /* m ≈ [[1,0,0],[0,1,0]] within 1e-4 */ }
#[test] fn similarity_recovers_scale_rotation_translation() { /* src = template scaled 2x, rotated 30°, shifted (100,50); applying m to src gives template within 1e-2 */ }
#[test] fn align_face_outputs_112_and_moves_eye_to_template() { /* black image with a white 9x9 dot at the source left-eye landmark; aligned pixel (38,52) is bright */ }
#[test] fn scrfd_decode_box_and_landmarks() { /* anchor centre (64,64), stride 8, distances [1,2,3,4] -> x1=56,y1=48,x2=88,y2=96; landmark offset (1,-1) -> (72,56) */ }
#[test] fn nms_drops_overlapping_lower_score() { /* IoU 0.6 pair -> higher score kept; IoU 0.2 pair -> both kept */ }
#[test] fn letterbox_maps_coordinates_back()   { /* 4000x3000 image, long_edge 1920: scale 0.48, tensor 1920x1440; detector point (480,480) maps to (1000,1000) */ }
#[test] fn letterbox_pads_to_multiple_of_32()  { /* 1000x700, long_edge 640 -> resized 640x448, tensor 640x448; 1000x710 -> resized 640x454, tensor 640x480 */ }
#[test] fn models_present_false_for_empty_dir() {}
```

- [ ] **Step 3: Write the failing real-model tests** (each `#[ignore = "needs assets: cargo xtask fetch-assets"]`; paths from `assets_dir()`)

```rust
fn engine(dml: bool) -> FaceEngine { /* models_dir = assets/models, Scrfd10g, intra_threads = 8 */ }
#[test] fn t1_group_photo_has_six_faces()         { assert_eq!(analyze("samples/t1.jpg", AnalyzeOpts::SELFIE).len(), 6); }
#[test] fn t1_at_index_resolution_has_six_faces() { /* AnalyzeOpts { detect_long_edge: 1920, min_face_px: 0, det_threshold: 0.5 } -> 6 */ }
#[test] fn tom_hanks_has_one_face()               { assert_eq!(analyze("samples/Tom_Hanks_54745.png", AnalyzeOpts::SELFIE).len(), 1); }
#[test] fn embeddings_are_unit_512()              { /* len 512, |norm - 1| < 1e-3 for every face in t1 */ }
#[test] fn same_person_scores_high_different_low() {
    // lfw/lfw/George_W_Bush/George_W_Bush_0001.jpg vs _0002.jpg, and vs lfw/lfw/Colin_Powell/Colin_Powell_0001.jpg
    assert!(cos(bush1, bush2) > 0.50); assert!(cos(bush1, powell1) < 0.25);
}
#[test] fn six_people_in_t1_are_mutually_distinct() { /* every pair cos < 0.30 */ }
#[test] fn scrfd_2_5g_also_finds_six_in_t1()      {}
#[test] fn min_face_px_filters()                  { /* t1 with min_face_px 10_000 -> 0 faces */ }
#[cfg(windows)] #[test] fn directml_matches_cpu() {
    let (d, c) = (engine(true), engine(false));
    if d.provider() != Provider::DirectMl { eprintln!("DirectML unavailable; skipped"); return; }
    /* bush1 embedding: cos(d, c) > 0.99; t1 face count equal */
}
#[test] fn ensure_models_is_noop_when_present()   { /* on assets/models: Ok, callback never reports a download */ }
```

- [ ] **Step 4: Run** `cargo test -p pf-inference` and `cargo test -p pf-inference -- --ignored` — Expected: FAIL.

- [ ] **Step 5: Implement.** Follow InsightFace's reference preprocessing; confirm against Step 1:
  - **SCRFD:** resize so the long edge equals `long_edge` (never upscale), pad right/bottom with zero bytes to a multiple of 32, RGB order, `(pixel − 127.5) / 128.0`, NCHW. Decode: anchor centres `(x·stride, y·stride)`, each repeated twice; box = centre ∓ distance·stride; landmarks = centre + offset·stride; keep `score ≥ det_threshold`; NMS at `NMS_IOU`; map back to input-image pixels.
  - **ArcFace:** align to the 112×112 `TEMPLATE` with `estimate_similarity` + inverse-warp bilinear sampling; RGB order, `(pixel − 127.5) / 127.5`; L2-normalize the output.
  - **Sessions (`runtime.rs`):** graph optimization level 3, `intra_threads` threads. With DirectML: register the DirectML execution provider, disable memory pattern, sequential execution (both are DirectML requirements). If registration or a warm-up run fails, rebuild the session on CPU and report `Provider::Cpu`. Each session lives in a `parking_lot::Mutex`.
  - **`FaceEngine::analyze`:** detect → drop faces with `min(bbox.w, bbox.h) < min_face_px` → align from the full-resolution input → embed (batch if the model allows) → return in descending bbox-area order.
  - **`ensure_models`:** `download_verified` for each file in `pf_core::models::required(detector)`.

- [ ] **Step 6: Run** both commands from Step 4 — Expected: PASS. If `same_person_scores_high_different_low` fails, the bug is in channel order, normalization or alignment; do not change the asserted numbers.
- [ ] **Step 7: Commit** — `git commit -am "feat(inference): SCRFD + ArcFace engine with DirectML fallback"`

**Done when:** all unit and ignored tests pass on this machine, and the task report states which provider `engine(true)` got.

---

### Task 7: `pf-search` — in-memory index and query expansion

**Files:**
- Create: `crates/pf-search/src/{lib,index,registry}.rs`
- Test: `crates/pf-search/tests/search.rs`

**Interfaces:**
- Consumes: `pf_core::{types::*, config::{EMBED_DIM, EXPAND_MIN_SCORE, EXPAND_TOP_K}}`.
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq)] pub struct PhotoMatch { pub photo_id: PhotoId, pub score: f32 }
#[derive(Default)] pub struct EventIndex;      // flat Vec<f32> of n*512, plus parallel face_id / photo_id vectors
impl EventIndex {
    pub fn new() -> Self;
    pub fn from_faces(rows: impl IntoIterator<Item = (FaceId, PhotoId, Vec<f32>)>) -> Self;
    pub fn push(&mut self, face: FaceId, photo: PhotoId, embedding: &[f32]);
    pub fn remove_photos(&mut self, ids: &std::collections::HashSet<PhotoId>);
    pub fn len(&self) -> usize;                                                  // faces
    pub fn search(&self, query: &[f32], threshold: f32) -> Vec<PhotoMatch>;      // best face per photo, score >= threshold, score desc then photo_id asc
    pub fn expand_query(&self, query: &[f32]) -> Vec<f32>;                       // normalize(query + up to 5 best faces with score >= 0.55); query itself if none
    pub fn search_expanded(&self, selfie: &[f32], threshold: f32) -> Vec<PhotoMatch>; // union of search(selfie) and search(expand_query(selfie)), max score per photo
}
pub struct SearchRegistry;                     // HashMap<EventId, Arc<RwLock<EventIndex>>>
impl SearchRegistry {
    pub fn new() -> Arc<Self>;
    pub fn get(&self, event: EventId) -> Option<Arc<parking_lot::RwLock<EventIndex>>>;
    pub fn insert(&self, event: EventId, index: EventIndex) -> Arc<parking_lot::RwLock<EventIndex>>;  // keeps an existing entry if present
    pub fn remove(&self, event: EventId);
}
```

- [ ] **Step 1: Write the failing tests** (`u(i)` = 512-d one-hot at `i`; `mix(a, x, b, y)` = `a·x + b·y`)

```rust
#[test] fn groups_faces_by_photo_with_best_score() { /* photo 1 has faces cos 0.9 and 0.5 -> one match, score 0.9 */ }
#[test] fn threshold_is_inclusive()                { /* face = u(0), query = u(0), threshold 1.0 -> matched */ }
#[test] fn sorted_by_score_then_photo_id()         {}
#[test] fn expansion_finds_another_angle() {
    let s = u(0);
    let a = mix(0.8, &u(0), 0.6, &u(1));       // cos(s, a) = 0.80  -> used for expansion
    let b = mix(0.3, &u(0), 0.954, &u(1));     // cos(s, b) = 0.30  -> missed by the plain search
    let idx = EventIndex::from_faces([(1, 10, a), (2, 20, b)]);
    assert_eq!(ids(&idx.search(&s, 0.40)), [10]);
    assert_eq!(ids(&idx.search_expanded(&s, 0.40)), [10, 20]);   // cos(expanded, b) ≈ 0.586
}
#[test] fn expansion_ignores_faces_below_0_55()    { /* only face has cos 0.50 -> expand_query(s) == s */ }
#[test] fn expansion_uses_at_most_five_faces()     { /* 8 faces at distinct cos 0.90..0.97: expanded == normalize(s + the 5 highest) */ }
#[test] fn expanded_never_loses_plain_matches()    {}
#[test] fn remove_photos_drops_all_their_faces()   {}
#[test] fn empty_index_returns_nothing()           {}
#[test] fn registry_insert_get_remove()            { /* insert twice returns the first Arc (ptr_eq) */ }
#[test] #[ignore = "run with --release"] fn sixty_thousand_faces_under_50_ms() { /* random unit vectors; search_expanded < 50 ms */ }
```

- [ ] **Step 2: Run** `cargo test -p pf-search` — Expected: FAIL.
- [ ] **Step 3: Implement.** Plain dot-product loop over the flat buffer (inputs are already normalized).
- [ ] **Step 4: Run** `cargo test -p pf-search` then `cargo test -p pf-search --release -- --ignored` — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(search): cosine index with query expansion"`

---

### Task 8: `pf-tunnel` — cloudflared quick tunnel manager

**Files:**
- Create: `crates/pf-tunnel/src/{lib,manager,locate}.rs`, `crates/pf-tunnel/src/bin/fake-cloudflared.rs`
- Test: `crates/pf-tunnel/tests/tunnel.rs`

**Interfaces:**
- Consumes: `pf_core::{fetch::download_verified, models::RemoteFile, Error, Result}`.
- Produces:

```rust
#[derive(Clone, Debug, PartialEq)] pub enum TunnelState { Stopped, Downloading, Starting, Running { url: String }, Error { message: String } }
pub struct TunnelManager;
impl TunnelManager {
    pub fn new(bin_dir: PathBuf) -> Arc<Self>;                                     // real cloudflared
    pub fn with_command(program: PathBuf, extra_args: Vec<String>) -> Arc<Self>;   // tests
    #[cfg(feature = "testing")] pub fn fake(url: &str) -> Arc<Self>;               // start() goes straight to Running { url }, no process
    pub async fn start(&self, local_port: u16) -> Result<()>;                      // returns once Running or Error; no-op if already Running
    pub async fn stop(&self);
    pub fn state(&self) -> TunnelState;
}
pub fn parse_quick_tunnel_url(line: &str) -> Option<String>;
pub fn locate_cloudflared(bin_dir: &Path) -> Option<PathBuf>;                      // PATH first, then bin_dir
pub fn cloudflared_download() -> RemoteFile;   // https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe (Windows) or .../cloudflared-linux-amd64 (Linux); no hash
```

Command line: `cloudflared tunnel --no-autoupdate --url http://127.0.0.1:<local_port>`. The URL arrives on stderr.

- [ ] **Step 1: Write `fake-cloudflared`** — a small binary: env `FAKE_MODE=ok` (default) prints `INF |  https://quiet-river-demo.trycloudflare.com  |` to stderr after 100 ms and sleeps forever; `exit` prints `ERR failed to request quick Tunnel` and exits 1; `die_later` prints the URL then exits after 300 ms; `silent` prints nothing and sleeps forever.

- [ ] **Step 2: Write the failing tests** (`env!("CARGO_BIN_EXE_fake-cloudflared")`)

```rust
#[test] fn parses_banner_url() {
    assert_eq!(parse_quick_tunnel_url("2026-12-06T10:00:00Z INF |  https://quiet-river-demo.trycloudflare.com   |").as_deref(),
               Some("https://quiet-river-demo.trycloudflare.com"));
}
#[test] fn ignores_api_host_and_other_lines() {
    assert_eq!(parse_quick_tunnel_url("ERR ... https://api.trycloudflare.com/tunnel: timeout"), None);
    assert_eq!(parse_quick_tunnel_url("INF Requesting new quick Tunnel on trycloudflare.com..."), None);
}
#[tokio::test] async fn start_reaches_running_with_url()   { /* state == Running { url: "https://quiet-river-demo.trycloudflare.com" } */ }
#[tokio::test] async fn start_twice_is_noop()              {}
#[tokio::test] async fn stop_kills_child_and_resets()      { /* state == Stopped; the child process has exited */ }
#[tokio::test] async fn early_exit_is_error_state()        { /* FAKE_MODE=exit -> start() Err, state Error { message contains "failed to request" } */ }
#[tokio::test] async fn unexpected_death_becomes_error()   { /* FAKE_MODE=die_later -> within 2 s state is Error */ }
#[tokio::test] async fn start_times_out_without_url()      { /* FAKE_MODE=silent, start timeout injected as 500 ms -> Error "timed out"; production timeout is 30 s */ }
#[tokio::test] async fn drop_kills_child()                 {}
#[tokio::test] #[ignore = "needs internet"] async fn real_tunnel_serves_local_port() {
    /* bind a TcpListener answering "pf-ok"; TunnelManager::new(tempdir); start(port); GET <url> with retries up to 60 s -> body "pf-ok" */
}
```

- [ ] **Step 3: Run** `cargo test -p pf-tunnel` — Expected: FAIL.
- [ ] **Step 4: Implement.** `tokio::process::Command` with `kill_on_drop(true)`, on Windows `creation_flags(CREATE_NO_WINDOW)`; a reader task scans stderr lines with `parse_quick_tunnel_url`; a waiter task flips `Running` → `Error` if the child exits. When `locate_cloudflared` finds nothing, set `Downloading`, fetch `cloudflared_download()` into `bin_dir` on a blocking thread, mark it executable on Unix.
- [ ] **Step 5: Run** `cargo test -p pf-tunnel` and `cargo test -p pf-tunnel -- --ignored real_tunnel` — Expected: PASS.
- [ ] **Step 6: Commit** — `git commit -am "feat(tunnel): cloudflared quick tunnel manager"`

---

### Task 9: `pf-services` — small runtime services

**Files:**
- Create: `crates/pf-services/src/{lib,rate_limit,presence,bandwidth,job_queue,device,slug}.rs`
- Test: unit tests inside each module

**Interfaces:**
- Consumes: `pf_core::{types::*, api::{GuestPage, LiveGuest}, config::LIVE_WINDOW_SECS}`.
- Produces (all `Send + Sync`; constructed with `new() -> Arc<Self>` unless shown):

```rust
impl RateLimiter {   // sliding window per key
    pub fn hit(&self, key: &str, limit: u32, window: Duration, now: Instant) -> Result<(), u32>;   // counts this call; Err(retry_after_secs) once over limit
    pub fn blocked(&self, key: &str, limit: u32, window: Duration, now: Instant) -> Option<u32>;   // does not count
}
impl Presence {
    pub fn beat(&self, guest: LiveGuest, now: Instant);            // upsert by guest_id
    pub fn active(&self, now: Instant) -> Vec<LiveGuest>;          // seen within 45 s, most recent first; prunes the rest
    pub fn remove(&self, guest_id: GuestId);
    pub fn remove_event(&self, event_id: EventId);
}
impl BandwidthMeter { pub fn add(&self, bytes: u64, now: Instant); pub fn bps(&self, now: Instant) -> u64;   // bytes/sec averaged over the last 5 s
                      pub fn total(&self) -> u64; }                                                           // all bytes since start
#[derive(Clone, Debug, PartialEq)] pub enum JobStatus<T> { Queued { position: u32 }, Running, Done(T) }   // position is 1-based
#[derive(Debug)] pub struct QueueFull;
impl<T: Clone + Send + 'static> JobQueue<T> {
    pub fn new(workers: usize, capacity: usize) -> Arc<Self>;          // capacity = max queued (not counting running)
    pub fn submit(&self, job: Box<dyn FnOnce() -> T + Send>) -> Result<String, QueueFull>;   // 32-hex-char ticket; jobs run on spawn_blocking, FIFO
    pub fn status(&self, ticket: &str) -> Option<JobStatus<T>>;        // Done results are kept 10 minutes
    pub fn pending(&self) -> usize;                                    // queued + running
}
pub fn device_label(user_agent: &str) -> String;
pub fn slugify(name: &str) -> String;
```

- [ ] **Step 1: Write the failing tests**

```rust
// rate_limit
#[test] fn allows_up_to_limit_then_blocks_with_retry_after() { /* limit 3 / 60 s: hits 1-3 Ok, 4th Err(r) with 0 < r <= 60 */ }
#[test] fn window_slides()            { /* after 61 s, hit is Ok again */ }
#[test] fn blocked_does_not_count()   { /* 100 calls to blocked() then 3 hits all Ok */ }
#[test] fn keys_are_independent()     {}
// presence
#[test] fn active_within_45_s_only()  { /* beat at t0; active(t0+44s).len()==1; active(t0+46s).is_empty() */ }
#[test] fn beat_updates_page()        {}
#[test] fn remove_event_drops_its_guests() {}
// bandwidth
#[test] fn bps_averages_last_five_seconds() { /* add 5_000 at t0 -> bps(t0+1s) == 1_000; bps(t0+6s) == 0 */ }
// job_queue
#[tokio::test] async fn runs_jobs_and_returns_results()   { /* submit(|| 7) -> eventually Done(7) */ }
#[tokio::test] async fn reports_fifo_positions()          { /* workers 1; job A blocks on a channel; B, C queued -> status(B)==Queued{position:1}, status(C)==Queued{position:2}; release A -> B Running */ }
#[tokio::test] async fn full_queue_is_rejected()          { /* capacity 2, workers 1, A blocked: A, B, C accepted, D -> Err(QueueFull) */ }
#[tokio::test] async fn unknown_ticket_is_none()          {}
#[tokio::test] async fn panicking_job_does_not_kill_worker() { /* job panics; a later job still completes; panicked ticket -> None */ }
// device
#[test] fn labels() {
    assert_eq!(device_label("Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1"), "iPhone · Safari");
    assert_eq!(device_label("Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"), "Android · Chrome");
    assert_eq!(device_label("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0"), "Windows · Edge");
    assert_eq!(device_label("Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:133.0) Gecko/20100101 Firefox/133.0"), "Mac · Firefox");
    assert_eq!(device_label(""), "Unknown");
}
// slug
#[test] fn slugs() {
    assert_eq!(slugify("Asha & Rohan's Engagement!"), "asha-rohans-engagement");
    assert_eq!(slugify("  Sangeet   Night 2026 "), "sangeet-night-2026");
    assert_eq!(slugify("शादी"), "event");
}
```

- [ ] **Step 2: Run** `cargo test -p pf-services` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p pf-services` — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(services): rate limiter, presence, bandwidth, job queue"`

---

### Task 10: Guest web app

**Files:**
- Create: `web/guest/src/{app.tsx,api.ts,mock.ts,styles.css}`, `web/guest/src/screens/{Landing,Selfie,Gallery}.tsx`, `web/guest/src/components/{PhotoGrid,Viewer,SelectBar}.tsx`, `web/guest/src/lib/{slug,password,selfie,selection}.ts`
- Modify: `web/guest/src/main.tsx`, `web/guest/index.html`
- Test: `web/guest/src/lib/*.test.ts`, `web/guest/src/app.test.tsx`

**Interfaces:**
- Consumes: types from `@photofinder/shared`; the **Guest** HTTP table.
- Produces:

```ts
export interface GuestApi {
  event(): Promise<EventPublic>;
  enter(req: EnterRequest): Promise<GuestSessionInfo>;
  uploadSelfie(jpeg: Blob): Promise<SelfieTicket>;
  selfieStatus(ticket: string): Promise<SelfieStatus>;
  photos(q: { scope: Scope; offset: number; limit: number; adjust: number }): Promise<PhotoPage>;
  photoIds(scope: Scope, adjust: number): Promise<PhotoIds>;
  heartbeat(page: GuestPage): Promise<void>;
  thumbUrl(id: number): string; previewUrl(id: number): string; downloadUrl(id: number): string;
  zipUrl(): string; coverUrl(): string;
}
export class ApiError extends Error { status: number; code: string; retryAfterSecs?: number }
export function httpGuestApi(slug: string): GuestApi;      // api.ts
export function mockGuestApi(overrides?: Partial<GuestApi>): GuestApi;   // mock.ts; used by tests and `npm run dev:mock`
```

- `data-testid` hooks that Tasks 20 and 21 rely on: `enter-name`, `enter-contact`, `enter-password`, `enter-submit`, `enter-error`, `selfie-file` (the `<input type="file" accept="image/*">`), `selfie-capture`, `selfie-status`, `tab-mine`, `tab-all`, `photo-tile` (with `data-photo-id`), `photo-count`, `show-more`, `show-fewer`, `retake`, `select-toggle`, `select-all`, `selected-count`, `download-selected`, `viewer`, `viewer-next`, `viewer-prev`, `viewer-download`, `viewer-close`.

**Fixed copy:**

| Where | Text |
|---|---|
| Landing | labels `Your name`, `Phone or email (optional)` (or `Phone or email` when required), `Event password`; button `View photos` |
| Errors | `wrong_password` → `That password isn't right.` · `rate_limited` → `Too many tries. Try again in {n} s.` · `event_locked` → `This event isn't accepting new guests.` · `event_closed` → `This event is closed.` · unknown slug → `This link doesn't match an event.` |
| Selfie | heading `Take a selfie to find your photos`; buttons `Take selfie`, `Upload a photo instead`; status `Finding your photos…`, `You're #{n} in line`; `no_face` → `We couldn't find a face. Try again in good light.` · `bad_image` → `That file isn't a photo we can read.` · `not_ready` → `The gallery is still starting up. Try again in a minute.` |
| Gallery | tabs `Your photos`, `All photos`; `Not you? Retake selfie`; `Show more`, `Show fewer`; `Select`, `Select all`, `Download selected ({n})`, `Cancel`; empty state `No photos of you yet. Try "Show more", or check back later if photos are still being added.` |

**Behaviour the tests do not fully pin:**
- Slug comes from `location.pathname` (`/e/<slug>/`); in `dev:mock` it falls back to `?slug=` or `demo`.
- Landing shows the event name and, when `has_cover`, the image at `coverUrl()` above the form.
- Selfie: try `getUserMedia({ video: { facingMode: 'user' }, audio: false })` and show a mirrored live preview with `Take selfie`. The upload control is always visible. If the camera is unavailable or denied, show only the upload control. Every selfie (camera or file) is drawn to a canvas, scaled to fit 1280 px, and sent as JPEG quality 0.9.
- Poll the ticket every 1 s. Heartbeat every 15 s with the current page.
- Grid: square tiles, `object-fit: cover`, `loading="lazy"`, 3 columns below 600 px, 5 from 600 px, 8 from 1100 px. Pages of 60, next page loaded by an `IntersectionObserver` sentinel.
- Viewer: preview image, swipe left/right (50 px threshold), arrow keys, Escape; preloads the next preview.
- `Download selected` submits a hidden `<form method="post" action={zipUrl()}>` with one field `ids` (comma-separated) so the browser streams the zip itself.
- `adjust` (−2..2) is kept in `localStorage` per slug. `Show more` raises it; the buttons disable at the bounds.
- Any `401` from a session route returns the app to the landing screen.

- [ ] **Step 1: Write the failing tests**

```ts
// lib
expect(slugFromPath('/e/asha-rohan/')).toBe('asha-rohan'); expect(slugFromPath('/e/x')).toBe('x'); expect(slugFromPath('/')).toBeNull();
expect(passwordFromHash('#pw=rose%20garden')).toBe('rose garden'); expect(passwordFromHash('')).toBeNull();
expect(fitWithin(4000, 3000, 1280)).toEqual({ w: 1280, h: 960 }); expect(fitWithin(800, 600, 1280)).toEqual({ w: 800, h: 600 });
// selection: toggle(1) toggle(2) toggle(1) -> ids [2]; selectAll([1,2,3]) -> count 3; clear() -> count 0

// app.test.tsx (render <App api={mockGuestApi({...})} />)
it('shows the event name and blocks submit without a name')            // enter not called; name field marked invalid
it('shows the cover image only when has_cover')
it('requires contact only when the event requires it')
it('prefills the password from #pw=')
it('shows "That password isn\'t right." on wrong_password')
it('shows the retry seconds on rate_limited')                          // "Too many tries. Try again in 42 s."
it('goes landing -> selfie -> queue position -> gallery')              // selfieStatus mock yields queued(2), processing, done(3) -> "You're #2 in line" then 3 photo-tile
it('shows the no-face message and stays on the selfie screen')
it('resumes straight into the gallery when session.has_selfie')
it('asks for a selfie again when session exists but has_selfie is false')   // server restarted
it('hides the All photos tab when allow_all_photos is false')
it('hides Select and download controls when download_mode is none')
it('Show more re-fetches with adjust+1 and disables at +2')
it('Select all uses photoIds and Download selected posts ids')         // form action == zipUrl(), input[name=ids].value == "1,2,3"
it('returns to landing on a 401 from photos')
it('loads the next page when the sentinel intersects')                 // photos called with offset 60
```

- [ ] **Step 2: Run** `npm --prefix web/guest test` — Expected: FAIL.
- [ ] **Step 3: Implement** the app against `GuestApi`. `main.tsx` picks `mockGuestApi()` when `import.meta.env.VITE_MOCK` is set, else `httpGuestApi(slug)`. The mock serves 150 placeholder photos (inline SVG data URLs) so the layout can be checked without a server.
- [ ] **Step 4: Run** `npm --prefix web/guest test` and `npm --prefix web/guest run build` — Expected: PASS; total gzipped JS in `web/guest/dist/assets` under 40 KB.
- [ ] **Step 5: Look at it.** `npm --prefix web/guest run dev:mock`, open the printed URL in a 390 px wide viewport, walk landing → selfie (upload) → gallery → viewer → select. Fix anything that overflows, jumps, or is hard to tap (targets at least 44 px).
- [ ] **Step 6: Commit** — `git commit -am "feat(guest-ui): mobile guest gallery"`

---

### Task 11: Admin dashboard web app

**Files:**
- Create: `web/admin/src/{app.tsx,api.ts,mock.ts,router.ts,styles.css}`, `web/admin/src/screens/{Auth,Events,EventDetail,Live,Log,Settings}.tsx`, `web/admin/src/components/{IndexPanel,SharePanel,EventSettings,GuestsTable,CoverPicker,QrCode,ModelsBanner}.tsx`, `web/admin/src/lib/{invite,format}.ts`
- Modify: `web/admin/src/main.tsx`, `web/admin/index.html`
- Test: `web/admin/src/lib/*.test.ts`, `web/admin/src/app.test.tsx`

**Interfaces:**
- Consumes: types from `@photofinder/shared`; the **Admin** HTTP table.
- Produces: `interface AdminApi` with one method per row of the Admin table (`state`, `setup`, `login`, `logout`, `events`, `createEvent`, `event`, `patchEvent`, `deleteEvent`, `indexStatus`, `indexCommand`, `indexErrors`, `eventPhotos`, `eventPhotoThumbUrl`, `tunnel`, `tunnelCommand`, `tunnelAck`, `live`, `guests`, `revokeGuest`, `log`, `logCsvUrl`, `settings`, `patchSettings`, `changePassword`, `models`); `httpAdminApi()`; `mockAdminApi(overrides?)`.
- `data-testid` hooks that Tasks 20 and 21 rely on: `auth-password`, `auth-confirm`, `auth-submit`, `auth-error`, `nav-events`, `nav-live`, `nav-log`, `nav-settings`, `models-banner`, `event-create-name`, `event-create-folder`, `event-create-password`, `event-create-submit`, `event-create-error`, `event-card` (with `data-event-id`), `tab-indexing`, `tab-sharing`, `tab-settings`, `tab-guests`, `index-start`, `index-pause`, `index-status`, `index-errors`, `tunnel-start`, `tunnel-stop`, `share-link`, `share-copy-link`, `share-password`, `share-qr`, `share-copy-invite`, `link-changed-notice`, `setting-threshold`, `setting-allow-all`, `setting-download-mode`, `setting-require-contact`, `setting-status`, `event-password-change`, `event-delete`, `guest-row`, `guest-revoke`, `live-row`, `bandwidth`, `log-row`, `log-filter-event`, `log-filter-guest`, `log-export`.

**Screens** (hash routes): `#/events` (list + create form), `#/events/:id` (tabs Indexing · Sharing · Settings · Guests), `#/live`, `#/log`, `#/settings`. Before login only the Auth screen shows (setup form when `needs_setup`).

**Fixed copy and rules:**
- Auth: `Set an admin password` (setup, with confirm field) / `Admin password` (login); wrong password → `That password isn't right.`
- Create event: the folder is a text field labelled `Photo folder on this computer`; `folder_not_found` → `That folder doesn't exist on this computer.`
- Index button label: `Start indexing` (idle, 0 photos) · `Resume` (paused) · `Rescan folder` (idle or done with photos). `Pause` shows only while scanning or running. Status line while running: `{done} / {total} photos · {faces} faces · {eta} left`; when done: `Done · {total} photos · {faces} faces`; errors: `{n} files couldn't be read` linking to the list. Disabled with `Face models are still loading` until `ModelsStatus.state` is `ready`.
- Sharing: `Start public link` / `Stop public link`. Link shown = `guestLink(url, slug)`. Field `Include password in QR and invite (type it here)`. Notice when `url_changed`: `Your public link changed since you last shared it. Re-share the new link.` Copying the link or the invite calls `tunnelAck()`.
- Strictness slider: 0.25–0.60, step 0.01, ends labelled `Looser (more photos)` and `Stricter (fewer wrong matches)`.
- Cover photo (Settings tab, `data-testid="cover-picker"`): a paged grid of the event's thumbnails from `eventPhotos`; clicking one patches `cover_photo_id`; `Remove cover` patches it to `null`.
- Change password dialog: `Everyone will need the new password.` Delete dialog: `This removes the index and guest history. Your original photos are not touched.`
- Global settings: port, detector model, indexing threads, DirectML, expose admin through the public link, change admin password; data folder read-only. After changing port, detector, threads or DirectML show `Restart PhotoFinder to apply.`
- Models banner: `Downloading face models… {done} / {total} MB`, then `Loading face models…`, hidden when ready; on error show the message.
- Polling: index status 1 s while scanning/running else 5 s; tunnel 2 s while downloading/starting; live 5 s; models 1 s until ready.

```ts
// lib/invite.ts
export function guestLink(tunnelUrl: string, slug: string, password?: string): string;
export function inviteMessage(eventName: string, link: string, password?: string): string;
// lib/format.ts
export function formatRate(bytesPerSec: number): string; export function formatEta(secs: number): string; export function formatTime(unixSecs: number): string;
```

- [ ] **Step 1: Write the failing tests**

```ts
expect(guestLink('https://a-b.trycloudflare.com', 'asha-rohan')).toBe('https://a-b.trycloudflare.com/e/asha-rohan/');
expect(guestLink('https://a-b.trycloudflare.com', 'asha-rohan', 'rose garden')).toBe('https://a-b.trycloudflare.com/e/asha-rohan/#pw=rose%20garden');
expect(inviteMessage('Asha & Rohan', 'https://x/e/a/')).toBe("Photos from Asha & Rohan are ready. Open https://x/e/a/, take a selfie, and you'll see every photo you're in.");
expect(inviteMessage('Asha & Rohan', 'https://x/e/a/', 'rose')).toBe("Photos from Asha & Rohan are ready. Open https://x/e/a/ and enter the password rose. Take a selfie, and you'll see every photo you're in.");
expect(formatRate(1_500_000)).toBe('1.5 MB/s'); expect(formatRate(900)).toBe('0.9 KB/s'); expect(formatEta(125)).toBe('2 min 5 s'); expect(formatEta(40)).toBe('40 s');

// app.test.tsx with mockAdminApi
it('shows setup when needs_setup and refuses mismatched passwords')
it('shows login error on wrong_password')
it('creates an event and shows it in the list')
it('shows the folder_not_found message')
it('labels the index button by state')                         // idle/0 -> Start indexing; paused -> Resume; done -> Rescan folder
it('renders running progress "120 / 300 photos · 512 faces · 2 min 5 s left"')
it('disables indexing until models are ready and shows download progress')
it('lists index errors')
it('shows the share link, QR and link-changed notice')         // share-link text == guestLink(url, slug)
it('adds #pw= to the QR link when a password is typed')
it('acks the tunnel when the link is copied')
it('patches event settings')                                   // threshold -> {match_threshold: 0.35}; download mode -> {download_mode: "previews"}; status -> {status: "locked"}
it('sets and clears the cover photo')                          // {cover_photo_id: 7} then {cover_photo_id: null}
it('confirms before changing the password and before deleting')
it('revokes a guest and marks the row')
it('shows live guests and bandwidth')
it('filters the log and points Export at log.csv with the same filters')
it('shows the restart note after changing port')
```

- [ ] **Step 2: Run** `npm --prefix web/admin test` — Expected: FAIL.
- [ ] **Step 3: Implement** against `AdminApi`; `VITE_MOCK` switches to `mockAdminApi()`. QR via `qrcode-generator` rendered as inline SVG.
- [ ] **Step 4: Run** `npm --prefix web/admin test` and `npm --prefix web/admin run build` — Expected: PASS.
- [ ] **Step 5: Look at it.** `npm --prefix web/admin run dev:mock` at 1280 px wide; walk every screen and tab.
- [ ] **Step 6: Commit** — `git commit -am "feat(admin-ui): owner dashboard"`

---

# Wave 2 — one short sequential task, then three parallel

### Task 12: Indexer API skeleton (on `main`, before the Wave 2 branches are cut)

**Files:**
- Modify: `crates/pf-indexer/src/lib.rs`

**Interfaces:**
- Consumes: `pf_store::{Store, PhotoFile, IndexErrorRow}`, `pf_search::{SearchRegistry, EventIndex}`, `pf_core::{AnalyzerSlot, gate::InferenceGate, api::IndexStatus}`.
- Produces (final signatures; Task 13 fills the bodies, Task 15 compiles against them):

```rust
pub struct IndexerDeps { pub store: Store, pub analyzer: AnalyzerSlot, pub registry: Arc<SearchRegistry>,
    pub gate: Arc<InferenceGate>, pub cache_dir: PathBuf, pub threads: usize }
pub struct IndexManager;
impl IndexManager {
    pub fn new(deps: IndexerDeps) -> Arc<Self>;
    pub fn start(self: &Arc<Self>, event: EventId) -> Result<()>;  // background scan + index; no-op if already running;
                                                                   // Err(Invalid("models_not_ready")) if the slot is empty; Err(NotFound) for an unknown event
    pub fn pause(&self, event: EventId);                           // workers finish their current photo, then stop
    pub fn status(&self, event: EventId) -> IndexStatus;
    pub async fn forget(&self, event: EventId);                    // stop and wait; call before deleting an event
}
pub struct FileEntry { pub rel_path: String, pub file_size: u64, pub mtime_ms: i64 }
pub struct ScanDiff { pub new: Vec<FileEntry>, pub changed: Vec<(PhotoId, FileEntry)>, pub missing: Vec<PhotoId>, pub skipped_known_errors: u32, pub total_files: u32 }
pub fn scan_diff(dir: &Path, known: &[PhotoFile], known_errors: &[IndexErrorRow]) -> Result<ScanDiff>;
pub fn ensure_index_loaded(store: &Store, registry: &SearchRegistry, event: EventId) -> Result<Arc<parking_lot::RwLock<EventIndex>>>;  // registry.get or load_faces + insert
pub fn cache_paths(cache_dir: &Path, event: EventId, photo: PhotoId) -> (PathBuf, PathBuf);  // (<cache>/<event>/thumb/<photo>.jpg, <cache>/<event>/preview/<photo>.jpg)
```

- [ ] **Step 1:** Write the signatures. Real bodies for `new`, `ensure_index_loaded`, `cache_paths`. `status` returns `Idle` with `total = done =` the event's photo count. `start` returns `Err(Error::Invalid("not_implemented".into()))`. `pause`/`forget` do nothing. `scan_diff` is `todo!()`.
- [ ] **Step 2:** Add tests `cache_paths_layout` and `ensure_index_loaded_reads_db_once` (second call returns the same `Arc`). Run `cargo test -p pf-indexer` — Expected: PASS.
- [ ] **Step 3: Commit** — `git commit -am "feat(indexer): public API skeleton"`

---

### Task 13: `pf-indexer` — scan, index, pause, resume

**Files:**
- Modify: `crates/pf-indexer/src/lib.rs`; Create: `crates/pf-indexer/src/{scan,manager,worker,progress}.rs`
- Test: `crates/pf-indexer/tests/indexer.rs`

**Interfaces:**
- Consumes: Task 12 signatures; `pf_imaging::{is_supported, load_oriented, make_derivatives}`; `pf_store::Store`; `pf_core::{fake::FakeAnalyzer, testing::write_color_png, types::AnalyzeOpts}`.
- Produces: working bodies for everything in Task 12.

**Rules:**
- Scan recursively with `walkdir`; skip hidden files and anything `is_supported` rejects. `rel_path` uses forward slashes.
- A file is *known* if `(rel_path, file_size, mtime_ms)` matches a photo row; *changed* if the path matches but size or mtime differs; a file matching an `index_errors` row on all three is skipped.
- **Guards:** if the folder does not exist or cannot be read → state `Error`, message `Photo folder not found: <path>`, nothing deleted. If the folder has zero supported files while the event has photos → state `Error`, message `Photo folder is empty; index kept`, nothing deleted.
- Order of work: delete *missing* and *changed* photos (rows, cache files, registry entries) → process *new* + *changed* files on `threads` workers.
- Per photo: `load_oriented` → `make_derivatives` → `gate.wait_idle().await` → `analyzer.analyze(&img, &AnalyzeOpts::INDEX)` → `store.insert_photo` → write thumb + preview to `cache_paths` → push faces into the registry index. Any failure → `record_index_error` (and delete the row if it was inserted), then continue.
- `IndexStatus`: `total` = supported files in the folder; `done` = files accounted for (already indexed + processed this run, including failures); `faces` and `errors` from the database; `photos_per_sec` over the last 30 s; `eta_secs` = remaining ÷ rate. States: `Scanning` → `Running` → `Done`; `Paused` after `pause`; `Idle` before any run in this process.

- [ ] **Step 1: Write the failing tests** (in-memory store, temp folders, `FakeAnalyzer` or the wrappers `CountingAnalyzer` / `SlowAnalyzer(ms)` defined in the test file; `wait_done(mgr, id)` polls `status` up to 10 s)

```rust
#[tokio::test] async fn indexes_recursively_and_writes_derivatives() {
    // a.png (RED|RED), sub/b.png (RED|GREEN), sub/deep/c.png (BLACK|BLACK), notes.txt, d.heic
    // -> Done; total 3, done 3; photos 3; faces 3; thumb + preview exist for each; registry index len 3
}
#[tokio::test] async fn rescan_processes_only_new_and_changed() { /* 2nd start: 0 analyze calls; add e.png + rewrite a.png with new mtime: 2 calls; a.png has a new PhotoId and the old id is gone from store, cache and registry */ }
#[tokio::test] async fn removed_file_is_dropped_on_rescan()     { /* photo row, cache files and registry faces gone */ }
#[tokio::test] async fn missing_folder_does_not_wipe_index()    { /* rename folder away; start -> state Error, message starts "Photo folder not found"; photo count unchanged */ }
#[tokio::test] async fn empty_folder_does_not_wipe_index()      { /* delete all files; start -> Error "Photo folder is empty; index kept"; photo count unchanged */ }
#[tokio::test] async fn corrupt_file_recorded_and_skipped()     { /* truncated bad.jpg + zero-byte z.png + 2 good -> Done, errors 2, photos 2; rescan: load not retried (errors still 2, CountingAnalyzer calls 0); fix bad.jpg -> rescan indexes it and errors == 1 */ }
#[tokio::test] async fn unicode_and_spaces_in_paths()           { /* "फोटो/IMG 001.png" -> indexed; rel_path == "फोटो/IMG 001.png" */ }
#[tokio::test] async fn pause_then_resume_completes()           { /* SlowAnalyzer(50), 20 photos, threads 1: pause after done >= 1 -> Paused, done < 20 and stable for 300 ms; start -> Done, photos 20 */ }
#[tokio::test] async fn yields_while_selfies_are_pending()      { /* hold gate.selfie_guard(); start; after 300 ms analyze calls == 0; drop guard -> Done */ }
#[tokio::test] async fn searchable_while_indexing()             { /* SlowAnalyzer(50), 10 photos: before Done, registry index len > 0 */ }
#[tokio::test] async fn start_without_models_is_models_not_ready() { /* empty AnalyzerSlot -> Err(Invalid("models_not_ready")) */ }
#[tokio::test] async fn start_is_idempotent_while_running()     { /* two starts -> each photo analyzed once */ }
#[tokio::test] async fn forget_stops_workers()                  { /* after forget().await no further analyze calls */ }
#[test] fn scan_diff_classifies() { /* known unchanged ignored; size change -> changed; absent -> missing; unseen -> new; matching known error -> skipped_known_errors 1 */ }
```

- [ ] **Step 2: Run** `cargo test -p pf-indexer` — Expected: FAIL.
- [ ] **Step 3: Implement** per the rules above. CPU work (`load_oriented`, `make_derivatives`, `analyze`) runs on `spawn_blocking`.
- [ ] **Step 4: Run** `cargo test -p pf-indexer` — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(indexer): resumable incremental indexing"`

---

### Task 14: `pf-eval` — threshold and speed evaluation harness

**Files:**
- Create: `crates/pf-eval/src/{lib,labels,folder,lfw,speed,report}.rs`
- Test: `crates/pf-eval/tests/{metrics,real}.rs`

**Interfaces:**
- Consumes: `pf_core::traits::FaceAnalyzer`, `pf_inference::{FaceEngine, EngineConfig, Provider, Timing}`, `pf_imaging::load_oriented`, `pf_search::EventIndex`, the `labels.json` format from Task 3.
- Produces:

```rust
#[derive(clap::ValueEnum, Clone, Copy)] pub enum ProviderArg { Cpu, Directml, Both }
#[derive(clap::Subcommand)] pub enum EvalCmd {
    /// Recall and false matches on your own labelled photos, plus speed
    Folder { #[arg(long)] photos: PathBuf, #[arg(long)] labels: PathBuf,
             #[arg(long, default_value = "0.20:0.60:0.02")] thresholds: String,
             #[arg(long, value_enum, default_value = "both")] provider: ProviderArg, #[arg(long)] out: Option<PathBuf> },
    /// Verification accuracy on LFW pairs (sanity check and default threshold)
    Lfw    { #[arg(long)] lfw_dir: PathBuf, #[arg(long)] pairs: PathBuf, #[arg(long)] limit: Option<usize>,
             #[arg(long, value_enum, default_value = "cpu")] provider: ProviderArg, #[arg(long)] out: Option<PathBuf> },
}
pub fn main(cmd: EvalCmd, models_dir: &Path) -> pf_core::Result<()>;   // prints tables; writes JSON to --out
pub fn parse_thresholds(spec: &str) -> pf_core::Result<Vec<f32>>;     // "a:b:step" (inclusive) or "x,y,z"
pub struct ThresholdRow { pub threshold: f32, pub recall: f32, pub recall_expanded: f32, pub false_matches: f32, pub false_matches_expanded: f32 }
pub struct FolderReport { pub photos: usize, pub faces: usize, pub people: usize, pub no_face_selfies: Vec<String>, pub rows: Vec<ThresholdRow> }
pub fn run_folder(analyzer: &dyn FaceAnalyzer, photos: &Path, labels: &Path, thresholds: &[f32]) -> pf_core::Result<FolderReport>;
pub struct LfwRow { pub threshold: f32, pub tar: f32, pub far: f32, pub accuracy: f32 }
pub struct LfwReport { pub pairs: usize, pub skipped: usize, pub best_threshold: f32, pub best_accuracy: f32, pub rows: Vec<LfwRow> }
pub fn run_lfw(analyzer: &dyn FaceAnalyzer, lfw_dir: &Path, pairs: &Path, limit: Option<usize>) -> pf_core::Result<LfwReport>;
pub fn score_pairs(same: &[f32], different: &[f32], thresholds: &[f32]) -> LfwReport;
pub struct SpeedReport { pub provider: String, pub photos: usize, pub faces: usize, pub decode_ms: f32, pub detect_ms: f32, pub embed_ms_per_face: f32, pub photos_per_sec: f32 }
pub fn run_speed(engine: &FaceEngine, photos: &Path, limit: usize) -> pf_core::Result<SpeedReport>;
```

**Definitions:** index every supported file under `photos` with `AnalyzeOpts::INDEX`; each person's selfie is analysed with `AnalyzeOpts::SELFIE`, largest face. Per person and threshold: `recall = |returned ∩ labelled| / |labelled|`, `false matches = |returned − labelled|`. Report the mean over people, for plain search and for `search_expanded`. People whose selfie has no face are listed in `no_face_selfies` and left out of the means. A labelled photo that is not on disk is an error naming the file. LFW: a pair is skipped if either image has no face; `accuracy = (TP + TN) / pairs`; on ties the **lowest** threshold wins (prefer recall). Speed: single-threaded pipeline over up to `limit` photos; `provider both` runs CPU then DirectML and prints both rows.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn thresholds_range() { let t = parse_thresholds("0.20:0.60:0.02").unwrap(); assert_eq!(t.len(), 21); assert!((t[0] - 0.20).abs() < 1e-6 && (t[20] - 0.60).abs() < 1e-6); }
#[test] fn thresholds_list()  { assert_eq!(parse_thresholds("0.3,0.4").unwrap(), vec![0.3, 0.4]); }
#[test] fn thresholds_garbage_is_err() { assert!(parse_thresholds("abc").is_err()); }
#[test] fn folder_metrics_with_fake_analyzer() {
    // photos: r1, r2, r3 (RED|RED), rg (RED|GREEN), g1 (GREEN|GREEN), k (BLACK|BLACK)
    // labels: Red  = selfie RED,   photos [r1, r2, r3, rg, g1]  -> returned {r1,r2,r3,rg}: recall 0.8, false 0
    //         Green = selfie GREEN, photos [g1]                  -> returned {g1,rg}:      recall 1.0, false 1
    let row = &report.rows[0];                       // threshold 0.40
    assert!((row.recall - 0.9).abs() < 1e-6); assert!((row.false_matches - 0.5).abs() < 1e-6);
    assert_eq!((report.photos, report.faces, report.people), (6, 6, 2));
}
#[test] fn selfie_without_face_is_listed_not_fatal() { /* person with BLACK selfie -> no_face_selfies == ["Nobody"], people == 2 */ }
#[test] fn missing_labelled_photo_is_error()         { /* Err message contains "ghost.png" */ }
#[test] fn pairs_parser() {
    // "10\t300" header skipped; "Abel_Pacheco\t1\t4" -> (Abel_Pacheco/Abel_Pacheco_0001.jpg, Abel_Pacheco/Abel_Pacheco_0004.jpg, same)
    // "Abdel_Madi_Shabneh\t1\tDean_Barker\t1" -> (…_0001.jpg, Dean_Barker/Dean_Barker_0001.jpg, different)
}
#[test] fn score_pairs_math_and_tie_break() {
    let r = score_pairs(&[0.8, 0.6, 0.3], &[0.1, 0.2, 0.5], &parse_thresholds("0.20:0.60:0.02").unwrap());
    assert!((r.best_accuracy - 5.0 / 6.0).abs() < 1e-6); assert!((r.best_threshold - 0.22).abs() < 1e-6);
    let at_40 = r.rows.iter().find(|x| (x.threshold - 0.40).abs() < 1e-6).unwrap();
    assert!((at_40.tar - 2.0 / 3.0).abs() < 1e-6 && (at_40.far - 1.0 / 3.0).abs() < 1e-6);
}
// tests/real.rs — #[ignore = "needs assets"]
#[test] fn lfw_first_fold() { /* limit 600, CPU: best_accuracy >= 0.99, skipped <= 6 */ }
#[test] fn lfw_full()       { /* all 6000 pairs: best_accuracy >= 0.995 */ }
#[test] fn sample_event()   { /* assets/sample-event at threshold 0.40: recall_expanded >= 0.90, false_matches_expanded <= 2.0, no_face_selfies empty */ }
```

- [ ] **Step 2: Run** `cargo test -p pf-eval` — Expected: FAIL.
- [ ] **Step 3: Implement.** Cache embeddings per image path within a run (LFW reuses images across pairs).
- [ ] **Step 4: Run** `cargo test -p pf-eval`, then `cargo test -p pf-eval --release -- --ignored --skip lfw_full` — Expected: PASS. If an accuracy assertion fails, the fault is upstream in preprocessing (Task 6); report it, do not relax the number.
- [ ] **Step 5: Commit** — `git commit -am "feat(eval): threshold and speed harness"`

---

### Task 15: `pf-server` core and the `photofinder` binary

**Files:**
- Create: `crates/pf-server/src/{lib,state,config,router,auth,client,error,assets,counting,models_task,guest_mem,testing}.rs`, `crates/pf-server/src/guest/mod.rs`, `crates/pf-server/src/admin/mod.rs`, `crates/pf-server/tests-fixtures/dist/{index.html,assets/app.js}`
- Modify: `crates/photofinder/src/main.rs`
- Test: `#[cfg(test)]` modules next to each file

**Interfaces:**
- Consumes: everything from Wave 1 plus Task 12.
- Produces:

```rust
pub struct ServerConfig { pub data_dir: PathBuf, pub models_dir: PathBuf, pub bind: IpAddr, pub port: u16, pub public_port: u16,
    pub open_browser: bool, pub fake_analyzer: bool }
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Surface { Local, Public }      // available to handlers as Extension<Surface>
#[derive(Clone)] pub struct AppState { pub cfg: Arc<ServerConfig>, pub store: Store, pub analyzer: AnalyzerSlot,
    pub registry: Arc<SearchRegistry>, pub gate: Arc<InferenceGate>, pub indexer: Arc<IndexManager>, pub tunnel: Arc<TunnelManager>,
    pub limiter: Arc<RateLimiter>, pub presence: Arc<Presence>, pub meter: Arc<BandwidthMeter>,
    pub selfie_jobs: Arc<JobQueue<SelfieStatus>>, pub guest_mem: Arc<GuestMemory>, pub models: Arc<ModelsTracker>, pub cookie_key: Key }
impl GuestMemory {                       // process memory only
    pub fn set_selfie(&self, g: GuestId, embedding: Vec<f32>); pub fn selfie(&self, g: GuestId) -> Option<Arc<Vec<f32>>>;
    pub fn set_allowed(&self, g: GuestId, ids: HashSet<PhotoId>); pub fn allowed(&self, g: GuestId, photo: PhotoId) -> bool;
    pub fn forget(&self, g: GuestId);
}
impl ModelsTracker { pub fn status(&self) -> ModelsStatus; pub fn set_state(&self, s: ModelsState); pub fn set_file(&self, name: &str, done: u64, total: u64);
    pub fn set_provider(&self, p: &str); pub fn set_error(&self, message: String); }
// auth.rs
pub fn new_token() -> (String, [u8; 32]);                 // 32 random bytes, base64url; SHA-256 of the string
pub fn guest_cookie(slug: &str, token: String, https: bool) -> Cookie<'static>;   // pf_guest, Path=/e/<slug>, HttpOnly, SameSite=Lax, Secure iff https
pub fn admin_cookie(token: String, https: bool) -> Cookie<'static>;               // pf_admin, Path=/admin, HttpOnly, SameSite=Strict
pub async fn hash_password(pw: String) -> ApiResult<String>;                      // Argon2id defaults, on spawn_blocking
pub async fn verify_password(pw: String, hash: String) -> bool;
pub struct GuestSession { pub guest: GuestRow, pub event: EventRow }   // extractor: 401 unauthorized unless cookie is signed, belongs to the {slug} event,
                                                                       // not revoked, password_version current; 403 event_closed if closed
pub struct AdminSession;                                               // extractor: 401 unless a valid, unexpired admin session
pub struct ClientInfo { pub ip: String, pub country: Option<String>, pub user_agent: String, pub device: String, pub https: bool }  // extractor
// error.rs
pub struct ApiError; pub type ApiResult<T> = Result<T, ApiError>;
impl ApiError { pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self; pub fn retry_after(self, secs: u32) -> Self; }
impl From<pf_core::Error> for ApiError;   // NotFound -> 404 not_found; Invalid(code) -> 422 with that code; others -> 500 "internal"
pub async fn db<T: Send + 'static>(state: &AppState, f: impl FnOnce(&Store) -> pf_core::Result<T> + Send + 'static) -> ApiResult<T>;
pub fn now() -> i64;
// router.rs
pub fn build_router(state: AppState, surface: Surface) -> Router;
pub async fn run(cfg: ServerConfig) -> pf_core::Result<()>;
pub mod guest { pub fn router() -> Router<AppState> }    // empty here; Task 16 owns src/guest/**
pub mod admin { pub fn router() -> Router<AppState> }    // empty here; Task 17 owns src/admin/**
// testing.rs (#[cfg(test)])
pub struct TestApp { pub state: AppState, pub local: Router, pub public: Router, pub dir: tempfile::TempDir }
pub struct SeedPhoto { pub rel_path: &'static str, pub left: [u8; 3], pub right: [u8; 3] }
pub async fn test_app() -> TestApp;                      // in-memory store, FakeAnalyzer in the slot, TunnelManager::fake("https://fake-demo.trycloudflare.com"), admin password "admin-pw"
impl TestApp {
    pub async fn seed_event(&self, name: &str, password: &str, photos: &[SeedPhoto]) -> EventRow;   // writes 300x200 PNGs, inserts rows with FakeAnalyzer faces, writes thumb + preview
    pub async fn admin_cookie(&self) -> String;          // "pf_admin=<signed>"
    pub async fn guest_cookie(&self, slug: &str, name: &str) -> String;   // creates a guest row; "pf_guest=<signed>"
}
```

**Rules:**
- `build_router`: mounts `/e/{slug}/api` → `guest::router()`, `/admin/api` → `admin::router()`, and the static routes from the contract. On `Surface::Public`, every `/admin` path returns 404 unless setting `expose_admin` is `true` (read per request). Layers: compression, tracing, a byte-counting body wrapper on `/e/` responses feeding `state.meter`, a 12 MB request body limit.
- Client address: on `Public`, `Cf-Connecting-Ip`, else the first `X-Forwarded-For` entry, else the socket address; `country` from `Cf-Ipcountry` (ignore `XX` and `T1`); `https` from `X-Forwarded-Proto: https`. On `Local`, always the socket address, no country, `https` false.
- Assets: `rust-embed` over `web/guest/dist` and `web/admin/dist`. `index.html` → `Cache-Control: no-cache`; anything under `assets/` → `public, max-age=31536000, immutable`. Missing `index.html` (front end not built) → 503 with a plain-text hint to run `npm --prefix web run build`.
- `run`: create `data_dir`; open `photofinder.db`; load or create the `cookie_key` setting (64 random bytes, base64); read `port`, `detector_model`, `index_threads` (default `clamp(cores − 2, 1, 8)`), `use_directml` (default `true` on Windows) from settings, CLI values win; bind both listeners **before** anything else and fail with `Port {n} is already in use. Start with --port <other>.` if either is taken; spawn the models task; print `Admin:  http://localhost:{port}/admin/` and `Guests: http://localhost:{public_port}/e/<event>/`; open the admin URL in the browser when `open_browser`; shut down on Ctrl+C, stopping the tunnel.
- Models task: with `fake_analyzer`, put `FakeAnalyzer` in the slot and mark `Ready`. Otherwise `Missing` → `Downloading` (`ensure_models` with progress into `ModelsTracker`) → `Loading` (`FaceEngine::load`) → `Ready` with the provider name; any failure → `Error` with the message (the server keeps running).
- CLI (`clap`): `photofinder [--data-dir <dir>] [--models-dir <dir>] [--port <n>] [--bind <ip>] [--no-open]`, env `PHOTOFINDER_DATA_DIR`, `PHOTOFINDER_MODELS_DIR`, `PHOTOFINDER_PORT`, `PHOTOFINDER_BIND`. Defaults: data dir `data` next to the executable, models dir `<data>/models`, bind `127.0.0.1`. `--data-dir` and `--models-dir` are `global = true` so they also work after a subcommand (Task 19 adds `eval`). Hidden flag `--fake-analyzer` / `PHOTOFINDER_FAKE_ANALYZER=1`.

- [ ] **Step 1: Write the failing tests** (requests through `tower::ServiceExt::oneshot`)

```rust
#[tokio::test] async fn local_root_redirects_to_admin()        { /* 302 Location /admin/ */ }
#[tokio::test] async fn public_root_is_404()                   {}
#[tokio::test] async fn public_surface_hides_admin_by_default() { /* GET /admin/ and /admin/api/state on public -> 404; after set_setting("expose_admin","true") -> not 404 */ }
#[tokio::test] async fn guest_page_served_for_any_slug_with_no_cache() { /* GET /e/anything/ -> 200 text/html, Cache-Control no-cache; GET /e/anything -> 308 to /e/anything/ */ }
#[tokio::test] async fn hashed_assets_are_immutable()          { /* GET /_g/assets/app.js -> max-age=31536000, immutable */ }
#[tokio::test] async fn guest_session_accepts_valid_cookie()   {}
#[tokio::test] async fn guest_session_rejects_tampered_cookie() { /* flip one char -> 401 {"error":"unauthorized"} */ }
#[tokio::test] async fn guest_session_is_event_scoped()        { /* cookie minted for event A sent to /e/<B>/api/... -> 401 */ }
#[tokio::test] async fn guest_session_rejects_revoked_and_stale_password_version() {}
#[tokio::test] async fn guest_session_closed_event_is_403()    { /* {"error":"event_closed"} */ }
#[tokio::test] async fn admin_session_valid_expired_missing()  {}
#[tokio::test] async fn cookies_have_expected_attributes()     { /* guest: HttpOnly; SameSite=Lax; Path=/e/a; Secure only when https. admin: SameSite=Strict; Path=/admin */ }
#[tokio::test] async fn client_info_public_uses_cf_headers()   { /* Cf-Connecting-Ip 203.0.113.9, Cf-Ipcountry IN -> ip "203.0.113.9", country Some("IN"), https true with X-Forwarded-Proto */ }
#[tokio::test] async fn client_info_local_ignores_forwarded_headers() {}
#[tokio::test] async fn api_error_shape()                      { /* 429 body {"error":"rate_limited","message":..,"retry_after_secs":42} */ }
#[tokio::test] async fn response_bytes_feed_bandwidth_meter()  { /* GET a guest asset -> meter.total() grows by the body length */ }
#[tokio::test] async fn password_hash_round_trip()             { /* hash starts "$argon2id$"; verify true; wrong false */ }
#[tokio::test] async fn seed_event_creates_rows_and_cache()    { /* 2 photos -> store counts 2; thumb + preview files exist */ }
#[tokio::test] async fn run_fails_clearly_when_port_taken()    { /* hold a listener on the port -> Err message contains "already in use" */ }
#[tokio::test] async fn guest_memory_is_per_guest()            {}
```

- [ ] **Step 2: Run** `cargo test -p pf-server` — Expected: FAIL.
- [ ] **Step 3: Implement** per the rules above.
- [ ] **Step 4: Run** `cargo test -p pf-server` — Expected: PASS.
- [ ] **Step 5: Run the binary**

```powershell
npm --prefix web run build
cargo run -p photofinder -- --no-open --fake-analyzer --data-dir "$env:TEMP\pf-core-check" --port 8490
# in a second shell:
curl.exe -s -o NUL -w "%{http_code}`n" http://127.0.0.1:8490/admin/     # 200
curl.exe -s -o NUL -w "%{http_code}`n" http://127.0.0.1:8491/admin/     # 404
curl.exe -s -o NUL -w "%{http_code}`n" http://127.0.0.1:8491/e/x/       # 200
```

- [ ] **Step 6: Commit** — `git commit -am "feat(server): core state, auth, static assets, binary"`

---

# Wave 3 — three parallel tasks

### Task 16: Guest API

**Files:**
- Create: `crates/pf-server/src/guest/{event,enter,selfie,photos,images,zip,heartbeat,tests}.rs`
- Modify: `crates/pf-server/src/guest/mod.rs`

**Interfaces:**
- Consumes: Task 15 (`AppState`, `GuestSession`, `ClientInfo`, `ApiError`, `db`, `auth::*`, `testing::*`), `pf_indexer::{ensure_index_loaded, cache_paths}`, `pf_imaging::decode_oriented`, `pf_search::EventIndex::search_expanded`, `pf_services::*`, the **Guest** HTTP table and DTOs.
- Produces: `guest::router()` implementing every row of the **Guest** table.

**Rules:**
- `enter`: order of checks — event status (`locked`/`closed`) → `limiter.blocked("pw:{ip}:{event_id}", PW_FAIL_LIMIT, 600 s)` → validate name (trimmed, 1–80 chars) and contact (≤ 120 chars; required when `require_contact`) → `verify_password`. Failure: `limiter.hit(...)`, log `enter_failed`, 401. Success: create the guest row, set the cookie, log `enter`. Successful entries never count toward the limit.
- `selfie`: limits `selfie:s:{guest_id}` 6/min and `selfie:ip:{ip}` 120/min → slot empty → 503 `models_not_ready` → read the multipart field into memory (reject over `SELFIE_MAX_BYTES` with 422 `invalid`) → take `gate.selfie_guard()` → `selfie_jobs.submit(...)`; `QueueFull` → 503 `queue_full`. The job owns the guard and the bytes: `decode_oriented(bytes, MAX_SELFIE_PIXELS)` (error → `Failed{BadImage}`) → `analyze(&img, &AnalyzeOpts::SELFIE)` → no faces → `Failed{NoFace}` → take the face with the largest bbox area → `guest_mem.set_selfie` → count matches at the event threshold → log `search {"matches": n}` → `Done{match_count}`. The bytes and decoded image are dropped at the end of the job; nothing is written to disk.
- `selfie/{ticket}`: maps `JobStatus` to `SelfieStatus`; unknown ticket → 404. (`SelfieFailure::NotReady` is returned by the job only if the analyzer slot is empty when it runs.)
- Matching set for a guest: `search_expanded(selfie, event.match_threshold − adjust × GUEST_ADJUST_STEP)` on the event's index (`ensure_index_loaded`), `adjust` clamped to ±`GUEST_ADJUST_MAX`.
- **Access rule for a single photo** (thumb, preview, download, each zip id): the photo must belong to the session's event; and if `allow_all_photos` is false it must be in the guest's matching set at `adjust = +2` (the loosest the guest can reach), recomputed on each `/photos` or `/photo-ids` call and cached with `guest_mem.set_allowed`. Otherwise 404 `not_found`.
- Images are streamed from the cache files; the original is streamed from `<photo_dir>/<rel_path>` (reject any `rel_path` containing a `..` component). A missing original → 404 `file_missing`.
- `zip`: 403 `downloads_disabled` when mode is `none`. Parse `ids`, apply the access rule (silently dropping failures), then stream with `async_zip` (Stored, zip64 allowed) through a `tokio::io::duplex` pipe into the response body. Entry name = `rel_path` (`previews` mode: preview JPEG bytes under the same `rel_path` with the extension replaced by `.jpg`). Files that cannot be opened are skipped and listed, one per line, in a final `MISSING.txt` entry. When the client disconnects the pipe write fails and the producer task returns. Log `zip {"count": n, "mode": ...}` at start.
- `heartbeat`: `presence.beat(...)` with name, device, country, page; `touch_guest`.
- `GET /cover`: 404 unless `cover_photo_id` is set; serves that photo's preview file with `Cache-Control: public, max-age=300`. No session needed (see Decisions).
- `GET /event`: includes `session` when a valid cookie is present (use `Option<GuestSession>`-style extraction; a closed event still answers with `status: closed` and `session: null`).

- [ ] **Step 1: Write the failing tests** (`tests.rs`; seed event A "alpha" with `r1` RED|RED, `r2` RED|RED, `rg` RED|GREEN, `g1` GREEN|GREEN, `k` BLACK|BLACK; event B "beta" with `b1` BLUE|BLUE; helper `selfie(app, cookie, left, right) -> SelfieStatus` uploads a PNG and polls to a final state)

```rust
async fn event_info_public_and_unknown_slug_404()
async fn event_info_reports_session_and_has_selfie()
async fn cover_is_public_only_when_set()                // no cover -> 404; after cover_photo_id set -> 200 image/jpeg without a cookie; has_cover true
async fn enter_sets_scoped_cookie_and_logs()            // Path=/e/<slug>; log has "enter"
async fn enter_wrong_password_401_and_logged()          // {"error":"wrong_password"}; log "enter_failed" detail.name
async fn enter_validates_name_and_required_contact()    // name_required, contact_required
async fn enter_refused_when_locked_but_old_session_works()
async fn closed_event_refuses_everything()              // enter 403 event_closed; existing session /photos 403
async fn twenty_failures_then_rate_limited()            // 21st -> 429 retry_after_secs > 0; the right password is also 429 while blocked
async fn fifty_guests_from_one_ip_all_enter()           // same Cf-Connecting-Ip, 50 correct entries -> all 200
async fn password_and_cookie_of_a_do_not_open_b()       // "alpha" on B -> 401; A's cookie on /e/<B>/api/photos -> 401
async fn selfie_finds_matching_photos()                 // RED selfie -> Done{match_count:3}; mine ids == {r1,r2,rg}; scores Some(1.0)
async fn selfie_with_two_faces_uses_largest()           // GREEN|RED selfie -> mine == {g1, rg}
async fn selfie_no_face_and_bad_image()                 // BLACK -> Failed{no_face}; b"not an image" -> Failed{bad_image}
async fn selfie_too_large_is_rejected()                 // 11 MB body -> 4xx, no job queued
async fn selfie_before_models_ready_is_503()
async fn selfie_never_written_to_disk()                 // set of files under data dir (excluding photofinder.db*) identical before and after
async fn selfie_queue_reports_position()                // slow analyzer, 1 worker: third ticket -> Queued{position:2}
async fn selfie_limited_per_session()                   // 7th upload within a minute -> 429
async fn retake_replaces_previous_selfie()              // RED then GREEN -> mine == {g1, rg}
async fn mine_without_selfie_is_409()
async fn all_orders_by_rel_path_and_pages()             // limit 2 -> next_offset Some(2), total 5
async fn adjust_is_clamped()                            // adjust=9 gives the same result as adjust=2
async fn photo_ids_match_photos_order()
async fn all_photos_off_returns_403_for_scope_all()
async fn all_photos_off_blocks_non_matching_ids()       // RED guest: thumb/preview/download of g1 -> 404; zip ids=r1,g1 contains only r1
async fn images_require_session()                       // no cookie -> 401 on thumb, preview, download, zip
async fn images_have_immutable_private_cache_headers()
async fn download_modes()                               // originals: body == file bytes, filename = basename; previews: JPEG with long edge <= 1920; none: 403 downloads_disabled (zip too)
async fn zip_contains_selected_originals()              // entries == rel_paths, bytes equal, Content-Disposition filename "<slug>-photos.zip"
async fn zip_ignores_foreign_and_unknown_ids()
async fn zip_lists_missing_files()                      // delete r2 on disk -> zip has r1 + MISSING.txt containing "r2.png"
async fn zip_stops_when_client_disconnects()            // 40 photos backed by 5 MB files; read one chunk, drop the body; after 1 s meter.total() stops growing and is < the full size
#[ignore = "writes ~4.5 GB"] async fn zip64_over_4gb()  // 4 files of 1.1 GB (set_len); count streamed bytes > 4.4e9; tail contains the zip64 locator signature PK\x06\x07
async fn heartbeat_updates_presence_and_last_seen()
async fn views_downloads_and_zips_are_logged()          // kinds view{photo_id}, download{photo_id,mode}, zip{count,mode}
```

- [ ] **Step 2: Run** `cargo test -p pf-server guest::` — Expected: FAIL.
- [ ] **Step 3: Implement** per the rules above.
- [ ] **Step 4: Run** `cargo test -p pf-server guest::` and once `cargo test -p pf-server --release -- --ignored zip64` — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(server): guest API"`

---

### Task 17: Admin API

**Files:**
- Create: `crates/pf-server/src/admin/{auth,events,indexing,tunnel,live,log,guests,settings,models,tests}.rs`
- Modify: `crates/pf-server/src/admin/mod.rs`

**Interfaces:**
- Consumes: Task 15, `pf_indexer::IndexManager`, `pf_tunnel::{TunnelManager, TunnelState}`, `pf_services::{slugify, device_label}`, the **Admin** HTTP table and DTOs.
- Produces: `admin::router()` implementing every row of the **Admin** table.

**Rules:**
- `setup`: only when `admin_password_hash` is unset (else 409 `setup_done`) and only on `Surface::Local` (404 on public, even with `expose_admin`). Password at least 8 characters, else 422 `invalid`.
- `login`: `limiter.blocked("admin:{ip}", ADMIN_FAIL_LIMIT, 600 s)`; failure → `hit`, 401 `wrong_password`. Sessions last `ADMIN_SESSION_DAYS`.
- Create event: `photo_dir` must be an existing directory (422 `folder_not_found`); name 1–120 chars; password non-empty; slug = `slugify(name)`, on `slug_taken` retry with `-2`, `-3`, …. Renaming never changes the slug.
- Patch event: `match_threshold` clamped to `THRESHOLD_MIN..=THRESHOLD_MAX`; `photo_dir` validated as on create; `cover_photo_id` must be a photo of this event; `password` → new hash (version bump) and `presence.remove_event`.
- Delete event: `indexer.forget(id).await` → `store.delete_event` → remove `<data>/cache/<id>` → `registry.remove` → `presence.remove_event`. Nothing under `photo_dir` is touched.
- Index: `Start` → `indexer.start` (maps `models_not_ready` to 503); `Pause` → `indexer.pause`; both return the new `IndexStatus`.
- Tunnel: `Start` → `tunnel.start(cfg.public_port)` in a spawned task, return status immediately; `Stop` → `tunnel.stop()`. `url_changed` = running, `last_shared_url` is set, and it differs from the current URL. `ack` stores the current URL in `last_shared_url`.
- Live: `presence.active(now)`, `meter.bps(now)` (bytes per second), `selfie_jobs.pending()`.
- Guests: `list_guests` mapped with `device_label`. Revoke: `revoke_guest`, `presence.remove`, `guest_mem.forget`.
- Log: `limit` default 100, max 500. CSV columns `time,event,guest,contact,kind,detail,ip,country,device`, time as RFC 3339 UTC, all rows matching the filter, `Content-Disposition: attachment; filename="photofinder-log.csv"`.
- Settings: `port` 1024–65534, `index_threads` 1–64, else 422 `invalid`. `data_dir` is the absolute path in use. Change password: verify `current` (401 `wrong_password`), new at least 8 chars, then `delete_admin_sessions_except(current session)`.

- [ ] **Step 1: Write the failing tests**

```rust
async fn state_reports_needs_setup_then_authenticated()
async fn setup_once_then_409()
async fn setup_refused_on_public_even_when_exposed()        // 404
async fn setup_rejects_short_password()
async fn login_logout_cycle()                               // logout -> cookie cleared, next request 401
async fn ten_bad_logins_then_rate_limited()
async fn every_route_requires_admin_session()               // table-driven over all routes except state/setup/login -> 401
async fn create_event_slugifies_and_dedupes()               // "Asha & Rohan" twice -> "asha-rohan", "asha-rohan-2"
async fn create_event_folder_not_found()
async fn event_counts_are_reported()                        // seeded 5 photos -> photo_count 5, face_count 6
async fn patch_clamps_threshold_and_validates_cover()       // 0.9 -> 0.60; cover from another event -> 422
async fn changing_password_kicks_guests()                   // old guest cookie -> 401; old password -> 401; new works
async fn locking_and_closing()                              // locked: enter 403, old session ok; closed: old session 403
async fn delete_event_removes_index_keeps_originals()       // cache dir gone, rows gone, files under photo_dir still there, guest page 404 on /event
async fn index_start_runs_to_done_and_reports_errors()      // real folder with 3 PNGs + 1 truncated JPEG -> Done, done 4, errors 1; /index/errors lists it
async fn index_pause_and_resume()
async fn index_start_without_models_is_503()
async fn admin_photo_list_and_thumb()
async fn tunnel_start_status_stop()                         // fake tunnel -> running + url; stop -> stopped, url null
async fn link_changed_notice_logic()                        // first URL: url_changed false; ack; set last_shared_url to another URL in the store: true; ack: false
async fn live_lists_heartbeating_guests_with_bandwidth()
async fn guests_list_has_counts_and_device()
async fn revoke_guest_ends_session_and_presence()
async fn log_filters_and_pages()
async fn log_csv_has_header_and_rows()                      // first line == "time,event,guest,contact,kind,detail,ip,country,device"
async fn settings_get_patch_validate()
async fn change_admin_password_invalidates_other_sessions()
async fn models_status_is_ready_in_tests()
```

- [ ] **Step 2: Run** `cargo test -p pf-server admin::` — Expected: FAIL.
- [ ] **Step 3: Implement** per the rules above.
- [ ] **Step 4: Run** `cargo test -p pf-server admin::` — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -am "feat(server): admin API"`

---

### Task 18: Docker image, Windows packaging, README

**Files:**
- Create: `docker/Dockerfile`, `.dockerignore`, `docker-compose.yml`, `scripts/build.ps1`, `scripts/package.ps1`, `README.md`

**Interfaces:**
- Consumes: the `photofinder` binary and CLI from Task 15.
- Produces: image `photofinder:dev`; folder `dist/photofinder-windows-x64/` containing `photofinder.exe`, every `*.dll` that the build placed in `target/release/` (ONNX Runtime / DirectML, if any), and `README.md`.

**Rules:**
- `Dockerfile` (multi-stage): `node:20-slim` builds `web/`; `rust:1-trixie` builds `photofinder` in release (CPU only; the `directml` feature is Windows-gated in the manifest); runtime `debian:trixie-slim` with `ca-certificates`, a non-root user, `ENV PHOTOFINDER_DATA_DIR=/data PHOTOFINDER_BIND=0.0.0.0`, `VOLUME ["/data", "/photos"]`, `EXPOSE 8470 8471`, `ENTRYPOINT ["photofinder", "--no-open"]`. If the binary fails to start with a glibc or shared-library error, fix the base image or copy the library; record what was needed in a comment.
- `docker-compose.yml`: ports `127.0.0.1:8470:8470` (admin, host-only) and `8471:8471`; volumes `./photos:/photos:ro`, `./data:/data`.
- `scripts/build.ps1`: `npm --prefix web ci`, `npm --prefix web run build`, `cargo build --release -p photofinder`. `scripts/package.ps1`: runs `build.ps1`, then assembles `dist/photofinder-windows-x64/`.
- `README.md` sections: what it is; quick start on Windows; sharing with the quick tunnel (the link changes on every restart); permanent link options (Cloudflare named tunnel or a reverse proxy pointed at port 8471 — manual, not built in); running on a VPS with Docker; indexing on the PC and serving from the VPS (copy the photos folder and the data folder, then set the event's photo folder in the dashboard); tuning with `photofinder eval`; model licence (InsightFace weights are non-commercial; commercial use needs a different pair such as YuNet + SFace); troubleshooting (port in use, DirectML fallback to CPU, HEIC not supported).

- [ ] **Step 1: Write the files.**
- [ ] **Step 2: Build and probe the image**

```powershell
docker build -f docker/Dockerfile -t photofinder:dev .
docker run -d --name pf-probe -p 127.0.0.1:18470:8470 -p 127.0.0.1:18471:8471 -e PHOTOFINDER_FAKE_ANALYZER=1 photofinder:dev
curl.exe -s http://127.0.0.1:18470/admin/api/state      # {"needs_setup":true,"authenticated":false,"version":"..."}
curl.exe -s -o NUL -w "%{http_code}`n" http://127.0.0.1:18471/admin/   # 404
docker rm -f pf-probe
```

- [ ] **Step 3: Package and probe on Windows**

```powershell
pwsh scripts/package.ps1
Push-Location $env:TEMP; & "C:\Users\arnav\orca\projects\PhotoAI\dist\photofinder-windows-x64\photofinder.exe" --no-open --fake-analyzer --data-dir "$env:TEMP\pf-pkg-check" --port 8492
# second shell: curl.exe -s http://127.0.0.1:8492/admin/ | Select-String "<title>"    -> the admin page (assets come from inside the exe)
```

- [ ] **Step 4: Commit** — `git add -A; git commit -m "build: Docker image, Windows packaging, README"`

**Done when:** both probes return the expected output and the packaged exe serves the admin page when started from a folder that contains no `web/` directory.

---

# Wave 4 — sequential

### Task 19: Real-model integration, measurement and tuned defaults

**Files:**
- Modify: `crates/photofinder/src/main.rs` (add the `eval` subcommand), `crates/pf-core/src/config.rs` (tuned defaults only)
- Create: `crates/photofinder/tests/real_e2e.rs`, `docs/eval-baseline.md`

**Interfaces:**
- Consumes: everything. `pf_eval::{EvalCmd, main}`.
- Produces: `photofinder eval folder|lfw …`; measured values for `DEFAULT_MATCH_THRESHOLD`, the `use_directml` default and the `index_threads` default; `docs/eval-baseline.md`.

- [ ] **Step 1: Wire `photofinder eval`** to `pf_eval::main(cmd, &models_dir)`. Running with no subcommand still starts the server.

- [ ] **Step 2: Write the failing real end-to-end test** (`#[ignore = "needs assets"]`, drives the HTTP API with `reqwest`)

```rust
#[tokio::test] async fn real_models_end_to_end() {
    // spawn pf_server::run on free ports: data dir = temp, models dir = assets/models, no browser
    // admin: setup -> create event (photo_dir = assets/sample-event/photos, password "rose-garden") -> POST index start -> poll until state == done (<= 10 min)
    assert_eq!((status.total, status.done, status.errors), (293, 293, 0));
    assert!(event.face_count >= 293);
    // guest on the public port: enter -> upload selfies/George_W_Bush.jpg -> poll to Done
    // map ids to rel_paths with GET /admin/api/events/{id}/photos
    assert!(bush_hits >= 20);            // of the 24 labelled George_W_Bush_00NN.jpg
    assert!(other_hits <= 2);
    // the group photo: zip of 3 ids downloads and contains 3 entries with the original bytes
    // privacy: no file under the data dir has the selfie's SHA-256
}
```

- [ ] **Step 3: Run** `cargo test -p photofinder --release -- --ignored real_models_end_to_end` — Expected: PASS. Fix integration bugs in the owning crate with a regression test there.

- [ ] **Step 4: Measure**

```powershell
cargo build --release -p photofinder; $pf = "target\release\photofinder.exe"; $a = $env:PF_ASSETS_DIR
& $pf eval lfw --models-dir $a\models --lfw-dir $a\lfw\lfw --pairs $a\lfw\pairs.txt --provider directml --out $env:TEMP\lfw.json
& $pf eval folder --models-dir $a\models --photos $a\sample-event\photos --labels $a\sample-event\labels.json --provider both --out $env:TEMP\folder.json
```

Expected: LFW `best_accuracy` ≥ 0.995; the folder run prints one speed row per provider and the recall table. Also time a full index of the sample event through the dashboard API with `index_threads` 4, 8 and 12, on DirectML and on CPU (set the settings, restart, rescan into a fresh data dir), and time ten selfie searches.

- [ ] **Step 5: Set defaults by these rules, then re-run the affected tests**
  - `DEFAULT_MATCH_THRESHOLD`: the highest threshold in 0.30–0.45 whose sample-event `recall_expanded` is ≥ 0.97; if none reaches 0.97, the threshold in that range with the highest `recall_expanded`.
  - `use_directml` default on Windows: `true` only if `directml_matches_cpu` passes and DirectML photos/sec beats CPU; otherwise `false`.
  - `index_threads` default: the fastest of the measured settings for the chosen provider, written as a formula of the core count.
  - Selfie search must take under 1 s end to end; if not, find out why before continuing.

- [ ] **Step 6: Write `docs/eval-baseline.md`** — date, machine, provider actually used, LFW table (threshold, TAR, FAR, accuracy), sample-event table (threshold, recall, recall with expansion, false matches), speed rows, indexing throughput per thread setting, selfie latency, the defaults chosen and why, and this caveat: LFW images are 250 px; real 24 MP photos index more slowly because decoding dominates, so the owner should run `photofinder eval folder` on their engagement photos to confirm the threshold.

- [ ] **Step 7: First-run check with no models.** Start the release exe with a fresh `--data-dir` and no `--models-dir`; poll `GET /admin/api/models` (after setup/login): `downloading` with growing byte counts → `loading` → `ready`, and `provider` is reported.

- [ ] **Step 8: Docker with real models**

```powershell
docker run -d --name pf-real -p 127.0.0.1:18470:8470 -p 127.0.0.1:18471:8471 -v "${env:PF_ASSETS_DIR}\models:/models:ro" -v "${env:PF_ASSETS_DIR}\sample-event\photos:/photos:ro" photofinder:dev --models-dir /models
```

Using `curl.exe -c jar -b jar`: setup, create an event with `photo_dir` `/photos`, start indexing, poll to `done` → `total` 293, `errors` 0, models `provider` `cpu`. Then `docker rm -f pf-real`.

- [ ] **Step 9: Run the full gate**, including `cargo test --workspace --release -- --ignored --skip zip64 --skip real_tunnel --skip lfw_full`. Expected: PASS.
- [ ] **Step 10: Commit** — `git add -A; git commit -m "feat: eval subcommand, measured defaults, real-model e2e"`

---

### Task 20: Browser end-to-end test (Playwright)

**Files:**
- Create: `web/e2e/{package.json,playwright.config.ts,global-setup.ts,tests/smoke.spec.ts}`
- Modify: `web/package.json` (add the `e2e` workspace), `web/package-lock.json`

**Interfaces:**
- Consumes: the `data-testid` hooks and fixed copy from Tasks 10 and 11; `target/release/photofinder.exe`; `assets/sample-event`, `assets/models`.
- Produces: `npm --prefix web/e2e test` (all but tunnel) and `npm --prefix web/e2e run test:tunnel`.

`global-setup.ts` starts `photofinder.exe --no-open --port 8480 --data-dir <fresh temp> --models-dir <assets>/models`, waits for `/admin/api/state`, and stops it in teardown. Admin pages use a 1280×800 desktop context on port 8480; guest pages use Playwright's `iPhone 13` device profile on port 8481. Tests run serially in one file.

- [ ] **Step 1: Write the tests** (they fail until the app is wired correctly; fix app bugs in the owning task's files with a unit test there)

```ts
test('admin: first-run setup and login')                 // set "smoke-admin-1"; dashboard visible; reload stays logged in
test('admin: create event and index the sample folder')  // name "Sample Engagement", folder <assets>/sample-event/photos, password "rose-garden";
                                                         // index-start; index-status contains "Done" and "293 photos" within 10 min; no index errors
test('guest: wrong password then enter')                 // enter-error "That password isn't right."; then selfie heading visible
test('guest: selfie upload finds photos')                // setInputFiles(selfie-file, selfies/George_W_Bush.jpg); "Finding your photos…"; >= 20 photo-tile
test('guest: show more / fewer keep the grid populated')
test('guest: all photos tab pages')                      // 60 tiles, scroll -> 120; photo-count shows 293
test('guest: viewer and single download')                // viewer visible; next changes the image src; download event filename ends ".jpg"
test('guest: select three and download zip')             // download filename "sample-engagement-photos.zip"; file starts with "PK"; 3 central-directory records (PK\x01\x02)
test('guest: session survives reload')                   // still on Your photos, no password prompt
test('admin: live shows the guest and the log has entries') // live-row contains "Smoke Tester"; log rows of kinds enter_failed, enter, search, view, download, zip
test('admin: turning off All photos hides the tab for the guest')   // then restore
test('admin: downloads set to none hides guest download controls') // then restore
test('admin: revoke sends the guest back to the password page')
test('public port never serves admin')                   // http://localhost:8481/admin/ -> 404
test('@tunnel admin: start public link serves the guest page') // share-link matches /^https:\/\/[a-z0-9-]+\.trycloudflare\.com\/e\/sample-engagement\/$/;
                                                               // fetch <origin>/e/sample-engagement/api/event -> 200 within 90 s; <origin>/admin/ -> 404; stop -> tunnel-start visible again
```

- [ ] **Step 2: Run**

```powershell
npm --prefix web install; npx --prefix web/e2e playwright install chromium
pwsh scripts/build.ps1
npm --prefix web/e2e test; npm --prefix web/e2e run test:tunnel
```

Expected: all pass. Keep `playwright.config.ts` on `trace: 'retain-on-failure'`.

- [ ] **Step 3: Commit** — `git add -A; git commit -m "test: Playwright end-to-end smoke"`

---

### Task 21: Windows release run and the reviewer's smoke-test checklist

**Files:**
- Create: `docs/smoke-test.md`

**Interfaces:**
- Consumes: `scripts/package.ps1`, the sample event, the UI copy from Tasks 10 and 11.
- Produces: `dist/photofinder-windows-x64/` ready to run, and `docs/smoke-test.md` for a reviewer who drives a desktop browser by computer use (mouse, keyboard, native file dialogs; no webcam).

- [ ] **Step 1: Package** — `pwsh scripts/package.ps1`. Expected: `dist\photofinder-windows-x64\photofinder.exe` exists.
- [ ] **Step 2: Write `docs/smoke-test.md`** with exactly the content in **Smoke-test checklist** below (adjust a label only if the shipped UI text differs, and then fix the mismatch at the source if the plan's copy was the intended one).
- [ ] **Step 3: Dry-run the checklist yourself** from a fresh `dist\smoke-data` (drive the browser with Playwright in headed mode or by hand). Every step must be doable with visible controls only, including the file picker path for the selfie. Record in the task report: which provider the models banner or settings reported, how long indexing took, and whether the tunnel URL was reachable.
- [ ] **Step 4: Leave it clean** — stop the app, delete `dist\smoke-data`, confirm ports 8470/8471 are free (`Get-NetTCPConnection -LocalPort 8470,8471 -ErrorAction SilentlyContinue` prints nothing).
- [ ] **Step 5: Commit** — `git add docs/smoke-test.md; git commit -m "docs: reviewer smoke-test checklist"`

#### Smoke-test checklist (content of `docs/smoke-test.md`)

```markdown
# PhotoFinder smoke test

Run on the owner's Windows PC with a desktop browser. No webcam is needed: always use "Upload a photo instead".
Report pass/fail per step, with a screenshot for every failure.

## Facts
- App: C:\Users\arnav\orca\projects\PhotoAI\dist\photofinder-windows-x64\photofinder.exe
- Data folder for this test: C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data (delete it before starting)
- Sample photos (293): C:\Users\arnav\orca\projects\PhotoAI\assets\sample-event\photos
- Selfie 1: C:\Users\arnav\orca\projects\PhotoAI\assets\sample-event\selfies\George_W_Bush.jpg (he is in 24 photos)
- Selfie 2: C:\Users\arnav\orca\projects\PhotoAI\assets\sample-event\selfies\Serena_Williams.jpg (she is in 24 photos)
- Admin password to set: smoke-admin-1      Event password: rose-garden

## 0. Start
0.1 In PowerShell: `& "<App>" --data-dir "<Data folder>"`.
    Expect: the console prints `Admin:  http://localhost:8470/admin/` and the default browser opens that page.

## A. Owner dashboard (part 1)
A1  The page says "Set an admin password". Type smoke-admin-1 in both fields and submit. Expect: the dashboard with an Events screen.
A2  If a "Downloading face models…" banner shows, wait until it disappears (first run only, about 280 MB).
A3  Create an event: name `Sample Engagement`, photo folder = the Sample photos path, password `rose-garden`.
    Expect: an event card "Sample Engagement".
A4  Open the event, Indexing tab, click "Start indexing".
    Expect: the photo count climbs, a faces count appears, and it ends at "Done · 293 photos" with no unreadable files.
A5  Sharing tab, click "Start public link".
    Expect: within about 30 s a link like https://<words>.trycloudflare.com/e/sample-engagement/ and a QR code. Click the copy-link button.

## G. Guest (new private/incognito window; keep the admin window open)
G1  Open the public link from A5. Expect: a page titled "Sample Engagement" asking for name and password.
    (If the tunnel link does not load on this network after 60 s, use http://localhost:8471/e/sample-engagement/ and say so in the report.)
G2  Name `Smoke Tester`, password `wrong`, submit. Expect: "That password isn't right."
G3  Password `rose-garden`, submit. Expect: "Take a selfie to find your photos".
G4  Click "Upload a photo instead", and in the file dialog choose Selfie 1.
    Expect: "Finding your photos…" and then the "Your photos" tab with a grid.
G5  Expect: at least 20 photos, nearly all of the same grey-haired man in a suit (at most 2 of anyone else).
G6  Click "Show more": the count stays the same or grows. Click "Show fewer" twice: it stays the same or shrinks.
G7  Open "All photos". Expect: many different people; scrolling down keeps loading more; the count reads 293.
G8  Click any photo. Expect: a full-screen view; next/previous change the photo; Download saves a .jpg; close returns to the grid.
G9  On "Your photos" click "Select", click 3 photos, click "Download selected (3)".
    Expect: sample-engagement-photos.zip in Downloads; opening it shows 3 .jpg files.
G10 Click "Select all". Expect: the selected count equals the number of your photos. Click "Cancel".
G11 Click "Not you? Retake selfie", upload Selfie 2. Expect: the grid now shows a woman tennis player, at least 18 photos.
G12 Reload the page. Expect: still on "Your photos"; no password or selfie prompt.

## A. Owner dashboard (part 2; guest window still open)
A6  Live now. Expect: a row "Smoke Tester" with a device such as "Windows · Chrome", the page they are on, last seen a few seconds ago, and a bandwidth figure.
A7  Access log. Expect rows for: a failed entry, an entry, two searches with match counts, at least one view, one download, one zip (3 photos).
    Filter by guest "Smoke Tester": only their rows remain. Click Export: a .csv downloads whose first line starts with `time,event,guest`.
A8  Event → Settings: turn "All photos" off. Reload the guest window: the "All photos" tab is gone. Turn it back on.
    Set downloads to "None". Reload the guest window: no download or select controls. Set it back to originals.
A9  Event → Guests: revoke "Smoke Tester". Reload the guest window. Expect: the password page.
A10 Change the event password to `lily-pond`. In the guest window `rose-garden` is refused and `lily-pond` is accepted.
A11 Open http://localhost:8471/admin/ and <public link origin>/admin/. Expect: "Not found" for both.
A12 Sharing tab: "Stop public link". Expect: the public link stops loading within about 10 s.
A13 Press Ctrl+C in the console. Expect: http://localhost:8470/admin/ no longer loads.
    Start the app again with the same command. Log in with smoke-admin-1. Expect: the event is still there with 293 photos and no re-indexing.
    Start the public link again. Expect: a different link and the notice "Your public link changed since you last shared it. Re-share the new link."
A14 Delete the event (confirm the dialog). Expect: the event disappears; the Sample photos folder still contains 293 files.
```

**Done when:** the dry run in Step 3 passes every step and the report lists the three recorded facts.

---

## Spec coverage

| Spec section | Tasks |
|---|---|
| Architecture: single binary, embedded front ends, ONNX Runtime with DirectML → CPU, SQLite, brute-force search, tunnel | 2, 4, 6, 7, 8, 15, 18 |
| First run: admin password, model download with progress, opens dashboard, prints URL | 6, 11, 15, 17, 19 |
| Models, alignment pipeline, threshold tuning harness, LFW defaults | 3, 6, 14, 19 |
| Indexing: formats, EXIF, downscaled detection, min face size, thumb + preview, live progress, searchable while indexing, rescan | 5, 12, 13, 17 |
| Matching: 0 faces / largest face, any-face threshold, strictness + guest show more/fewer, query expansion, selfie discarded | 7, 16 |
| Guest experience 1–7, fast on mobile data | 10, 16 |
| Owner dashboard: events, indexing, sharing + QR + invite, live now, access log + CSV, guest controls, per-event and global settings | 11, 17 |
| Security: server-side password, signed per-event cookies, rate limits, session on every photo URL, Argon2, admin on localhost | 9, 15, 16, 17 |
| Load: bounded selfie queue with position, indexing yields, bandwidth shown, previews-only downloads | 2 (gate), 9, 13, 16, 17 |
| Docker / VPS, portable data folder, relative paths, documented permanent-link options | 13, 18, 19 |
| "Link changed, re-share" notice | 11, 17 |
| End-to-end verification and reviewer checklist | 19, 20, 21 |
