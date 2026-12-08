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
/// owner should run `photofinder eval folder` on their own photos before the event
/// (docs/guide/tuning-matching.md, "Check the matching on your own photos"). The looser end is
/// kept because a guest missing their own photos is worse than a stray extra one.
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
/// A smile (HSEmotion happiness, 0..=1) at or above this squints the eyes, so a narrow eye
/// opening reads "can't tell" instead of closed. Research default from the Phase 1 checkpoint.
pub const SMILE_SQUINT_ABOVE: f32 = 0.8;
/// Laplacian variance of the aligned face at which a face counts as fully sharp.
pub const BLUR_SHARP_AT: f32 = 120.0;
/// Laplacian variance below which a face is severely blurred: [Strict, Normal, Loose].
pub const BLUR_SEVERE_BELOW: [f32; 3] = [15.0, 25.0, 40.0];
/// A face whose eyes are closer than this many pixels in the photo gets no blur verdict: its
/// aligned crop is upscaled, and upscaling reads as blur. Research default (final review C-I1).
pub const BLUR_MIN_EYE_PX: f32 = 25.0;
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
/// Body limit of the upload route: 96 MB (decimal). Cloudflare's free plan refuses bodies over
/// 100 MB (decimal); this leaves about 1.6 MB above the 90 MiB photo cap for multipart overhead.
pub const UPLOAD_BODY_HARD_MAX: usize = 96_000_000;
/// Uploads being received at once, server-wide. Each holds one tunnel slot for its whole transfer.
pub const UPLOADS_IN_FLIGHT_MAX: usize = 4;
/// An event takes no new guest upload while this many wait for the owner.
pub const UPLOADS_PENDING_EVENT_MAX: u32 = 500;
/// No guest upload is taken while the data folder's disk has less free space than this.
pub const UPLOAD_FREE_SPACE_MIN: u64 = 2 * 1024 * 1024 * 1024;
/// An upload that sends nothing for this long is dropped, freeing its slot.
pub const UPLOAD_CHUNK_IDLE_SECS: u64 = 30;
/// After `UPLOAD_SPEED_GRACE_SECS`, an upload whose average speed falls below this many bytes
/// per second is dropped, so a client that trickles bytes cannot hold a slot.
pub const UPLOAD_MIN_BYTES_PER_SEC: u64 = 16_384;
pub const UPLOAD_SPEED_GRACE_SECS: u64 = 30;

// ---------------------------------------------------------------- people (phase 2)

/// Two faces closer than this cosine may be one person: [Strict, Normal, Loose].
pub const PEOPLE_COS: [f32; 3] = [0.50, 0.45, 0.40];
pub const PEOPLE_KNN: usize = 30;
/// A good face starts a person when this many good faces, itself included, are within the threshold.
pub const PEOPLE_MIN_CORE: usize = 3;
/// A face may start a person ("seed") only at or above these.
pub const SEED_MIN_DET: f32 = 0.70;
/// Box short side, in pixels.
pub const SEED_MIN_FACE_PX: f32 = 80.0;
pub const SEED_MAX_YAW: f32 = 0.25;
pub const SEED_MIN_BLUR: f32 = 40.0;
/// Only when quality was measured.
pub const SEED_MIN_QUALITY: f32 = 0.35;
/// A face may join a person ("attach") only at or above these; below, it stays ungrouped.
pub const ATTACH_MIN_DET: f32 = 0.50;
/// Distance between the eyes, in pixels.
pub const ATTACH_MIN_EYE_PX: f32 = 10.0;
/// Two people whose centres are within the threshold minus this are suggested as one.
pub const MERGE_SUGGEST_BELOW: f32 = 0.08;
/// A correction finds its face again in a re-indexed photo at or above this cosine.
pub const PIN_REATTACH_MIN: f32 = 0.60;
/// A correction whose photo path is gone finds its face in another photo (the same picture,
/// renamed or moved) only at or above this cosine, so a look-alike never takes it.
pub const PIN_MOVED_COSINE_MIN: f32 = 0.95;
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
/// Random bytes of a person or family link's token.
pub const LINK_TOKEN_BYTES: usize = 24;
