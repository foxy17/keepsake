//! `GET /uploads` and `POST /uploads`: a guest adds their own photos to the event.
//!
//! One photo per request, received chunk by chunk into `pending/<random>.part` under the data
//! folder (never the couple's photo folder). Only JPEG and PNG are taken, decided by the first
//! bytes of the content, never the file name; the photo is then decoded with
//! `pf_imaging::decode_oriented`, so guest bytes never reach libheif. A [`PartFile`] guard
//! removes the part file on every way out before the upload is saved, including a request
//! dropped mid-body. The saved upload is `pending/<id>.<ext>` (the bytes exactly as sent) and
//! `pending/<id>.thumb.jpg` for the owner's queue.
//!
//! Uploads hold one slot of the server-wide [`crate::uploads::UploadGate`] for their whole
//! transfer (at most `UPLOADS_IN_FLIGHT_MAX`, one per guest), and on the free link they are
//! turned away while the tunnel is near its request cap.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::extract::multipart::MultipartRejection;
use axum::extract::{Json, Multipart, State};
use axum::http::{HeaderMap, StatusCode};
use pf_core::api::{GuestUploads, LogKind, UploadReceipt, UploadStatus};
use pf_core::config::{
    MAX_DECODE_PIXELS, THUMB_LONG_EDGE, THUMB_QUALITY, TUNNEL_INFLIGHT_SOFT,
    UPLOAD_CHUNK_IDLE_SECS, UPLOAD_FREE_SPACE_MIN, UPLOAD_MIN_BYTES_PER_SEC,
    UPLOAD_SPEED_GRACE_SECS, UPLOADS_PENDING_EVENT_MAX,
};
use pf_core::sources::pending_dir;
use pf_store::{EventRow, NewUpload};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::{invalid, log, log_entry};
use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult, db, now};
use crate::expiry::uploads_open;
use crate::inflight::TunnelBudget;
use crate::state::AppState;
use crate::uploads::{GateBusy, UploadPermit, safe_name, sniff};

/// Bytes [`sniff`] needs to tell a PNG (the longer of the two signatures).
const SNIFF_BYTES: usize = 8;

fn uploads_off() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "uploads_off",
        "Adding photos is not turned on for this album.",
    )
}

fn uploads_closed() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "uploads_closed",
        "Adding photos has closed for this album.",
    )
}

fn upload_limit(n: u32) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "upload_limit",
        format!("You have added the most photos this album allows ({n})."),
    )
}

/// 409 `upload_limit` for the whole event: as many uploads wait for the owner as it takes.
fn event_full() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "upload_limit",
        "This album has as many photos waiting as it can take. Please try again later.",
    )
}

/// 503 `storage_full`: the data folder's disk is nearly full.
fn storage_full() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "storage_full",
        "There is no room for more photos right now.",
    )
}

fn unsupported_type() -> ApiError {
    ApiError::new(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "unsupported_type",
        "Only JPEG and PNG photos can be added.",
    )
}

fn too_large(mb: u32) -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "too_large",
        format!("That photo is larger than {mb} MB."),
    )
}

fn bad_image() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "bad_image",
        "That photo could not be read.",
    )
}

/// 503 `storage`; the cause is logged, not sent.
fn storage(cause: impl std::fmt::Display) -> ApiError {
    tracing::warn!("guest upload not saved: {cause}");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "storage",
        "The photo could not be saved. Please tell the host.",
    )
}

fn no_photo() -> ApiError {
    invalid("Choose a photo to add.")
}

/// Largest photo the event takes, in bytes.
fn max_bytes(event: &EventRow) -> u64 {
    u64::from(event.features.upload_max_mb) * 1024 * 1024
}

/// `GET /uploads`: whether this guest may add photos, and how many are left.
pub(super) async fn info(
    State(state): State<AppState>,
    session: GuestSession,
) -> ApiResult<Json<GuestUploads>> {
    let guest = session.guest.id;
    let event = &session.event;
    let id = event.id;
    let browsing = session.folder_id.is_none() && event.allow_all_photos;
    let hide_weak = event.features.cleanup == pf_core::api::CleanupMode::CollapseHide;
    let (used, receipts) = db(&state, move |s| {
        Ok((
            s.count_guest_uploads(guest)?,
            s.guest_receipts(id, guest, browsing, hide_weak)?,
        ))
    })
    .await?;
    Ok(Json(GuestUploads {
        receipts: (!receipts.is_empty()).then_some(receipts),
        open: uploads_open(event, now()),
        used,
        limit: event.features.upload_max_count,
        max_bytes: max_bytes(event),
    }))
}

