//! HTTP DTOs. TypeScript copies are generated into `web/shared/src/generated` by `cargo test`.
//!
//! Every `i64`/`u64` is exported to TypeScript as `number` (never `bigint`). `Option` fields
//! serialize as `null`, except `EventPatch::cover_photo_id`, the three times of
//! `EventFeaturesPatch` and every field of `PersonPatch` and `FamilyPatch`, which are omitted
//! when absent so that a serialized patch never reads back as "clear it". Fields of the patch
//! types are optional (`?:`) in TypeScript so a client sends only what it changes. Fields added
//! to an existing DTO after its first release are optional too, and omitted when `None`, so an
//! older client and its tests see exactly the payload they knew.

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use crate::config::{BG_FACE_RATIO_DEFAULT, UPLOAD_MAX_COUNT_DEFAULT, UPLOAD_MAX_MB_DEFAULT};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ApiErrorBody {
    pub error: String,
    pub message: String,
    pub retry_after_secs: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EventStatus {
    Open,
    Locked,
    Closed,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Theme {
    Ledger,
    Nocturne,
    Limon,
    Blush,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DownloadMode {
    Originals,
    Previews,
    None,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DetectorModel {
    #[serde(rename = "scrfd_10g")]
    Scrfd10g,
    #[serde(rename = "scrfd_2_5g")]
    Scrfd2_5g,
}

// ---------------------------------------------------------------- guest

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct GuestSessionInfo {
    pub name: String,
    pub has_selfie: bool,
    /// Family members this guest added with another selfie (only when the owner allows it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub family_count: Option<u32>,
    /// The label of the person or family link the guest came in through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link_label: Option<String>,
}

/// Whether the entry form shows a field, and whether a guest may leave it empty.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FieldRule {
    /// Not shown; a value sent anyway is dropped.
    #[default]
    Hidden,
    Optional,
    Required,
}

/// What an event asks of new guests besides their name, which is always required. The same rules
/// apply to the album, person, family and folder links.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, TS)]
#[ts(export)]
pub struct EntryFields {
    pub phone: FieldRule,
    pub email: FieldRule,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct EventPublic {
    pub slug: String,
    pub name: String,
    pub has_cover: bool,
    pub theme: Theme,
    pub status: EventStatus,
    pub entry_fields: EntryFields,
    pub allow_all_photos: bool,
    pub download_mode: DownloadMode,
    pub session: Option<GuestSessionInfo>,
    /// Goes up when the event's thumbnails and previews are rebuilt. The server always sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub derivative_rev: Option<u32>,
    /// When the guest link stops working (Unix seconds), if the owner set a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub expires_at: Option<i64>,
    /// The link has expired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expired: Option<bool>,
    /// Downloads have closed (the link may still be open).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub downloads_closed: Option<bool>,
    /// Guests may add photos right now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub uploads_open: Option<bool>,
    /// Guests may add family members with another selfie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub guest_family: Option<bool>,
    /// What the gallery does with bursts of near-identical photos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cleanup: Option<CleanupMode>,
    /// Present when the request carried `k`: whether that link is live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link_ok: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub gallery_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub passwordless: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub highlights: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct EnterRequest {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub phone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub email: Option<String>,
    /// Ignored by folder links and by events without a password.
    pub password: String,
    /// The token of the person or family link the guest opened (`?k=`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link: Option<String>,
}

/// `POST /link`: a signed-in guest opened a person or family link (`?k=`). While the link is
/// live it becomes the guest's link, replacing any other; the answer is the session with the
/// link's label. 410 `link_gone` when it is not live.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LinkAttachRequest {
    /// The link's token.
    pub link: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct SelfieTicket {
    pub ticket: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum SelfieStatus {
    Queued { position: u32 },
    Processing,
    Done { match_count: u32 },
    Failed { reason: SelfieFailure },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SelfieFailure {
    NoFace,
    BadImage,
    NotReady,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Scope {
    /// The guest's own matches.
    Mine,
    /// Every shared photo, when the owner allows it.
    All,
    Highlights,
    FamilyAlbum,
    /// Photos of any family member the guest added.
    Family,
    /// Photos of the guest together with every family member.
    Together,
    /// The photos of the person or family link the guest came in through.
    Link,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotosQuery {
    pub scope: Scope,
    pub offset: Option<u32>,
    pub limit: Option<u32>,
    pub adjust: Option<i8>,
    /// List hidden shots too (marked `hidden`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub show_hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ungrouped: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub best: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoItem {
    #[ts(type = "number")]
    pub id: i64,
    pub width: u32,
    pub height: u32,
    pub score: Option<f32>,
    /// The other frames of this tile's burst, in list order. Present only on a collapsed tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub similar: Option<Vec<PhotoItem>>,
    /// A hidden shot, listed because the guest asked to see hidden ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hidden: Option<bool>,
}

/// `total` and `next_offset` count tiles (a collapsed burst is one).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoPage {
    pub items: Vec<PhotoItem>,
    pub total: u32,
    pub next_offset: Option<u32>,
    /// Photos hidden as bad shots in this list (whether or not they are being shown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hidden_count: Option<u32>,
    /// Every frame, collapsed ones included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub all_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub family_album: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ShareFolder {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    pub path: String,
    #[ts(type = "number[]")]
    pub ids: Vec<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[serde(tag = "action", rename_all = "snake_case")]
#[ts(export)]
pub enum ShareFolderChange {
    Create {
        name: String,
        #[ts(type = "number[]")]
        ids: Vec<i64>,
    },
    Add {
        #[ts(type = "number")]
        id: i64,
        #[ts(type = "number[]")]
        ids: Vec<i64>,
    },
    Remove {
        #[ts(type = "number")]
        id: i64,
        #[ts(type = "number[]")]
        ids: Vec<i64>,
    },
    Rename {
        #[ts(type = "number")]
        id: i64,
        name: String,
    },
    Revoke {
        #[ts(type = "number")]
        id: i64,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct HighlightPhoto {
    #[ts(type = "number")]
    pub id: i64,
    pub rel_path: String,
    #[ts(type = "number | null")]
    pub taken_at: Option<i64>,
    pub taken_exif: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct HighlightPage {
    pub items: Vec<HighlightPhoto>,
    pub total: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default, TS)]
#[ts(export)]
pub struct HighlightSearch {
    pub search: String,
    pub offset: u32,
    pub limit: u32,
    #[ts(type = "number[] | null")]
    pub selected: Option<Vec<i64>>,
    #[ts(type = "number | null")]
    pub camera_from: Option<i64>,
    #[ts(type = "number | null")]
    pub camera_until: Option<i64>,
    #[ts(type = "number | null")]
    pub file_from: Option<i64>,
    #[ts(type = "number | null")]
    pub file_until: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct Highlights {
    pub enabled: bool,
    #[ts(type = "Array<number>")]
    pub ids: Vec<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoIds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub family_album: Option<bool>,
    #[ts(type = "Array<number>")]
    pub ids: Vec<i64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GuestPage {
    Landing,
    Selfie,
    Mine,
    All,
    Viewer,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct Heartbeat {
    pub page: GuestPage,
}

/// `POST /not-me`: take a photo out of the guest's own matches (`not_me: false` puts it back).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct NotMeRequest {
    #[ts(type = "number")]
    pub photo_id: i64,
    pub not_me: bool,
}

/// `GET /family`: how many family members the guest added, and how many they may.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct FamilyInfo {
    pub count: u32,
    pub max: u32,
}

// ---------------------------------------------------------------- admin

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct AdminState {
    pub can_browse_folders: bool,
    pub can_pick_folder: bool,
    pub needs_setup: bool,
    pub authenticated: bool,
    pub version: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PasswordBody {
    pub password: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ChangePassword {
    pub current: String,
    pub new: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct EventAdmin {
    #[ts(type = "number")]
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub photo_dir: String,
    pub status: EventStatus,
    #[ts(type = "number | null")]
    pub cover_photo_id: Option<i64>,
    pub match_threshold: f32,
    pub allow_all_photos: bool,
    pub download_mode: DownloadMode,
    pub entry_fields: EntryFields,
    #[ts(type = "number")]
    pub created_at: i64,
    pub theme: Theme,
    pub photo_count: u32,
    pub face_count: u32,
    pub guest_count: u32,
    /// Photos not shared with guests (`photo_count` still counts every indexed photo).
    pub excluded_count: u32,
    pub features: EventFeatures,
    /// Guest uploads waiting for the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pending_uploads: Option<u32>,
    /// Photos the analysis stage has not been through (indexed before it existed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unanalysed_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub passwordless: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub highlights: Option<bool>,
}

/// How strictly a feature groups or hides: `Strict` groups and hides least, `Loose` most.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Strictness {
    Strict,
    Normal,
    Loose,
}

impl Strictness {
    /// Index into the `[Strict, Normal, Loose]` constant arrays of `pf_core::config`.
    pub const fn idx(self) -> usize {
        match self {
            Strictness::Strict => 0,
            Strictness::Normal => 1,
            Strictness::Loose => 2,
        }
    }
}

/// What guests' galleries do with bursts of near-identical photos.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CleanupMode {
    Off,
    /// A burst is one tile with "+N similar".
    Collapse,
    /// As `Collapse`, and weak frames of a burst are hidden from "All photos".
    CollapseHide,
}

/// Per-event settings. Times are Unix seconds; `None` = not set.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct EventFeatures {
    #[ts(type = "number | null")]
    pub expires_at: Option<i64>,
    #[ts(type = "number | null")]
    pub downloads_until: Option<i64>,
    pub people_enabled: bool,
    pub people_strictness: Strictness,
    pub bg_face_ratio: f32,
    pub guest_family: bool,
    pub person_links: bool,
    pub cleanup: CleanupMode,
    pub cleanup_strictness: Strictness,
    pub uploads_enabled: bool,
    pub upload_max_count: u32,
    pub upload_max_mb: u32,
    #[ts(type = "number | null")]
    pub uploads_until: Option<i64>,
}

impl Default for EventFeatures {
    fn default() -> Self {
        Self {
            expires_at: None,
            downloads_until: None,
            people_enabled: true,
            people_strictness: Strictness::Normal,
            bg_face_ratio: BG_FACE_RATIO_DEFAULT,
            guest_family: true,
            person_links: true,
            cleanup: CleanupMode::Collapse,
            cleanup_strictness: Strictness::Normal,
            uploads_enabled: false,
            upload_max_count: UPLOAD_MAX_COUNT_DEFAULT,
            upload_max_mb: UPLOAD_MAX_MB_DEFAULT,
            uploads_until: None,
        }
    }
}

/// Every field is optional; only present fields change. The three times: absent = keep,
/// `null` = clear, a number = set.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, TS)]
#[ts(export)]
pub struct EventFeaturesPatch {
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "number | null")]
    pub expires_at: Option<Option<i64>>,
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "number | null")]
    pub downloads_until: Option<Option<i64>>,
    #[ts(optional)]
    pub people_enabled: Option<bool>,
    #[ts(optional)]
    pub people_strictness: Option<Strictness>,
    #[ts(optional)]
    pub bg_face_ratio: Option<f32>,
    #[ts(optional)]
    pub guest_family: Option<bool>,
    #[ts(optional)]
    pub person_links: Option<bool>,
    #[ts(optional)]
    pub cleanup: Option<CleanupMode>,
    #[ts(optional)]
    pub cleanup_strictness: Option<Strictness>,
    #[ts(optional)]
    pub uploads_enabled: Option<bool>,
    #[ts(optional)]
    pub upload_max_count: Option<u32>,
    #[ts(optional)]
    pub upload_max_mb: Option<u32>,
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "number | null")]
    pub uploads_until: Option<Option<i64>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct EventCreate {
    pub name: String,
    pub photo_dir: String,
    pub password: String,
}

/// Every field is optional; only present fields change. `cover_photo_id`: absent = keep,
/// `null` = remove the cover, a number = set it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, TS)]
#[ts(export)]
pub struct EventPatch {
    #[ts(optional)]
    pub name: Option<String>,
    #[ts(optional)]
    pub photo_dir: Option<String>,
    #[ts(optional)]
    pub password: Option<String>,
    #[ts(optional)]
    pub clear_password: Option<bool>,
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "number | null")]
    pub cover_photo_id: Option<Option<i64>>,
    #[ts(optional)]
    pub status: Option<EventStatus>,
    #[ts(optional)]
    pub match_threshold: Option<f32>,
    #[ts(optional)]
    pub allow_all_photos: Option<bool>,
    #[ts(optional)]
    pub download_mode: Option<DownloadMode>,
    #[ts(optional)]
    pub entry_fields: Option<EntryFields>,
    #[ts(optional)]
    pub theme: Option<Theme>,
    #[ts(optional)]
    pub features: Option<EventFeaturesPatch>,
}

/// Present-but-`null` becomes `Some(None)`; with `#[serde(default)]`, absent stays `None`.
fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum IndexState {
    Idle,
    Scanning,
    Running,
    Paused,
    Done,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct IndexStatus {
    pub state: IndexState,
    pub total: u32,
    pub done: u32,
    pub faces: u32,
    pub errors: u32,
    pub photos_per_sec: f32,
    pub eta_secs: Option<u32>,
    pub message: Option<String>,
}

/// `Start` also means resume and rescan.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum IndexAction {
    Start,
    Pause,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct IndexCommand {
    pub action: IndexAction,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RebuildState {
    Idle,
    Running,
    Done,
    Cancelled,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct RebuildStatus {
    pub state: RebuildState,
    /// Photos to go through, photos gone through so far (rebuilt or skipped), and how many of
    /// those were skipped.
    pub total: u32,
    pub done: u32,
    pub skipped: u32,
    pub message: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RebuildAction {
    Start,
    Cancel,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct RebuildCommand {
    pub action: RebuildAction,
}

/// Why a file was skipped, so the owner sees the right fix ahead of the stored diagnostic.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum IndexErrorKind {
    /// The file could not be read (damaged, cut short, or not a supported photo).
    Unreadable,
    /// HEIC content that this installation cannot decode; it is retried once it can.
    HeicUnavailable,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct IndexErrorItem {
    pub rel_path: String,
    /// The stored diagnostic, unchanged (shown as technical details).
    pub message: String,
    #[ts(type = "number")]
    pub ts: i64,
    /// Absent only from older servers; clients treat that as `unreadable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<IndexErrorKind>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct AdminPhoto {
    #[ts(type = "number")]
    pub id: i64,
    pub rel_path: String,
    pub face_count: u32,
    /// Not shared with guests.
    pub excluded: bool,
    /// The smallest photo id of this photo's burst; absent when it is in none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub burst_id: Option<i64>,
    /// Hidden from guests' "All photos" as a weak frame of its burst.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hidden: Option<bool>,
    /// The owner chose to show this hidden photo to guests after all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unhidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub all_hidden: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct AdminPhotoPage {
    pub items: Vec<AdminPhoto>,
    pub total: u32,
    pub next_offset: Option<u32>,
}

/// Which photos the owner's photo list shows.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PhotoFilter {
    All,
    Shared,
    Excluded,
    AllHidden,
    /// Photos in a burst.
    InBurst,
    /// Photos hidden as weak frames of their burst.
    Hidden,
}

/// Whether a face's eyes are open, as far as the analysis can tell.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EyeState {
    Open,
    Closed,
    /// Side-on, looking down, between the thresholds, or the extra models are off.
    Unknown,
}

/// One face of `GET /events/{id}/photos/{pid}/analysis`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct FaceAnalysis {
    #[ts(type = "number")]
    pub face_id: i64,
    /// The box, as fractions of the photo's width and height.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub det_score: f32,
    /// The face has stored signals (false for faces indexed before the analysis stage).
    pub analysed: bool,
    pub rel_size: f32,
    pub main_subject: bool,
    pub blur: f32,
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub eyes: EyeState,
    pub eye_ratio: Option<f32>,
    pub quality: Option<f32>,
    pub smile: Option<f32>,
    pub score: Option<f32>,
}

/// One frame of a burst.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct BurstFrame {
    #[ts(type = "number")]
    pub photo_id: i64,
    pub score: Option<f32>,
    pub best: bool,
    pub hidden: bool,
}

/// `GET /events/{id}/photos/{pid}/analysis`: what the analysis stage found in one photo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoAnalysis {
    #[ts(type = "number")]
    pub photo_id: i64,
    pub rel_path: String,
    pub analysed: bool,
    pub graded: bool,
    #[ts(type = "number | null")]
    pub taken_at: Option<i64>,
    pub taken_exif: bool,
    /// 16 lower-case hex digits.
    pub dhash: Option<String>,
    pub score: Option<f32>,
    pub hidden: bool,
    pub faces: Vec<FaceAnalysis>,
    /// Every frame of this photo's burst in capture order, this photo included; empty when it is
    /// in none.
    pub burst: Vec<BurstFrame>,
}

// ---------------------------------------------------------------- people (admin)

/// One person of `GET /events/{id}/people`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PersonSummary {
    #[ts(type = "number")]
    pub id: i64,
    pub name: Option<String>,
    /// Photos where the person is a main subject.
    pub photo_count: u32,
    pub face_count: u32,
    pub hidden: bool,
    /// The owner marked the person as one of the couple.
    pub is_couple: bool,
    /// The owner corrected, named or shared the person: it survives regrouping.
    pub pinned: bool,
    /// The person's strongest face (`GET /events/{id}/faces/{fid}/crop`).
    #[ts(type = "number | null")]
    pub cover_face_id: Option<i64>,
}

/// Two people that look like one; `a < b`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct MergeSuggestion {
    #[ts(type = "number")]
    pub a: i64,
    #[ts(type = "number")]
    pub b: i64,
    pub score: f32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FamilyStatus {
    Suggested,
    Accepted,
    Dismissed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct FamilySummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub selfie_access: Option<bool>,
    #[ts(type = "number")]
    pub id: i64,
    pub name: Option<String>,
    pub status: FamilyStatus,
    #[ts(type = "Array<number>")]
    pub person_ids: Vec<i64>,
}

/// `GET /events/{id}/people`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PeopleList {
    pub people: Vec<PersonSummary>,
    pub suggestions: Vec<MergeSuggestion>,
    pub families: Vec<FamilySummary>,
    /// A regroup is running or waiting to run.
    pub regrouping: bool,
    /// Faces in no person.
    pub ungrouped_faces: u32,
}

/// Every field is optional; only present fields change. `name`: absent = keep, `null` = clear.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, TS)]
#[ts(export)]
pub struct PersonPatch {
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "string | null")]
    pub name: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub is_couple: Option<bool>,
}

