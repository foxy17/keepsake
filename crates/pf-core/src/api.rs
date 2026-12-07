//! HTTP DTOs. TypeScript copies are generated into `web/shared/src/generated` by `cargo test`.
//!
//! Every `i64`/`u64` is exported to TypeScript as `number` (never `bigint`). `Option` fields
//! serialize as `null`, except `EventPatch::cover_photo_id`, which is omitted when absent so
//! that a serialized patch never reads back as "clear the cover". Fields of the two patch types
//! are optional (`?:`) in TypeScript so a client sends only what it changes.

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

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
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct EventPublic {
    pub slug: String,
    pub name: String,
    pub has_cover: bool,
    pub theme: Theme,
    pub status: EventStatus,
    pub require_contact: bool,
    pub allow_all_photos: bool,
    pub download_mode: DownloadMode,
    pub session: Option<GuestSessionInfo>,
    /// Goes up when the event's thumbnails and previews are rebuilt. The server always sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub derivative_rev: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct EnterRequest {
    pub name: String,
    pub contact: Option<String>,
    pub password: String,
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
    Mine,
    All,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotosQuery {
    pub scope: Scope,
    pub offset: Option<u32>,
    pub limit: Option<u32>,
    pub adjust: Option<i8>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoItem {
    #[ts(type = "number")]
    pub id: i64,
    pub width: u32,
    pub height: u32,
    pub score: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoPage {
    pub items: Vec<PhotoItem>,
    pub total: u32,
    pub next_offset: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct PhotoIds {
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

// ---------------------------------------------------------------- admin

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct AdminState {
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
    pub require_contact: bool,
    #[ts(type = "number")]
    pub created_at: i64,
    pub theme: Theme,
    pub photo_count: u32,
    pub face_count: u32,
    pub guest_count: u32,
    /// Photos not shared with guests (`photo_count` still counts every indexed photo).
    pub excluded_count: u32,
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
    pub require_contact: Option<bool>,
    #[ts(optional)]
    pub theme: Option<Theme>,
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
    pub contact: Option<String>,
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
}

/// `detail` by kind: `enter` `{}` · `enter_failed` `{"name": "..."}` · `search` `{"matches": n}` ·
/// `view` `{"photo_id": n}` · `download` `{"photo_id": n, "mode": "originals"}` ·
/// `zip` `{"count": n, "mode": "originals"}`.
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
    pub contact: Option<String>,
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

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, TS)]
#[ts(export)]
pub struct GlobalSettings {
    pub port: u16,
    pub data_dir: String,
    pub detector_model: DetectorModel,
    pub index_threads: u32,
    pub use_directml: bool,
    pub expose_admin: bool,
}

/// Every field is optional; only present fields change.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, TS)]
#[ts(export)]
pub struct GlobalSettingsPatch {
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
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ModelsState {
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
}