/// `POST /uploads`: one photo, as a multipart part named `photo`. The checks run in this order:
/// session, uploads on, uploads open, the free link's budget, the upload slots, the guest's
/// count, the event's waiting uploads (`UPLOADS_PENDING_EVENT_MAX`), the disk's free space
/// (`UPLOAD_FREE_SPACE_MIN`), then the content (type, size, a full decode).
pub(super) async fn receive(
    State(state): State<AppState>,
    session: GuestSession,
    TunnelBudget(budget): TunnelBudget,
    client: ClientInfo,
    headers: HeaderMap,
    multipart: Result<Multipart, MultipartRejection>,
) -> ApiResult<(StatusCode, Json<UploadReceipt>)> {
    let event = &session.event;
    let guest = &session.guest;
    if !event.features.uploads_enabled {
        return Err(uploads_off());
    }
    if !uploads_open(event, now()) {
        return Err(uploads_closed());
    }
    if budget && state.inflight.current() >= TUNNEL_INFLIGHT_SOFT {
        return Err(ApiError::busy(
            "Lots of guests are here right now. Please try again in a moment.",
            5,
        ));
    }
    // Held until the decode and the insert have finished, even if the guest leaves before:
    // it moves into the blocking decode and then into `save`.
    let permit = state
        .upload_gate
        .try_enter(guest.id)
        .map_err(|busy| match busy {
            GateBusy::Guest => ApiError::busy("One photo at a time, please.", 2),
            GateBusy::Server => ApiError::busy(
                "Lots of guests are adding photos right now. Please try again in a moment.",
                5,
            ),
        })?;
    let limit = event.features.upload_max_count;
    let guest_id = guest.id;
    let key = headers
        .get("idempotency-key")
        .map(|h| {
            h.to_str()
                .ok()
                .filter(|k| {
                    (16..=64).contains(&k.len())
                        && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
                .map(str::to_owned)
                .ok_or_else(|| invalid("Invalid upload ID."))
        })
        .transpose()?;
    let event_id = event.id;
    let lookup = key.clone();
    let (used, previous) = db(&state, move |s| {
        let prior = match lookup {
            Some(k) => s.upload_request(event_id, guest_id, &k)?,
            None => None,
        };
        Ok((s.count_guest_uploads(guest_id)?, prior))
    })
    .await?;
    let pending = pending_dir(&state.uploads_dir(), event.id);
    if previous.is_none() {
        if used >= limit {
            return Err(upload_limit(limit));
        }
        // Every correct `/enter` makes a fresh guest with a fresh allowance, so the event and the
        // disk have ceilings of their own, checked before any file is made.
        let waiting = db(&state, move |s| {
            s.count_uploads(event_id, UploadStatus::Pending)
        })
        .await?;
        if waiting >= UPLOADS_PENDING_EVENT_MAX {
            return Err(event_full());
        }
        let room = state.upload_gate.free_space(&state.cfg.data_dir);
        if room.is_some_and(|free| free < UPLOAD_FREE_SPACE_MIN) {
            tracing::warn!("guest upload refused: the data folder's disk has {room:?} bytes free");
            return Err(storage_full());
        }
    }
    let mut multipart = multipart.map_err(|_| no_photo())?;
    let part = match receive_part(&mut multipart, &pending, event, previous).await? {
        Incoming::Saved(id) => {
            return Ok((StatusCode::OK, Json(UploadReceipt { id, used, limit })));
        }
        Incoming::New(part) => part,
    };
    let path = part.file.0.clone();
    let (checked, permit) = tokio::task::spawn_blocking(move || (check_image(&path), permit))
        .await
        .map_err(ApiError::internal)?;
    let checked = checked?;

    let new = NewUpload {
        event_id: event.id,
        guest_id: guest.id,
        guest_name: guest.name.clone(),
        file_name: safe_name(&part.raw_name, part.ext),
        ext: part.ext.to_owned(),
        file_size: part.size,
        width: checked.width,
        height: checked.height,
        created_at: now(),
    };
    // Spawned, so a guest who leaves now cannot stop it between the row and its files.
    let id = tokio::spawn(save(
        state.clone(),
        pending,
        part.file,
        (new, key.map(|k| (k, part.digest))),
        checked.thumb,
        client,
        permit,
    ))
    .await
    .map_err(ApiError::internal)??;
    Ok((
        StatusCode::CREATED,
        Json(UploadReceipt {
            id,
            used: used + 1,
            limit,
        }),
    ))
}

/// Stage the thumbnail before taking the database lock. Only the two renames need the new ID.
async fn save(
    state: AppState,
    pending: PathBuf,
    part: PartFile,
    (new, request): (NewUpload, Option<(String, [u8; 32])>),
    thumb_bytes: Vec<u8>,
    client: ClientInfo,
    permit: UploadPermit,
) -> ApiResult<i64> {
    let store = state.store.clone();
    let row = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let _permit = permit;
        let staged = PartFile(part.0.with_extension("thumb.part"));
        let mut output = std::fs::File::create(&staged.0)?;
        output.write_all(&thumb_bytes)?;
        output.sync_all()?;
        drop(output);
        store.insert_upload_request(new, request, |row| {
            let saved = pending.join(format!("{}.{}", row.id, row.ext));
            let thumb = pending.join(format!("{}.thumb.jpg", row.id));
            std::fs::rename(&part.0, &saved)?;
            if let Err(e) = std::fs::rename(&staged.0, &thumb) {
                remove_quietly(&saved);
                return Err(e);
            }
            Ok(())
        })
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(|e| match e {
        pf_core::Error::Io(cause) => storage(cause),
        other => ApiError::from(other),
    })?;
    let detail = json!({ "upload_id": row.id, "name": row.file_name, "bytes": row.file_size });
    let entry = log_entry(
        row.event_id,
        Some(row.guest_id),
        LogKind::Upload,
        detail,
        &client,
    );
    log(&state, entry).await;
    Ok(row.id)
}

/// A `.part` file being received; removed when dropped (renaming it away first keeps it).
struct PartFile(PathBuf);

impl Drop for PartFile {
    fn drop(&mut self) {
        remove_quietly(&self.0);
    }
}

/// Removes `path`; "not there" is fine, anything else is logged.
fn remove_quietly(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("could not remove {}: {e}", path.display()),
    }
}

enum Incoming {
    Saved(i64),
    New(Received),
}

/// The photo part, received.
struct Received {
    digest: [u8; 32],
    file: PartFile,
    /// The file name the guest's browser sent (unsanitised).
    raw_name: String,
    ext: &'static str,
    size: u64,
}

/// Reads the part named `photo` into `pending/<random>.part`: its first bytes must
/// [`sniff`] as JPEG or PNG (415), and it may not pass the event's size (413). 422 `invalid`
/// when there is no such part or the body cannot be read.
async fn receive_part(
    multipart: &mut Multipart,
    pending: &Path,
    event: &EventRow,
    previous: Option<(i64, [u8; 32])>,
) -> ApiResult<Incoming> {
    let max = max_bytes(event);
    let mut pace = Pace::new();
    while let Some(mut field) = pace.read(multipart.next_field()).await? {
        if field.name() != Some("photo") {
            continue;
        }
        let raw_name = field.file_name().unwrap_or_default().to_owned();
        let mut head = Vec::with_capacity(SNIFF_BYTES);
        // Created once the first bytes have passed the sniff.
        let mut out: Option<(PartFile, tokio::fs::File, &'static str)> = None;
        let mut hash = Sha256::new();
        let mut size = 0u64;
        while let Some(chunk) = pace.read(field.chunk()).await? {
            hash.update(&chunk);
            size += chunk.len() as u64;
            pace.bytes = size;
            if size > max {
                return Err(too_large(event.features.upload_max_mb));
            }
            if previous.is_some() {
                continue;
            }
            match &mut out {
                Some((_, file, _)) => file.write_all(&chunk).await.map_err(storage)?,
                None => {
                    head.extend_from_slice(&chunk);
                    if head.len() >= SNIFF_BYTES {
                        out = Some(start_part(pending, &head).await?);
                    }
                }
            }
        }
        let digest: [u8; 32] = hash.finalize().into();
        if let Some((id, expected)) = previous {
            if expected != digest {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "upload_conflict",
                    "This upload ID belongs to another photo.",
                ));
            }
            return Ok(Incoming::Saved(id));
        }
        // A photo shorter than the longest signature.
        let (file, mut handle, ext) = match out {
            Some(out) => out,
            None => start_part(pending, &head).await?,
        };
        handle.flush().await.map_err(storage)?;
        handle.sync_all().await.map_err(storage)?;
        drop(handle);
        return Ok(Incoming::New(Received {
            digest,
            file,
            raw_name,
            ext,
            size,
        }));
    }
    Err(no_photo())
}

