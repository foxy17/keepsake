//! Row and parameter types returned by and passed to [`crate::Store`].

use pf_core::api::{
    DownloadMode, EntryFields, EventFeatures, EventFeaturesPatch, EventStatus, LogKind, Theme,
};
use pf_core::types::{BBox, EventId, FaceId, FaceSignals, GuestId, PhotoId, PhotoSignals};

#[derive(Clone, Debug, PartialEq)]
pub struct EventRow {
    pub id: EventId,
    pub slug: String,
    pub name: String,
    pub photo_dir: String,
    pub password_hash: String,
    pub password_version: i64,
    pub cover_photo_id: Option<PhotoId>,
    pub status: EventStatus,
    pub match_threshold: f32,
    pub allow_all_photos: bool,
    pub download_mode: DownloadMode,
    pub entry_fields: EntryFields,
    pub theme: Theme,
    pub created_at: i64,
    /// Goes up by one each time the event's thumbnails and previews are rebuilt.
    pub derivative_rev: u32,
    pub features: EventFeatures,
    /// Goes up with every correction of the event's people; a regroup that started on an older
    /// value throws its result away.
    pub people_rev: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewEvent {
    pub slug: String,
    pub name: String,
    pub photo_dir: String,
    pub password_hash: String,
    pub created_at: i64,
}

/// `None` leaves a field unchanged. `cover_photo_id: Some(None)` clears the cover.
/// `password_hash: Some(_)` also increments `password_version`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventUpdate {
    pub name: Option<String>,
    pub photo_dir: Option<String>,
    pub password_hash: Option<String>,
    pub cover_photo_id: Option<Option<PhotoId>>,
    pub status: Option<EventStatus>,
    pub match_threshold: Option<f32>,
    pub allow_all_photos: Option<bool>,
    pub download_mode: Option<DownloadMode>,
    pub entry_fields: Option<EntryFields>,
    pub theme: Option<Theme>,
    /// Its `Some` fields change; a time set to `Some(None)` is cleared.
    pub features: Option<EventFeaturesPatch>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventCounts {
    /// Every indexed photo, shared or not.
    pub photos: u32,
    pub faces: u32,
    pub guests: u32,
    /// Indexed photos the owner chose not to share.
    pub excluded: u32,
    /// Guest uploads waiting for the owner.
    pub pending_uploads: u32,
    /// Photos with `analysis_ver < ANALYSIS_VERSION`.
    pub unanalysed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhotoFile {
    pub id: PhotoId,
    pub rel_path: String,
    pub file_size: u64,
    pub mtime_ms: i64,
    /// Guests are served a JPEG copy in the data folder, not the source file (a HEIC).
    pub converted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewPhoto {
    pub event_id: EventId,
    pub rel_path: String,
    pub file_size: u64,
    pub mtime_ms: i64,
    pub width: u32,
    pub height: u32,
    pub indexed_at: i64,
    /// Guests are served a JPEG copy in the data folder, not the source file (a HEIC).
    pub converted: bool,
    /// What the analysis stage found; `None` leaves the photo "not analysed".
    pub analysis: Option<PhotoSignals>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewFace {
    pub bbox: BBox,
    pub det_score: f32,
    pub embedding: Vec<f32>,
    /// What the analysis stage found; `None` stores NULL signals.
    pub signals: Option<FaceSignals>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhotoRow {
    pub id: PhotoId,
    pub event_id: EventId,
    pub rel_path: String,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub face_count: u32,
    /// Guests are served a JPEG copy in the data folder, not the source file (a HEIC).
    pub converted: bool,
    /// The owner chose not to share this photo (an exclusion row matches its event and path).
    pub excluded: bool,
    pub all_hidden: bool,
    /// The smallest photo id of this photo's burst; `None` when it is in none.
    pub burst_id: Option<PhotoId>,
    /// Hidden from guests' "All photos" as a weak frame of its burst.
    pub auto_hidden: bool,
}

/// Outcome of a bulk exclusion change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExclusionChange {
    /// Exclusion rows actually inserted or deleted.
    pub changed: u32,
    /// The event's cover was an excluded photo and has been cleared.
    pub cover_cleared: bool,
}

/// A folder of an event's photos with recursive counts (every photo at any depth below it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderCount {
    pub path: String,
    pub photos: u32,
    pub excluded: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceRow {
    pub face_id: FaceId,
    pub photo_id: PhotoId,
    pub embedding: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexErrorRow {
    pub rel_path: String,
    pub file_size: u64,
    pub mtime_ms: i64,
    pub message: String,
    pub ts: i64,
}

/// How a guest can be reached, as they typed it. Unverified.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    pub phone: Option<String>,
    pub email: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewGuest {
    pub event_id: EventId,
    pub name: String,
    pub contact: Contact,
    pub token_hash: [u8; 32],
    pub password_version: i64,
    pub ip: Option<String>,
    pub country: Option<String>,
    pub user_agent: Option<String>,
    pub now: i64,
    /// The person or family link the guest came in through.
    pub link_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestRow {
    pub id: GuestId,
    pub event_id: EventId,
    pub name: String,
    pub contact: Contact,
    pub password_version: i64,
    pub ip: Option<String>,
    pub country: Option<String>,
    pub user_agent: Option<String>,
    pub created_at: i64,
    pub last_seen: i64,
    pub revoked_at: Option<i64>,
    /// The person or family link the guest came in through.
    pub link_id: Option<i64>,
}

/// A guest with access-log counts; `downloads` counts both `download` and `zip` rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestSummary {
    pub guest: GuestRow,
    pub searches: u32,
    pub views: u32,
    pub downloads: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewLogEntry {
    pub ts: i64,
    pub event_id: EventId,
    pub guest_id: Option<GuestId>,
    pub kind: LogKind,
    pub detail: serde_json::Value,
    pub ip: Option<String>,
    pub country: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogRow {
    pub id: i64,
    pub ts: i64,
    pub event_id: EventId,
    pub event_name: String,
    pub guest_id: Option<GuestId>,
    pub guest_name: Option<String>,
    pub contact: Contact,
    pub kind: LogKind,
    pub detail: serde_json::Value,
    pub ip: Option<String>,
    pub country: Option<String>,
    pub user_agent: Option<String>,
}

/// One person of the access log; see [`pf_core::api::LogPerson`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogPersonRow {
    pub event_id: EventId,
    pub event_name: String,
    pub guest_id: Option<GuestId>,
    pub name: Option<String>,
    pub contact: Contact,
    pub last_ts: i64,
    pub entries: u32,
}

/// Which log entries to read; `None` and `false` do not filter. `limit == 0` means no limit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogFilter {
    pub event_id: Option<EventId>,
    pub guest_id: Option<GuestId>,
    /// Any guest of a person: matches every guest with the same event, name, phone and email.
    pub person: Option<GuestId>,
    pub kind: Option<LogKind>,
    pub hide_failed: bool,
    /// Part of a guest's name, phone or email, or of the name typed with a wrong password.
    pub search: Option<String>,
    pub offset: u32,
    pub limit: u32,
}