/// `POST /events/{id}/people/merge`: `from` become part of `into`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct MergeRequest {
    #[ts(type = "number")]
    pub into: i64,
    #[ts(type = "Array<number>")]
    pub from: Vec<i64>,
}

/// Where split faces go: a new person, no person, or the person in `SplitRequest::person_id`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SplitTo {
    New,
    Nobody,
    Person,
}

/// `POST /events/{id}/people/split`: takes faces out of their person.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct SplitRequest {
    #[ts(type = "Array<number>")]
    pub face_ids: Vec<i64>,
    pub to: SplitTo,
    /// Only with `to: person`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub person_id: Option<i64>,
}

/// The person the faces went to (`None` for `to: nobody`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct SplitResult {
    #[ts(type = "number | null")]
    pub person_id: Option<i64>,
}

/// `POST /events/{id}/people/distinct`: these two are not the same person.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct DistinctRequest {
    #[ts(type = "number")]
    pub a: i64,
    #[ts(type = "number")]
    pub b: i64,
}

/// The `group` filter of a person's photos, by the photo's number of main subjects.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PersonGroupFilter {
    Any,
    /// One main subject.
    Alone,
    /// 2 up to `GROUP_MIN_FACES - 1`.
    WithOthers,
    /// `GROUP_MIN_FACES` or more.
    Group,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PersonFace {
    #[ts(type = "number")]
    pub face_id: i64,
    #[ts(type = "number")]
    pub photo_id: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PersonFacePage {
    pub items: Vec<PersonFace>,
    pub total: u32,
    pub next_offset: Option<u32>,
}

/// Every field is optional; only present fields change. `name`: absent = keep, `null` = clear.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, TS)]
#[ts(export)]
pub struct FamilyPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub status: Option<FamilyStatus>,
    #[serde(
        default,
        deserialize_with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional, type = "string | null")]
    pub name: Option<Option<String>>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LinkKind {
    Person,
    Family,
}