/// How fast a request body arrives: it must not go quiet for `UPLOAD_CHUNK_IDLE_SECS`, and
/// after `UPLOAD_SPEED_GRACE_SECS` its average must stay at `UPLOAD_MIN_BYTES_PER_SEC` or more.
/// Either way a slow or stalled client cannot hold an upload slot.
struct Pace {
    start: tokio::time::Instant,
    /// Photo bytes received so far.
    bytes: u64,
}

impl Pace {
    fn new() -> Self {
        Self {
            start: tokio::time::Instant::now(),
            bytes: 0,
        }
    }

    /// When the next read must have answered: the idle limit, or the moment the average speed
    /// would fall below the minimum, whichever is first.
    fn deadline(&self) -> tokio::time::Instant {
        let idle = tokio::time::Instant::now() + Duration::from_secs(UPLOAD_CHUNK_IDLE_SECS);
        let earned = Duration::from_secs_f64(self.bytes as f64 / UPLOAD_MIN_BYTES_PER_SEC as f64)
            .max(Duration::from_secs(UPLOAD_SPEED_GRACE_SECS));
        idle.min(self.start + earned)
    }

    async fn read<T, E>(
        &self,
        read: impl std::future::Future<Output = Result<T, E>>,
    ) -> ApiResult<T> {
        match tokio::time::timeout_at(self.deadline(), read).await {
            Ok(Ok(v)) => Ok(v),
            Err(_) => Err(ApiError::new(
                StatusCode::REQUEST_TIMEOUT,
                "upload_timeout",
                "The upload timed out. Please try again.",
            )),
            Ok(Err(_)) => Err(invalid(
                "The photo could not be received. Please try again.",
            )),
        }
    }
}

/// Sniffs `head`, then creates the part file (and the pending folder) and writes `head` to it.
async fn start_part(
    pending: &Path,
    head: &[u8],
) -> ApiResult<(PartFile, tokio::fs::File, &'static str)> {
    let ext = sniff(head).ok_or_else(unsupported_type)?;
    tokio::fs::create_dir_all(pending).await.map_err(storage)?;
    let name: [u8; 16] = rand::random();
    let hex: String = name.iter().map(|b| format!("{b:02x}")).collect();
    let part = PartFile(pending.join(format!("{hex}.part")));
    let mut file = tokio::fs::File::create(&part.0).await.map_err(storage)?;
    file.write_all(head).await.map_err(storage)?;
    Ok((part, file, ext))
}

/// What a full decode of the received photo gives.
struct Checked {
    width: u32,
    height: u32,
    /// The 400 px thumbnail for the owner's queue.
    thumb: Vec<u8>,
}

