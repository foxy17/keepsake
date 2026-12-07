//! Tunable constants shared by every crate.

/// The product name. The only place it is spelled in Rust; the web copy is
/// `web/shared/src/brand.ts` (a contract test keeps the two equal).
pub const APP_NAME: &str = "Keepsake";
pub const APP_TAGLINE: &str = "Event photos, shared with every guest.";

pub const EMBED_DIM: usize = 512;
pub const THUMB_LONG_EDGE: u32 = 400;
pub const THUMB_QUALITY: u8 = 80;
pub const PREVIEW_LONG_EDGE: u32 = 1920;
pub const PREVIEW_QUALITY: u8 = 85;
/// Most thumbnails one `GET /thumbs` request may ask for.
pub const THUMB_BATCH_MAX: usize = 50;
/// Content type of a thumbnail batch. Kept out of response compression.
pub const THUMB_BATCH_CONTENT_TYPE: &str = "application/vnd.keepsake.thumbs";
/// First four bytes of a thumbnail batch.
pub const THUMB_BATCH_MAGIC: [u8; 4] = *b"KST1";
/// Cloudflare refuses requests through a quick tunnel past this many in flight.
pub const TUNNEL_INFLIGHT_CAP: usize = 200;
/// Tunnel budget mode: image requests are turned away once this many guest requests are in
/// flight on the public listener. The one number to adjust after a test with real phones.
pub const TUNNEL_INFLIGHT_SOFT: usize = 150;
/// Width of the cover served to phones. Must stay above the landing page's 700 px breakpoint.
pub const COVER_PHONE_WIDTH: u32 = 720;
pub const DETECT_LONG_EDGE: u32 = 1920;
pub const SELFIE_DETECT_LONG_EDGE: u32 = 640;
pub const MIN_FACE_PX: u32 = 40;
pub const DET_THRESHOLD: f32 = 0.5;
pub const NMS_IOU: f32 = 0.4;
pub const MAX_DECODE_PIXELS: u64 = 200_000_000;
pub const MAX_SELFIE_PIXELS: u64 = 50_000_000;
/// JPEG quality of the full-size copy made for each HEIC photo.
pub const FULL_JPEG_QUALITY: u8 = 92;
/// libheif decoding threads per HEIC; index workers already run in parallel.
pub const HEIC_DECODE_THREADS: u32 = 2;
/// Chosen in Task 19 (docs/eval-baseline.md) from small tests only: 3000 LFW different-person
/// pairs (none at 0.26 or above, which bounds the false-accept rate at roughly 0.1%, not zero)
/// and a 357-face sample event (no wrong photos from 0.24 up). A real event searches each
/// selfie against tens of thousands of faces, often of relatives, so expect some wrong photos
/// at the end of a guest's list, more on bigger events and at the 0.24 "show more" floor. The
/// owner should run `photofinder eval folder` on their own photos before the event (README,
/// "Check the matching on your own photos"). The looser end is kept because a guest missing
/// their own photos is worse than a stray extra one.
pub const DEFAULT_MATCH_THRESHOLD: f32 = 0.30;
pub const THRESHOLD_MIN: f32 = 0.25;
pub const THRESHOLD_MAX: f32 = 0.60;
/// "Show more" = adjust +1 = threshold - 0.03.
pub const GUEST_ADJUST_STEP: f32 = 0.03;
pub const GUEST_ADJUST_MAX: i8 = 2;
pub const EXPAND_MIN_SCORE: f32 = 0.55;
pub const EXPAND_TOP_K: usize = 5;
/// The public listener is `port + 1`.
pub const DEFAULT_PORT: u16 = 8470;
pub const HEARTBEAT_SECS: u64 = 15;
pub const LIVE_WINDOW_SECS: u64 = 45;
pub const SELFIE_MAX_BYTES: usize = 10 * 1024 * 1024;
pub const SELFIE_WORKERS: usize = 2;
pub const SELFIE_QUEUE_CAP: usize = 256;
pub const PAGE_DEFAULT: u32 = 60;
pub const PAGE_MAX: u32 = 200;
/// Wrong event passwords per (IP, event) per window. Sized for a venue: 200 guests on one
/// Wi-Fi or carrier NAT share an address and mistype on phone keyboards. Argon2 behind
/// `VERIFY_SLOTS` already bounds the guess rate.
pub const PW_FAIL_LIMIT: u32 = 60;
pub const ADMIN_FAIL_LIMIT: u32 = 10;
pub const FAIL_WINDOW_SECS: u64 = 600;
pub const SELFIE_PER_SESSION_PER_MIN: u32 = 6;
pub const SELFIE_PER_IP_PER_MIN: u32 = 120;
pub const ADMIN_SESSION_DAYS: i64 = 30;