/// `POST /events/{id}/links`: share a person, or an accepted family, as a link.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LinkCreate {
    pub kind: LinkKind,
    #[ts(type = "number")]
    pub target_id: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ShareLink {
    #[ts(type = "number")]
    pub id: i64,
    pub kind: LinkKind,
    #[ts(type = "number")]
    pub target_id: i64,
    pub label: String,
    /// `/e/{slug}/?k={token}`; the dashboard puts the public address in front.
    pub path: String,
    #[ts(type = "number")]
    pub created_at: i64,
    pub revoked: bool,
    /// Guests who came in through this link.
    pub visits: u32,
}

/// `POST /events/{id}/photos/unhide`: show hidden photos to guests after all (or undo that).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UnhideRequest {
    #[ts(type = "Array<number>")]
    pub photo_ids: Vec<i64>,
    pub unhidden: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UnhideResult {
    pub changed: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum UploadStatus {
    Pending,
    Approved,
    Rejected,
}

/// A guest's upload, as the owner sees it in the queue.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UploadAdmin {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub guest_id: i64,
    pub guest_name: String,
    pub file_name: String,
    #[ts(type = "number")]
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub status: UploadStatus,
    #[ts(type = "number")]
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UploadPage {
    pub items: Vec<UploadAdmin>,
    pub total: u32,
    pub next_offset: Option<u32>,
    pub pending_count: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UploadDecisionRequest {
    #[ts(type = "Array<number>")]
    pub ids: Vec<i64>,
    pub approve: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UploadDecision {
    pub changed: u32,
    pub pending_count: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UploadExportRequest {
    pub dest: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UploadExport {
    pub copied: u32,
    pub skipped: u32,
    pub dest: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct GuestUpload {
    #[ts(type = "number")]
    pub id: i64,
    pub name: String,
    pub status: UploadStatus,
    pub visible: bool,
    pub request_id: Option<String>,
}

/// This guest's upload allowance and recent receipts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct GuestUploads {
    pub open: bool,
    /// The guest's pending and approved uploads.
    pub used: u32,
    pub limit: u32,
    #[ts(type = "number")]
    pub max_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub receipts: Option<Vec<GuestUpload>>,
}

/// `POST /e/{slug}/api/uploads`: the upload was received.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct UploadReceipt {
    #[ts(type = "number")]
    pub id: i64,
    pub used: u32,
    pub limit: u32,
}

/// A subfolder of the event's photo folder; counts include every depth below it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoFolder {
    pub path: String,
    pub photo_count: u32,
    pub excluded_count: u32,
}

/// Exactly one of a non-empty `photo_ids` or `folder`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ExclusionRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub all_only: Option<bool>,
    pub excluded: bool,
    #[serde(default)]
    #[ts(type = "Array<number>")]
    pub photo_ids: Vec<i64>,
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ExclusionResult {
    pub changed: u32,
    pub excluded_count: u32,
    pub cover_cleared: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TunnelPhase {
    Stopped,
    Downloading,
    Starting,
    Running,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct TunnelStatus {
    pub state: TunnelPhase,
    pub url: Option<String>,
    pub url_changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub permanent_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub public_port: Option<u16>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TunnelAction {
    Start,
    Stop,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct TunnelCommand {
    pub action: TunnelAction,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LiveGuest {
    #[ts(type = "number")]
    pub guest_id: i64,
    #[ts(type = "number")]
    pub event_id: i64,
    pub event_name: String,
    pub name: String,
    pub device: String,
    pub country: Option<String>,
    pub page: GuestPage,
    #[ts(type = "number")]
    pub last_seen: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LiveStatus {
    pub guests: Vec<LiveGuest>,
    #[ts(type = "number")]
    pub bandwidth_bps: u64,
    pub selfie_queue: u32,
    /// Present only while the built-in quick tunnel is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tunnel_load: Option<TunnelLoad>,
}

/// Guest requests from the free link that Keepsake is answering right now, shown in "Live now".
/// Counted at Keepsake: a response handed to cloudflared stops counting while Cloudflare may
/// still be sending it to a slow phone, so this is not Cloudflare's own in-flight count.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct TunnelLoad {
    pub in_flight: u32,
    /// Highest in the last minute.
    pub peak: u32,
    pub soft_limit: u32,
    pub cap: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct GuestAdmin {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub event_id: i64,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    #[ts(type = "number")]
    pub first_seen: i64,
    #[ts(type = "number")]
    pub last_seen: i64,
    pub ip: Option<String>,
    pub country: Option<String>,
    pub device: String,
    pub revoked: bool,
    pub searches: u32,
    pub views: u32,
    pub downloads: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LogKind {
    Enter,
    EnterFailed,
    Search,
    View,
    Download,
    Zip,
    Upload,
}

/// `detail` by kind: `enter` `{}`, `{"link_id": n}` or `{"folder_id": n, "folder": "..."}` · `enter_failed` `{"name": "..."}` · `search` `{"matches": n}` ·
/// `view` `{"photo_id": n}` · `download` `{"photo_id": n, "mode": "originals"}` ·
/// `zip` `{"count": n, "mode": "originals"}` ·
/// `upload` `{"upload_id": n, "name": "IMG_1.jpg", "bytes": n}`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LogEntry {
    #[ts(type = "number")]
    pub id: i64,
    #[ts(type = "number")]
    pub ts: i64,
    #[ts(type = "number")]
    pub event_id: i64,
    pub event_name: String,
    #[ts(type = "number | null")]
    pub guest_id: Option<i64>,
    pub guest_name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub kind: LogKind,
    pub detail: serde_json::Value,
    pub ip: Option<String>,
    pub country: Option<String>,
    pub device: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LogPage {
    pub items: Vec<LogEntry>,
    pub next_offset: Option<u32>,
}

/// One person in the access log: every guest of an event with the same name, phone and email, or
/// (`guest_id` and `name` null) the event's failed passwords. Counts cover the matching entries.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LogPerson {
    #[ts(type = "number")]
    pub event_id: i64,
    pub event_name: String,
    /// Any one of the person's guests; `GET /log?person=` lists the entries of all of them.
    #[ts(type = "number | null")]
    pub guest_id: Option<i64>,
    pub name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    #[ts(type = "number")]
    pub last_ts: i64,
    pub entries: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct LogPeoplePage {
    pub items: Vec<LogPerson>,
    pub next_offset: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct GlobalSettings {
    pub port: u16,
    pub data_dir: String,
    pub detector_model: DetectorModel,
    pub index_threads: u32,
    pub use_directml: bool,
    pub expose_admin: bool,
    /// The extra models (eyes, quality, smile) are switched on.
    pub extra_models: bool,
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port_locked: Option<bool>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_with_windows: Option<bool>,
}

/// Every field is optional; only present fields change.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, TS)]
#[ts(export)]
pub struct GlobalSettingsPatch {
    #[ts(optional)]
    pub start_with_windows: Option<bool>,
    #[ts(optional)]
    pub port: Option<u16>,
    #[ts(optional)]
    pub detector_model: Option<DetectorModel>,
    #[ts(optional)]
    pub index_threads: Option<u32>,
    #[ts(optional)]
    pub use_directml: Option<bool>,
    #[ts(optional)]
    pub expose_admin: Option<bool>,
    #[ts(optional)]
    pub extra_models: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ModelsState {
    GalleryOnly,
    Missing,
    Downloading,
    Loading,
    Ready,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ModelFileStatus {
    pub name: String,
    #[ts(type = "number")]
    pub done: u64,
    #[ts(type = "number")]
    pub total: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ModelsStatus {
    pub state: ModelsState,
    pub files: Vec<ModelFileStatus>,
    pub provider: Option<String>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub extras: Option<ExtrasStatus>,
}

/// The extra models: switched on or off, and their download and load progress.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct ExtrasStatus {
    pub enabled: bool,
    pub state: ModelsState,
    pub files: Vec<ModelFileStatus>,
    #[ts(type = "number")]
    pub total_bytes: u64,
    pub error: Option<String>,
}