/// Blocking: decodes the photo (JPEG or PNG only; 422 `bad_image` when it cannot be read) and
/// makes its thumbnail.
fn check_image(path: &Path) -> ApiResult<Checked> {
    let bytes = std::fs::read(path).map_err(storage)?;
    let img = pf_imaging::decode_oriented(&bytes, MAX_DECODE_PIXELS).map_err(|_| bad_image())?;
    drop(bytes);
    #[cfg(test)]
    tests::hold_decode(path);
    let small = pf_imaging::resize_long_edge(&img, THUMB_LONG_EDGE);
    let thumb = pf_imaging::encode_derivative(&small, THUMB_QUALITY).map_err(ApiError::internal)?;
    Ok(Checked {
        width: img.width(),
        height: img.height(),
        thumb,
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use axum::Router;
    use axum::body::{Body, Bytes};
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::api::{EventFeaturesPatch, EventStatus, LogKind};
    use pf_core::config::TUNNEL_INFLIGHT_SOFT;
    use pf_core::types::GuestId;
    use pf_store::{EventRow, EventUpdate, LogFilter};

    use crate::error::now;
    use crate::testing::{SeedPhoto, TestApp, body_json, call, test_app};

    const BOUNDARY: &str = "keepsake-test-boundary";

    /// A decode held by a test: `started` is signalled once the photo is decoded, and the
    /// decode returns when `release` is signalled (or dropped).
    struct Hold {
        started: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    }

    type Holds = std::sync::Mutex<std::collections::HashMap<PathBuf, Hold>>;

    /// Decodes to hold, by pending folder (each test app has its own).
    static HOLDS: std::sync::LazyLock<Holds> = std::sync::LazyLock::new(Default::default);

    /// Called by `check_image` after the decode: waits there if a test holds this folder.
    pub(super) fn hold_decode(path: &Path) {
        let Some(dir) = path.parent() else {
            return;
        };
        let hold = HOLDS.lock().unwrap().remove(dir);
        if let Some(hold) = hold {
            let _ = hold.started.send(());
            let _ = hold.release.recv();
        }
    }

    /// A real `w` x `h` JPEG: red on the left, a blue square on the right.
    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut raw = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let px = if x > w / 2 && y < h / 2 {
                    [0, 0, 200]
                } else {
                    [200, 20, 20]
                };
                raw.extend_from_slice(&px);
            }
        }
        let img = pf_imaging::RgbImage::from_raw(w, h, raw).unwrap();
        pf_imaging::encode_jpeg(&img, 90).unwrap()
    }

    /// The multipart body of one `photo` part named `name`.
    fn form(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut body = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"photo\"; \
             filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        body
    }

    fn post(uri: &str, cookie: &str, body: Body) -> Request<Body> {
        Request::post(uri)
            .header(header::COOKIE, cookie)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(body)
            .unwrap()
    }

    /// `POST /e/<slug>/api/uploads` with one photo.
    async fn upload(
        router: &Router,
        slug: &str,
        cookie: &str,
        name: &str,
        bytes: &[u8],
    ) -> Response {
        let uri = format!("/e/{slug}/api/uploads");
        call(router, post(&uri, cookie, Body::from(form(name, bytes)))).await
    }

    fn set_features(app: &TestApp, ev: &EventRow, features: EventFeaturesPatch) {
        let u = EventUpdate {
            features: Some(features),
            ..Default::default()
        };
        app.state.store.update_event(ev.id, u).unwrap();
    }

    fn uploads_on() -> EventFeaturesPatch {
        EventFeaturesPatch {
            uploads_enabled: Some(true),
            ..Default::default()
        }
    }

    /// The "Alpha" event (one seeded photo) with uploads on, and a guest named "Asha".
    async fn alpha() -> (TestApp, EventRow, String, GuestId) {
        let app = test_app().await;
        let seed = SeedPhoto {
            rel_path: "r1.png",
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Alpha", "alpha", &[seed]).await;
        set_features(&app, &ev, uploads_on());
        let (cookie, guest) = guest(&app, "Asha").await;
        (app, ev, cookie, guest)
    }

    /// A new guest of "alpha": their cookie and id.
    async fn guest(app: &TestApp, name: &str) -> (String, GuestId) {
        let cookie = app.guest_cookie("alpha", name).await;
        let ev = app.state.store.get_event_by_slug("alpha").unwrap().unwrap();
        let id = app
            .state
            .store
            .list_guests(Some(ev.id))
            .unwrap()
            .into_iter()
            .map(|g| g.guest)
            .filter(|g| g.name == name)
            .map(|g| g.id)
            .max()
            .unwrap();
        (cookie, id)
    }

    fn pending(app: &TestApp, ev: &EventRow) -> PathBuf {
        pf_core::sources::pending_dir(&app.state.uploads_dir(), ev.id)
    }

    /// The names in `dir`, sorted (none when it does not exist).
    fn names_in(dir: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Every file under `dir`, recursively, with its size.
    fn walk(dir: &Path) -> Vec<(PathBuf, u64)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in entries {
                let e = e.unwrap();
                let meta = e.metadata().unwrap();
                if meta.is_dir() {
                    stack.push(e.path());
                } else {
                    out.push((e.path(), meta.len()));
                }
            }
        }
        out.sort();
        out
    }

    async fn assert_refused(resp: Response, status: StatusCode, code: &str, message: &str) {
        assert_eq!(resp.status(), status, "{code}");
        let body = body_json(resp).await;
        assert_eq!(body["error"], code, "{body}");
        assert_eq!(body["message"], message, "{body}");
    }

    #[tokio::test]
    async fn upload_routes_need_a_session() {
        let app = test_app().await;
        let photo = SeedPhoto {
            rel_path: "a.png",
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Alpha", "pw", &[photo]).await;
        let uri = format!("/e/{}/api/uploads", ev.slug);
        for router in [&app.local, &app.public] {
            let get = Request::get(&uri).body(Body::empty()).unwrap();
            let post = post(&uri, "", Body::from(form("a.jpg", b"not really")));
            for req in [get, post] {
                let what = format!("{} {}", req.method(), req.uri());
                let resp = call(router, req).await;
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{what}");
                assert_eq!(body_json(resp).await["error"], "unauthorized", "{what}");
            }
        }
    }

    #[tokio::test]
    async fn a_replay_checks_the_bytes_without_creating_a_part_file() {
        use axum::extract::{FromRequest, Multipart};
        use sha2::{Digest, Sha256};
        let (_app, ev, cookie, _) = alpha().await;
        let bytes = jpeg(64, 64);
        let req = post(
            "/e/alpha/api/uploads",
            &cookie,
            Body::from(form("again.jpg", &bytes)),
        );
        let mut body = Multipart::from_request(req, &()).await.unwrap();
        let not_a_directory = Path::new(&ev.photo_dir).join("r1.png");
        assert!(not_a_directory.is_file());
        let prior = Some((42, Sha256::digest(&bytes).into()));
        let result = super::receive_part(&mut body, &not_a_directory, &ev, prior)
            .await
            .unwrap();
        assert!(matches!(result, super::Incoming::Saved(42)));
    }

    #[tokio::test]
    async fn lost_last_receipt_does_not_duplicate_a_file_or_charge_another_slot() {
        let (app, ev, cookie, guest_id) = alpha().await;
        set_features(
            &app,
            &ev,
            EventFeaturesPatch {
                upload_max_count: Some(1),
                ..uploads_on()
            },
        );
        let send = |who: &str, data: &[u8]| {
            let mut req = post(
                "/e/alpha/api/uploads",
                who,
                Body::from(form("same.jpg", data)),
            );
            req.headers_mut()
                .insert("idempotency-key", "request-12345678".parse().unwrap());
            call(&app.public, req)
        };
        let bytes = jpeg(100, 120);
        let first = send(&cookie, &bytes).await;
        assert_eq!(first.status(), StatusCode::CREATED);
        let saved = body_json(first).await;
        app.state.upload_gate.set_free_space(|_| Some(0));
        let (one, two) = tokio::join!(send(&cookie, &bytes), send(&cookie, &bytes));
        for response in [one, two] {
            match response.status() {
                StatusCode::OK => assert_eq!(body_json(response).await, saved),
                StatusCode::TOO_MANY_REQUESTS => {
                    assert_eq!(body_json(send(&cookie, &bytes).await).await, saved)
                }
                other => panic!("unexpected retry response: {other}"),
            }
        }
        assert_eq!(
            send(&cookie, &jpeg(120, 100)).await.status(),
            StatusCode::CONFLICT
        );
        assert_eq!(app.state.store.count_guest_uploads(guest_id).unwrap(), 1);
        assert_eq!(names_in(&pending(&app, &ev)).len(), 2);
        app.state.upload_gate.set_free_space(|_| None);
        let (other, _) = guest(&app, "Other").await;
        assert_eq!(send(&other, &bytes).await.status(), StatusCode::CREATED);
    }

    #[tokio::test]
    async fn a_photo_lands_in_pending() {
        let (app, ev, cookie, guest) = alpha().await;
        let before = walk(Path::new(&ev.photo_dir));
        let bytes = jpeg(640, 480);
        let resp = upload(&app.public, "alpha", &cookie, "IMG_0001.JPG", &bytes).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let receipt = body_json(resp).await;
        assert_eq!(receipt["used"], 1);
        assert_eq!(receipt["limit"], 50);
        let id = receipt["id"].as_i64().unwrap();

        let dir = pending(&app, &ev);
        assert_eq!(std::fs::read(dir.join(format!("{id}.jpg"))).unwrap(), bytes);
        let thumb = std::fs::read(dir.join(format!("{id}.thumb.jpg"))).unwrap();
        let small = pf_imaging::decode_oriented(&thumb, u64::MAX).unwrap();
        assert_eq!(small.dimensions(), (400, 300));
        assert_eq!(
            names_in(&dir),
            [format!("{id}.jpg"), format!("{id}.thumb.jpg")]
        );

        let row = app.state.store.get_upload(ev.id, id).unwrap().unwrap();
        assert_eq!(row.guest_id, guest);
        assert_eq!(row.guest_name, "Asha");
        assert_eq!(row.file_name, "IMG_0001.jpg");
        assert_eq!(
            (row.ext.as_str(), row.file_size),
            ("jpg", bytes.len() as u64)
        );
        assert_eq!((row.width, row.height), (640, 480));

        let log = app
            .state
            .store
            .query_log(&LogFilter {
                event_id: Some(ev.id),
                guest_id: Some(guest),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        let entry = log.iter().find(|l| l.kind == LogKind::Upload).unwrap();
        assert_eq!(entry.detail["upload_id"], id);
        assert_eq!(entry.detail["name"], "IMG_0001.jpg");
        assert_eq!(entry.detail["bytes"], bytes.len());

        assert_eq!(
            walk(Path::new(&ev.photo_dir)),
            before,
            "photo folder untouched"
        );
        assert_eq!(app.state.upload_gate.in_flight(), 0);

        // A PNG is kept as a PNG.
        let png_path = app.dir.path().join("shot.png");
        pf_core::testing::write_color_png(&png_path, 30, 20, [9, 9, 9], [200, 0, 0]);
        let png = std::fs::read(&png_path).unwrap();
        let resp = upload(&app.local, "alpha", &cookie, "screen shot.png", &png).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let receipt = body_json(resp).await;
        assert_eq!(receipt["used"], 2);
        let id = receipt["id"].as_i64().unwrap();
        assert_eq!(std::fs::read(dir.join(format!("{id}.png"))).unwrap(), png);
        let row = app.state.store.get_upload(ev.id, id).unwrap().unwrap();
        assert_eq!(row.file_name, "screen shot.png");
    }

    #[tokio::test]
    async fn content_decides_the_type_not_the_name() {
        let (app, ev, cookie, _) = alpha().await;
        let dir = pending(&app, &ev);
        let mut heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec();
        heic.resize(4096, 7);
        let mut mp4 = b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41".to_vec();
        mp4.resize(64 * 1024, 1);
        for (name, bytes) in [
            ("a.jpg", &heic),
            ("IMG_1.HEIC", &heic),
            ("clip.mp4", &mp4),
            ("clip.jpg", &mp4),
            ("tiny.jpg", &vec![0xFF, 0xD8]),
            ("empty.jpg", &Vec::new()),
        ] {
            let resp = upload(&app.public, "alpha", &cookie, name, bytes).await;
            assert_refused(
                resp,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_type",
                "Only JPEG and PNG photos can be added.",
            )
            .await;
            assert!(names_in(&dir).is_empty(), "{name}: {:?}", names_in(&dir));
        }

        let bytes = jpeg(32, 24);
        let resp = upload(&app.public, "alpha", &cookie, "a.heic", &bytes).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let id = body_json(resp).await["id"].as_i64().unwrap();
        let row = app.state.store.get_upload(ev.id, id).unwrap().unwrap();
        assert_eq!((row.ext.as_str(), row.file_name.as_str()), ("jpg", "a.jpg"));
        assert_eq!(std::fs::read(dir.join(format!("{id}.jpg"))).unwrap(), bytes);
    }

    #[tokio::test]
    async fn a_broken_image_is_refused() {
        let (app, ev, cookie, guest) = alpha().await;
        let mut junk = vec![0xFF, 0xD8, 0xFF, 0xE0];
        junk.extend((0..50_000u32).map(|i| (i * 7 % 251) as u8));
        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &junk).await;
        assert_refused(
            resp,
            StatusCode::UNPROCESSABLE_ENTITY,
            "bad_image",
            "That photo could not be read.",
        )
        .await;
        assert!(names_in(&pending(&app, &ev)).is_empty());
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);

        // A part named something else, or no multipart at all, is 422 `invalid`.
        let other = form("a.jpg", &jpeg(8, 8)).to_vec();
        let other = String::from_utf8_lossy(&other).replace("name=\"photo\"", "name=\"file\"");
        let resp = call(
            &app.public,
            post(
                "/e/alpha/api/uploads",
                &cookie,
                Body::from(other.into_bytes()),
            ),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body_json(resp).await["error"], "invalid");
        let resp = call(
            &app.public,
            Request::post("/e/alpha/api/uploads")
                .header(header::COOKIE, &cookie)
                .body(Body::from("x"))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body_json(resp).await["error"], "invalid");
        assert!(names_in(&pending(&app, &ev)).is_empty());
    }

    #[tokio::test]
    async fn uploads_obey_the_event_settings() {
        let (app, ev, cookie, guest) = alpha().await;
        let photo = jpeg(16, 16);
        let send = |cookie: String| {
            let (app, photo) = (&app, &photo);
            async move { upload(&app.public, "alpha", &cookie, "a.jpg", photo).await }
        };

        set_features(
            &app,
            &ev,
            EventFeaturesPatch {
                uploads_enabled: Some(false),
                ..Default::default()
            },
        );
        assert_refused(
            send(cookie.clone()).await,
            StatusCode::FORBIDDEN,
            "uploads_off",
            "Adding photos is not turned on for this album.",
        )
        .await;
        set_features(&app, &ev, uploads_on());

        let closed = |until| EventFeaturesPatch {
            uploads_until: Some(until),
            ..Default::default()
        };
        set_features(&app, &ev, closed(Some(now() - 1)));
        assert_refused(
            send(cookie.clone()).await,
            StatusCode::FORBIDDEN,
            "uploads_closed",
            "Adding photos has closed for this album.",
        )
        .await;
        set_features(&app, &ev, closed(None));

        let status = |s| EventUpdate {
            status: Some(s),
            ..Default::default()
        };
        app.state
            .store
            .update_event(ev.id, status(EventStatus::Locked))
            .unwrap();
        assert_refused(
            send(cookie.clone()).await,
            StatusCode::FORBIDDEN,
            "uploads_closed",
            "Adding photos has closed for this album.",
        )
        .await;
        app.state
            .store
            .update_event(ev.id, status(EventStatus::Open))
            .unwrap();

        set_features(
            &app,
            &ev,
            EventFeaturesPatch {
                upload_max_count: Some(2),
                ..Default::default()
            },
        );
        let first = send(cookie.clone()).await;
        assert_eq!(first.status(), StatusCode::CREATED);
        let first = body_json(first).await["id"].as_i64().unwrap();
        let second = body_json(send(cookie.clone()).await).await;
        assert_eq!(
            (second["used"].as_u64(), second["limit"].as_u64()),
            (Some(2), Some(2))
        );
        assert_refused(
            send(cookie.clone()).await,
            StatusCode::CONFLICT,
            "upload_limit",
            "You have added the most photos this album allows (2).",
        )
        .await;
        assert!(
            app.state
                .store
                .decide_upload(ev.id, first, None, now())
                .unwrap()
        );
        let resp = send(cookie.clone()).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 2);

        set_features(
            &app,
            &ev,
            EventFeaturesPatch {
                upload_max_mb: Some(1),
                ..Default::default()
            },
        );
        let (other, _) = self::guest(&app, "Ravi").await;
        let before = names_in(&pending(&app, &ev));
        let mut big = vec![0xFF, 0xD8, 0xFF, 0xE0];
        big.resize(1024 * 1024 * 3 / 2, 0);
        let resp = upload(&app.public, "alpha", &other, "big.jpg", &big).await;
        assert_refused(
            resp,
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            "That photo is larger than 1 MB.",
        )
        .await;
        assert_eq!(names_in(&pending(&app, &ev)), before, "no part file left");
    }

    #[tokio::test]
    async fn the_upload_route_has_its_own_body_limit() {
        let (app, ev, cookie, _) = alpha().await;
        let mut body = vec![0xFF, 0xD8, 0xFF, 0xE0];
        body.resize(13 * 1024 * 1024, 0);
        let resp = upload(&app.local, "alpha", &cookie, "big.jpg", &body).await;
        assert_refused(
            resp,
            StatusCode::UNPROCESSABLE_ENTITY,
            "bad_image",
            "That photo could not be read.",
        )
        .await;
        assert!(names_in(&pending(&app, &ev)).is_empty());

        // Every other route keeps the 12 MB limit. The selfie handler reports any body it
        // cannot read as 422 `invalid` (not 413), so the limit shows in the message: 13 MB
        // stops while the `photo` part is skipped, 11 MB is read through to "no selfie part".
        let selfie = |len: usize| {
            let mut body = vec![0xFF, 0xD8, 0xFF, 0xE0];
            body.resize(len, 0);
            Request::post("/e/alpha/api/selfie")
                .header(header::COOKIE, &cookie)
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(Body::from(form("big.jpg", &body)))
                .unwrap()
        };
        let resp = call(&app.local, selfie(13 * 1024 * 1024)).await;
        assert_refused(
            resp,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "The upload could not be read.",
        )
        .await;
        let resp = call(&app.local, selfie(11 * 1024 * 1024)).await;
        assert_refused(
            resp,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "Upload a photo as `selfie`.",
        )
        .await;
    }

    #[tokio::test]
    async fn one_at_a_time_per_guest_and_four_in_all() {
        let (app, ev, cookie, guest) = alpha().await;
        let photo = jpeg(16, 16);
        let gate = &app.state.upload_gate;
        let others: Vec<_> = (9001..9005).map(|g| gate.try_enter(g).unwrap()).collect();
        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &photo).await;
        assert_eq!(resp.headers()[header::RETRY_AFTER], "5");
        assert_refused(
            resp,
            StatusCode::TOO_MANY_REQUESTS,
            "busy",
            "Lots of guests are adding photos right now. Please try again in a moment.",
        )
        .await;
        drop(others);

        let mine = gate.try_enter(guest).unwrap();
        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &photo).await;
        assert_eq!(resp.headers()[header::RETRY_AFTER], "2");
        assert_refused(
            resp,
            StatusCode::TOO_MANY_REQUESTS,
            "busy",
            "One photo at a time, please.",
        )
        .await;
        assert!(names_in(&pending(&app, &ev)).is_empty());
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);
        drop(mine);

        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &photo).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        assert_eq!(gate.in_flight(), 0);
    }

    #[tokio::test]
    async fn a_dropped_upload_leaves_nothing_behind() {
        let (app, ev, cookie, guest) = alpha().await;
        let mut first = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"photo\"; \
             filename=\"a.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
        )
        .into_bytes();
        first.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
        first.resize(first.len() + 200 * 1024, 0);
        let chunks: Vec<Result<Bytes, std::io::Error>> = vec![
            Ok(Bytes::from(first)),
            Err(std::io::Error::other("signal lost")),
        ];
        let body = Body::from_stream(futures_util::stream::iter(chunks));
        let resp = call(&app.public, post("/e/alpha/api/uploads", &cookie, body)).await;
        assert!(resp.status().is_client_error(), "{}", resp.status());
        drop(resp);
        assert!(
            names_in(&pending(&app, &ev)).is_empty(),
            "{:?}",
            names_in(&pending(&app, &ev))
        );
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);
        assert_eq!(app.state.upload_gate.in_flight(), 0);

        // The handler dropped mid-body (the client went away): the guard cleans up too.
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<Bytes, std::io::Error>>();
        let stream = futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        });
        let mut head = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"photo\"; \
             filename=\"a.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
        )
        .into_bytes();
        head.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
        head.resize(head.len() + 200 * 1024, 0);
        tx.send(Ok(Bytes::from(head))).unwrap();
        let req = post("/e/alpha/api/uploads", &cookie, Body::from_stream(stream));
        let router = app.public.clone();
        let task = tokio::spawn(async move { call(&router, req).await });
        let dir = pending(&app, &ev);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !names_in(&dir).iter().any(|n| n.ends_with(".part")) {
            assert!(
                std::time::Instant::now() < deadline,
                "no part file appeared"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(app.state.upload_gate.in_flight(), 1);
        task.abort();
        let _ = task.await;
        drop(tx);
        assert!(names_in(&dir).is_empty(), "{:?}", names_in(&dir));
        assert_eq!(app.state.upload_gate.in_flight(), 0);
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);
    }

    /// A guest who leaves during the decode keeps their slot (and the server's) until the
    /// decode ends, so dropped requests cannot pile up decodes.
    #[tokio::test]
    async fn the_slot_is_held_until_an_abandoned_decode_ends() {
        let (app, ev, cookie, guest) = alpha().await;
        let dir = pending(&app, &ev);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        HOLDS.lock().unwrap().insert(
            dir.clone(),
            Hold {
                started: started_tx,
                release: release_rx,
            },
        );
        let photo = jpeg(64, 48);
        let req = post(
            "/e/alpha/api/uploads",
            &cookie,
            Body::from(form("a.jpg", &photo)),
        );
        let router = app.public.clone();
        let task = tokio::spawn(async move { call(&router, req).await });
        tokio::task::spawn_blocking(move || {
            started_rx.recv_timeout(std::time::Duration::from_secs(10))
        })
        .await
        .unwrap()
        .expect("the decode started");
        let gate = &app.state.upload_gate;
        assert_eq!(gate.in_flight(), 1);
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(gate.in_flight(), 1, "held while the decode runs");
        let resp = upload(&app.public, "alpha", &cookie, "b.jpg", &photo).await;
        assert_refused(
            resp,
            StatusCode::TOO_MANY_REQUESTS,
            "busy",
            "One photo at a time, please.",
        )
        .await;

        release_tx.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while gate.in_flight() != 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "the slot was never freed"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(names_in(&dir).is_empty(), "{:?}", names_in(&dir));
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);
        let resp = upload(&app.public, "alpha", &cookie, "b.jpg", &photo).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    #[tokio::test]
    async fn info_reports_the_guests_allowance() {
        let (app, ev, cookie, _) = alpha().await;
        let get = |cookie: &str| {
            Request::get("/e/alpha/api/uploads")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap()
        };
        let info = body_json(call(&app.public, get(&cookie)).await).await;
        assert_eq!(info["open"], true);
        assert_eq!(info["used"], 0);
        assert_eq!(info["limit"], 50);
        assert_eq!(info["max_bytes"], 40u64 * 1024 * 1024);

        set_features(
            &app,
            &ev,
            EventFeaturesPatch {
                upload_max_count: Some(7),
                upload_max_mb: Some(3),
                ..Default::default()
            },
        );
        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &jpeg(8, 8)).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let info = body_json(call(&app.public, get(&cookie)).await).await;
        assert_eq!(info["used"], 1);
        assert_eq!(info["limit"], 7);
        assert_eq!(info["receipts"][0]["name"], "a.jpg");
        assert_eq!(info["receipts"][0]["status"], "pending");
        assert_eq!(info["receipts"][0]["visible"], false);
        let (other, _) = guest(&app, "Second guest").await;
        assert!(body_json(call(&app.public, get(&other)).await).await["receipts"].is_null());
        assert_eq!(info["max_bytes"], 3u64 * 1024 * 1024);
        let upload_id = info["receipts"][0]["id"].as_i64().unwrap();
        let store = &app.state.store;
        assert!(
            store
                .decide_upload(ev.id, upload_id, Some("r1.png"), now())
                .unwrap()
        );
        let approved = body_json(call(&app.public, get(&cookie)).await).await;
        assert_eq!(approved["receipts"][0]["status"], "approved");
        assert_eq!(approved["receipts"][0]["visible"], true);
        let photo = store.list_shared_photo_ids(ev.id).unwrap()[0];
        store.set_all_hidden(ev.id, &[photo], true).unwrap();
        let hidden = body_json(call(&app.public, get(&cookie)).await).await;
        assert_eq!(hidden["receipts"][0]["visible"], false);

        set_features(
            &app,
            &ev,
            EventFeaturesPatch {
                uploads_until: Some(Some(now() - 1)),
                ..Default::default()
            },
        );
        let info = body_json(call(&app.public, get(&cookie)).await).await;
        assert_eq!(info["open"], false);
        assert_eq!(info["used"], 1);
    }

    #[tokio::test]
    async fn uploads_are_refused_at_the_soft_limit_on_the_free_link() {
        let (app, _ev, cookie, _) = alpha().await;
        app.state
            .tunnel
            .start(app.state.cfg.public_port)
            .await
            .unwrap();
        let _guards: Vec<_> = (0..TUNNEL_INFLIGHT_SOFT)
            .map(|_| app.state.inflight.enter())
            .collect();
        let photo = jpeg(16, 16);
        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &photo).await;
        assert_eq!(resp.headers()[header::RETRY_AFTER], "5");
        assert_refused(
            resp,
            StatusCode::TOO_MANY_REQUESTS,
            "busy",
            "Lots of guests are here right now. Please try again in a moment.",
        )
        .await;
        let resp = upload(&app.local, "alpha", &cookie, "a.jpg", &photo).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    /// Adds `n` pending uploads by `guest` straight to the store.
    fn waiting(app: &TestApp, ev: &EventRow, guest: GuestId, n: u32) {
        for i in 0..n {
            app.state
                .store
                .insert_upload(pf_store::NewUpload {
                    event_id: ev.id,
                    guest_id: guest,
                    guest_name: "Someone".into(),
                    file_name: format!("{i}.jpg"),
                    ext: "jpg".into(),
                    file_size: 10,
                    width: 8,
                    height: 8,
                    created_at: now(),
                })
                .unwrap();
        }
    }

    /// Every correct `/enter` makes a fresh guest with a fresh allowance, so the event as a
    /// whole has a ceiling too.
    #[tokio::test]
    async fn the_event_takes_at_most_500_waiting_uploads() {
        let (app, ev, cookie, _) = alpha().await;
        let (_, other) = guest(&app, "Someone").await;
        waiting(
            &app,
            &ev,
            other,
            pf_core::config::UPLOADS_PENDING_EVENT_MAX - 1,
        );
        let photo = jpeg(16, 16);
        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &photo).await;
        assert_eq!(resp.status(), StatusCode::CREATED, "the 500th is taken");
        let before = names_in(&pending(&app, &ev));
        assert_refused(
            upload(&app.public, "alpha", &cookie, "b.jpg", &photo).await,
            StatusCode::CONFLICT,
            "upload_limit",
            "This album has as many photos waiting as it can take. Please try again later.",
        )
        .await;
        assert_eq!(
            names_in(&pending(&app, &ev)),
            before,
            "no part file was made"
        );
        assert_eq!(app.state.upload_gate.in_flight(), 0);
    }

    #[tokio::test]
    async fn uploads_stop_while_the_data_folder_is_nearly_full() {
        let (app, ev, cookie, guest) = alpha().await;
        let photo = jpeg(16, 16);
        app.state
            .upload_gate
            .set_free_space(|_| Some(pf_core::config::UPLOAD_FREE_SPACE_MIN - 1));
        assert_refused(
            upload(&app.public, "alpha", &cookie, "a.jpg", &photo).await,
            StatusCode::SERVICE_UNAVAILABLE,
            "storage_full",
            "There is no room for more photos right now.",
        )
        .await;
        assert!(names_in(&pending(&app, &ev)).is_empty(), "no part file");
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);
        assert_eq!(app.state.upload_gate.in_flight(), 0);

        // Room again, or a disk that cannot say: taken.
        app.state
            .upload_gate
            .set_free_space(|_| Some(pf_core::config::UPLOAD_FREE_SPACE_MIN));
        let resp = upload(&app.public, "alpha", &cookie, "a.jpg", &photo).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        app.state.upload_gate.set_free_space(|_| None);
        let resp = upload(&app.public, "alpha", &cookie, "b.jpg", &photo).await;
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    /// The real check reads the disk the data folder is on.
    #[test]
    fn free_space_is_read_from_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let free = crate::uploads::free_space(dir.path()).expect("a size");
        assert!(free > 0);
        assert_eq!(
            crate::uploads::free_space(&dir.path().join("missing")),
            None
        );
    }

    /// A guest whose bytes stop coming gives the slot back after `UPLOAD_CHUNK_IDLE_SECS`
    /// without a chunk, even when what it sent so far earned more time at the minimum speed
    /// (2 MiB is two minutes at 16 KiB/s).
    #[tokio::test(start_paused = true)]
    async fn a_stalled_upload_frees_its_slot() {
        let (app, ev, cookie, guest) = alpha().await;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<Bytes, std::io::Error>>();
        let stream = futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        });
        let mut head = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"photo\"; \
             filename=\"a.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
        )
        .into_bytes();
        head.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
        head.resize(head.len() + 2 * 1024 * 1024, 0);
        tx.send(Ok(Bytes::from(head))).unwrap();
        let req = post("/e/alpha/api/uploads", &cookie, Body::from_stream(stream));
        let router = app.public.clone();
        let task = tokio::spawn(async move { call(&router, req).await });
        let dir = pending(&app, &ev);
        // Time stands still here unless every task waits, so the part file appears long before
        // the idle limit (and if it did not, the end state below is the same).
        while !task.is_finished() && !names_in(&dir).iter().any(|n| n.ends_with(".part")) {
            tokio::task::yield_now().await;
        }
        let limit = std::time::Duration::from_secs(pf_core::config::UPLOAD_CHUNK_IDLE_SECS + 1);
        let resp = tokio::time::timeout(limit, task)
            .await
            .expect("the request ends at the idle limit")
            .unwrap();
        assert_refused(
            resp,
            StatusCode::REQUEST_TIMEOUT,
            "upload_timeout",
            "The upload timed out. Please try again.",
        )
        .await;
        assert_eq!(app.state.upload_gate.in_flight(), 0);
        assert!(names_in(&dir).is_empty(), "{:?}", names_in(&dir));
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);
        drop(tx);
    }

    /// A client that sends one byte just inside the idle limit, again and again, is cut off once
    /// its average falls below `UPLOAD_MIN_BYTES_PER_SEC` after the grace period.
    #[tokio::test(start_paused = true)]
    async fn a_trickling_upload_is_cut_off() {
        use pf_core::config::{
            UPLOAD_CHUNK_IDLE_SECS, UPLOAD_MIN_BYTES_PER_SEC, UPLOAD_SPEED_GRACE_SECS,
        };
        let (app, ev, cookie, guest) = alpha().await;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<Bytes, std::io::Error>>();
        let stream = futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        });
        let mut head = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"photo\"; \
             filename=\"a.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
        )
        .into_bytes();
        head.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
        head.resize(head.len() + 64 * 1024, 0);
        tx.send(Ok(Bytes::from(head))).unwrap();
        let req = post("/e/alpha/api/uploads", &cookie, Body::from_stream(stream));
        let router = app.public.clone();
        let started = tokio::time::Instant::now();
        let task = tokio::spawn(async move { call(&router, req).await });
        // One byte every `UPLOAD_CHUNK_IDLE_SECS - 1` seconds: never idle for long enough.
        let trickle = tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(UPLOAD_CHUNK_IDLE_SECS - 1))
                    .await;
                if tx.send(Ok(Bytes::from_static(&[0]))).is_err() {
                    break;
                }
            }
        });
        // 64 KiB at 16 KiB/s is 4 s of credit: the grace period decides, so the request ends
        // within the grace period plus one trickle step.
        let limit =
            std::time::Duration::from_secs(UPLOAD_SPEED_GRACE_SECS + UPLOAD_CHUNK_IDLE_SECS);
        const { assert!(64 * 1024 / UPLOAD_MIN_BYTES_PER_SEC < UPLOAD_SPEED_GRACE_SECS) };
        let resp = tokio::time::timeout(limit, task)
            .await
            .expect("a trickle is cut off")
            .unwrap();
        assert!(
            started.elapsed() >= std::time::Duration::from_secs(UPLOAD_SPEED_GRACE_SECS),
            "not before the grace period: {:?}",
            started.elapsed()
        );
        assert_refused(
            resp,
            StatusCode::REQUEST_TIMEOUT,
            "upload_timeout",
            "The upload timed out. Please try again.",
        )
        .await;
        assert_eq!(app.state.upload_gate.in_flight(), 0);
        let dir = pending(&app, &ev);
        assert!(names_in(&dir).is_empty(), "{:?}", names_in(&dir));
        assert_eq!(app.state.store.count_guest_uploads(guest).unwrap(), 0);
        trickle.abort();
    }
}
