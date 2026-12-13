//! The owner's queue of guest uploads: list, thumbnails, approve or reject, export.
//!
//! Approving moves the pending file into the event's approved uploads folder in the data folder
//! (`approved/<guest id>-<name>/<upload id>-<file name>`) and asks the indexer to pick it up
//! once nothing else runs on the event; rejecting deletes the file. Each upload is decided once.
//! Export copies approved files to a folder the owner names, as
//! `Guest uploads/<guest name>/<file name>`, without overwriting anything. Nothing here writes
//! to the couple's photo folder.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

use axum::extract::{Json, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use pf_core::api::{
    UploadAdmin, UploadDecision, UploadDecisionRequest, UploadExport, UploadExportRequest,
    UploadPage, UploadStatus,
};
use pf_core::config::{PAGE_DEFAULT, PAGE_MAX, UPLOAD_PREFIX};
use pf_core::sources::{approved_dir, pending_dir, resolve};
use pf_core::types::EventId;
use pf_store::UploadRow;
use serde::Deserialize;

use super::events::check_folder;
use super::{ApiJson, ApiPath, ApiQuery, event_op_lock, invalid, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;
use crate::uploads::{GUEST_UPLOADS_DIR, approved_path, safe_guest_name};

/// Most upload ids one decision may name.
const MAX_DECISION_IDS: usize = 1000;
/// Rows read per query while exporting.
const EXPORT_BATCH: u32 = 500;

fn to_admin(u: UploadRow) -> UploadAdmin {
    UploadAdmin {
        id: u.id,
        guest_id: u.guest_id,
        guest_name: u.guest_name,
        file_name: u.file_name,
        bytes: u.file_size,
        width: u.width,
        height: u.height,
        status: u.status,
        created_at: u.created_at,
    }
}

#[derive(Deserialize)]
pub(crate) struct ListQuery {
    status: Option<UploadStatus>,
    offset: Option<u32>,
    limit: Option<u32>,
}

/// `GET /events/{id}/uploads?status=&offset=&limit=`: one page of the event's uploads with
/// `status` (default `pending`), oldest first. `total` counts that status; `pending_count` is
/// the badge.
pub(crate) async fn list(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> ApiResult<Json<UploadPage>> {
    load_event(&state, id).await?;
    let status = q.status.unwrap_or(UploadStatus::Pending);
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX);
    let (rows, total, pending_count) = db(&state, move |s| {
        Ok((
            s.list_uploads(id, status, offset, limit)?,
            s.count_uploads(id, status)?,
            s.count_uploads(id, UploadStatus::Pending)?,
        ))
    })
    .await?;
    let end = offset.saturating_add(rows.len() as u32);
    Ok(Json(UploadPage {
        items: rows.into_iter().map(to_admin).collect(),
        total,
        next_offset: (end < total).then_some(end),
        pending_count,
    }))
}

/// `pending/<id>.<ext>` and `pending/<id>.thumb.jpg`.
fn pending_files(state: &AppState, u: &UploadRow) -> (PathBuf, PathBuf) {
    let dir = pending_dir(&state.uploads_dir(), u.event_id);
    (
        dir.join(format!("{}.{}", u.id, u.ext)),
        dir.join(format!("{}.thumb.jpg", u.id)),
    )
}

/// `GET /events/{id}/uploads/{uid}/thumb`: the pending upload's thumbnail; 404 once decided.
pub(crate) async fn thumb(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, uid)): ApiPath<(EventId, i64)>,
) -> ApiResult<Response> {
    let row = db(&state, move |s| s.get_upload(id, uid))
        .await?
        .filter(|u| u.status == UploadStatus::Pending)
        .ok_or_else(ApiError::not_found)?;
    let (_, thumb) = pending_files(&state, &row);
    let bytes = match tokio::fs::read(&thumb).await {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(ApiError::not_found()),
        Err(e) => return Err(ApiError::internal(e)),
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

/// Removes `path`; "not there" is fine, anything else is logged.
async fn remove_quietly(path: &Path) {
    match tokio::fs::remove_file(path).await {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("could not remove {}: {e}", path.display()),
    }
}

/// Moves a pending upload to `approved/<guest folder>/<id>-<file name>` and returns its stored
/// `rel_path`. A pending file already gone with the target in place (an approval cut short
/// after the move) counts as moved.
async fn move_to_approved(state: &AppState, u: &UploadRow) -> io::Result<String> {
    let below = approved_path(u.guest_id, &u.guest_name, u.id, &u.file_name);
    let mut target = approved_dir(&state.uploads_dir(), u.event_id);
    for part in below.split('/') {
        target.push(part);
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let (file, _) = pending_files(state, u);
    match tokio::fs::rename(&file, &target).await {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound && target.is_file() => {}
        Err(e) => return Err(e),
    }
    Ok(format!("{UPLOAD_PREFIX}{below}"))
}

/// `POST /events/{id}/uploads/decide` (`UploadDecisionRequest`): approves or rejects every
/// listed upload that is still pending; other ids are skipped. `changed` counts the uploads
/// decided now. An upload whose file cannot be moved stays pending (logged).
///
/// Holds the event's operation lock throughout, so two decisions (a double click) run one
/// after the other, and an event delete cannot slip in before the indexer is asked to start.
pub(crate) async fn decide(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<UploadDecisionRequest>,
) -> ApiResult<Json<UploadDecision>> {
    if req.ids.len() > MAX_DECISION_IDS {
        return Err(invalid(format!(
            "Choose at most {MAX_DECISION_IDS} photos at a time."
        )));
    }
    let _op = event_op_lock(&state, id).await;
    load_event(&state, id).await?;
    let mut seen = HashSet::new();
    let mut changed = 0u32;
    let mut approved = false;
    let decided: ApiResult<()> = async {
        for uid in req.ids.into_iter().filter(|uid| seen.insert(*uid)) {
            let Some(row) = db(&state, move |s| s.get_upload(id, uid)).await? else {
                continue;
            };
            if row.status != UploadStatus::Pending {
                continue;
            }
            let (file, thumb) = pending_files(&state, &row);
            if req.approve {
                let rel_path = match move_to_approved(&state, &row).await {
                    Ok(rel_path) => rel_path,
                    Err(e) => {
                        tracing::warn!("upload {uid} of event {id} not approved: {e}");
                        continue;
                    }
                };
                if db(&state, move |s| {
                    s.decide_upload(id, uid, Some(&rel_path), now())
                })
                .await?
                {
                    changed += 1;
                    approved = true;
                }
            } else if db(&state, move |s| s.decide_upload(id, uid, None, now())).await? {
                changed += 1;
                remove_quietly(&file).await;
            }
            remove_quietly(&thumb).await;
        }
        Ok(())
    }
    .await;
    // Also when the batch failed partway: what was approved before the failure is indexed.
    if approved && !state.cfg.gallery_only {
        state.indexer.start_when_free(id);
    }
    decided?;
    let pending_count = db(&state, move |s| s.count_uploads(id, UploadStatus::Pending)).await?;
    Ok(Json(UploadDecision {
        changed,
        pending_count,
    }))
}

/// What happened to one exported file.
#[derive(Debug, PartialEq, Eq)]
enum Copied {
    Copied,
    /// A file with the same name and size was already there.
    Skipped,
}

/// `name`, then `stem (2).ext`, `stem (3).ext`, ...
fn numbered(name: &str, n: u32) -> String {
    if n == 1 {
        return name.to_owned();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({n})"),
    }
}

/// True when `name` is one plain file name (no separator, root, `.` or `..`).
fn is_plain_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(_)), None)
    ) && !name.contains(['/', '\\'])
}

/// Blocking: copies `src` into `dir` as `name`, or as `name (2)`, `name (3)`, ... when a
/// different file already holds the name. Never overwrites: each candidate is created with
/// `create_new`.
fn copy_unique(src: &Path, dir: &Path, name: &str) -> io::Result<Copied> {
    let len = std::fs::metadata(src)?.len();
    for n in 1.. {
        let candidate = dir.join(numbered(name, n));
        match std::fs::symlink_metadata(&candidate) {
            Ok(meta) if meta.is_file() && meta.len() == len => return Ok(Copied::Skipped),
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let mut out = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(out) => out,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let copied = io::copy(&mut File::open(src)?, &mut out).and_then(|_| out.sync_all());
        if let Err(e) = copied {
            drop(out);
            let _ = std::fs::remove_file(&candidate);
            return Err(e);
        }
        return Ok(Copied::Copied);
    }
    unreachable!("the loop only ends by returning")
}

/// Blocking: every approved upload whose file exists, copied into
/// `<dest>/Guest uploads/<safe guest name>/`. Returns `(copied, skipped)`.
fn export_all(
    state: &AppState,
    event: EventId,
    photo_dir: &Path,
    dest: &Path,
) -> ApiResult<(u32, u32)> {
    let failed = |e: io::Error| {
        tracing::warn!("guest upload export to {} failed: {e}", dest.display());
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "storage",
            "The photos could not be copied to that folder. Check that it can be written to.",
        )
    };
    let uploads_dir = state.uploads_dir();
    let root = dest.join(GUEST_UPLOADS_DIR);
    let (mut copied, mut skipped) = (0, 0);
    let mut offset = 0;
    loop {
        let rows = state
            .store
            .list_uploads(event, UploadStatus::Approved, offset, EXPORT_BATCH)?;
        let n = rows.len() as u32;
        for row in rows {
            let Some(rel_path) = row.rel_path.as_deref() else {
                continue;
            };
            let (folder, below) = resolve(photo_dir, &uploads_dir, event, rel_path);
            let src = below.split('/').fold(folder, |p, part| p.join(part));
            if !src.is_file() || !is_plain_name(&row.file_name) {
                continue;
            }
            let dir = root.join(safe_guest_name(&row.guest_name));
            std::fs::create_dir_all(&dir).map_err(failed)?;
            match copy_unique(&src, &dir, &row.file_name).map_err(failed)? {
                Copied::Copied => copied += 1,
                Copied::Skipped => skipped += 1,
            }
        }
        if n < EXPORT_BATCH {
            return Ok((copied, skipped));
        }
        offset += n;
    }
}

/// Blocking: whether `path` is `folder` or inside it, with links resolved. A folder that cannot
/// be resolved (missing) holds nothing.
fn is_within(path: &Path, folder: &Path) -> bool {
    match (std::fs::canonicalize(path), std::fs::canonicalize(folder)) {
        (Ok(path), Ok(folder)) => path.starts_with(folder),
        _ => false,
    }
}

/// `POST /events/{id}/uploads/export` (`UploadExportRequest`): copies every approved upload to
/// `<dest>/Guest uploads/<guest name>/<file name>`. `dest` must be an existing folder (422
/// `folder_not_found`) outside the event's photo folder (which is never written to, and would
/// index the copies again) and the data folder (422 `invalid`). A file with the same name and
/// size already there is `skipped`; a different one keeps its place and the upload gets
/// ` (2)`, ` (3)` before its extension.
pub(crate) async fn export(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<UploadExportRequest>,
) -> ApiResult<Json<UploadExport>> {
    let ev = load_event(&state, id).await?;
    let dest = check_folder(&req.dest).await?;
    let keep_out = [PathBuf::from(&ev.photo_dir), state.cfg.data_dir.clone()];
    let to_check = PathBuf::from(&dest);
    let refused =
        tokio::task::spawn_blocking(move || keep_out.iter().any(|f| is_within(&to_check, f)))
            .await
            .map_err(ApiError::internal)?;
    if refused {
        return Err(invalid(
            "Choose a folder outside the event's photo folder and Keepsake's data folder.",
        ));
    }
    let (task_state, dest_path) = (state.clone(), PathBuf::from(&dest));
    let photo_dir = PathBuf::from(&ev.photo_dir);
    let (copied, skipped) =
        tokio::task::spawn_blocking(move || export_all(&task_state, id, &photo_dir, &dest_path))
            .await
            .map_err(ApiError::internal)??;
    Ok(Json(UploadExport {
        copied,
        skipped,
        dest,
    }))
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::api::{EventFeaturesPatch, UploadStatus};
    use pf_core::config::UPLOAD_PREFIX;
    use pf_core::sources::{approved_dir, pending_dir};
    use pf_core::types::{GuestId, PhotoId};
    use pf_store::{EventRow, EventUpdate};
    use serde_json::{Value, json};

    use crate::testing::{SeedPhoto, TestApp, body_bytes, body_json, call, test_app};

    const BOUNDARY: &str = "keepsake-admin-test";

    /// A real `w` x `h` JPEG whose pixels depend on `seed`.
    fn jpeg(w: u32, h: u32, seed: u8) -> Vec<u8> {
        let raw: Vec<u8> = (0..w * h)
            .flat_map(|i| [seed, (i % 251) as u8, 255 - seed])
            .collect();
        let img = pf_imaging::RgbImage::from_raw(w, h, raw).unwrap();
        pf_imaging::encode_jpeg(&img, 90).unwrap()
    }

    struct Fixture {
        app: TestApp,
        ev: EventRow,
        admin: String,
    }

    /// The "Alpha" event (one seeded photo) with uploads on, and an admin session.
    async fn fixture() -> Fixture {
        let app = test_app().await;
        let seed = SeedPhoto {
            rel_path: "r1.png",
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Alpha", "alpha", &[seed]).await;
        let u = EventUpdate {
            features: Some(EventFeaturesPatch {
                uploads_enabled: Some(true),
                ..Default::default()
            }),
            ..Default::default()
        };
        app.state.store.update_event(ev.id, u).unwrap();
        let admin = app.admin_cookie().await;
        Fixture { app, ev, admin }
    }

    impl Fixture {
        /// A new guest: their cookie and id.
        async fn guest(&self, name: &str) -> (String, GuestId) {
            let cookie = self.app.guest_cookie("alpha", name).await;
            let id = self
                .app
                .state
                .store
                .list_guests(Some(self.ev.id))
                .unwrap()
                .into_iter()
                .map(|g| g.guest)
                .filter(|g| g.name == name)
                .map(|g| g.id)
                .max()
                .unwrap();
            (cookie, id)
        }

        /// Uploads `bytes` as `name` through the guest route; the upload id.
        async fn upload(&self, cookie: &str, name: &str, bytes: &[u8]) -> i64 {
            let mut body = format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"photo\"; \
                 filename=\"{name}\"\r\nContent-Type: image/jpeg\r\n\r\n"
            )
            .into_bytes();
            body.extend_from_slice(bytes);
            body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
            let req = Request::post("/e/alpha/api/uploads")
                .header(header::COOKIE, cookie)
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(Body::from(body))
                .unwrap();
            let resp = call(&self.app.public, req).await;
            assert_eq!(resp.status(), StatusCode::CREATED);
            body_json(resp).await["id"].as_i64().unwrap()
        }

        async fn admin(&self, method: &str, path: &str, body: Option<Value>) -> Response {
            let mut req = Request::builder()
                .method(method)
                .uri(format!("/admin/api{path}"))
                .header(header::COOKIE, &self.admin);
            let body = match body {
                Some(v) => {
                    req = req.header(header::CONTENT_TYPE, "application/json");
                    Body::from(v.to_string())
                }
                None => Body::empty(),
            };
            call(&self.app.local, req.body(body).unwrap()).await
        }

        async fn decide(&self, ids: &[i64], approve: bool) -> Value {
            let path = format!("/events/{}/uploads/decide", self.ev.id);
            let resp = self
                .admin(
                    "POST",
                    &path,
                    Some(json!({ "ids": ids, "approve": approve })),
                )
                .await;
            assert_eq!(resp.status(), StatusCode::OK);
            body_json(resp).await
        }

        async fn export(&self, dest: &Path) -> Response {
            let path = format!("/events/{}/uploads/export", self.ev.id);
            let body = json!({ "dest": dest.to_string_lossy() });
            self.admin("POST", &path, Some(body)).await
        }

        fn pending(&self) -> PathBuf {
            pending_dir(&self.app.state.uploads_dir(), self.ev.id)
        }

        fn approved(&self) -> PathBuf {
            approved_dir(&self.app.state.uploads_dir(), self.ev.id)
        }

        async fn guest_get(&self, cookie: &str, path: &str) -> Response {
            let req = Request::get(format!("/e/alpha/api{path}"))
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            call(&self.app.public, req).await
        }

        /// Ids a guest sees in `scope=all`.
        async fn guest_ids(&self, cookie: &str) -> Vec<PhotoId> {
            let resp = self.guest_get(cookie, "/photos?scope=all&limit=200").await;
            assert_eq!(resp.status(), StatusCode::OK);
            body_json(resp).await["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["id"].as_i64().unwrap())
                .collect()
        }

        /// Waits (5 s) for the indexer to add a photo at `rel_path`; its id.
        async fn indexed(&self, rel_path: &str) -> PhotoId {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let files = self.app.state.store.list_photo_files(self.ev.id).unwrap();
                if let Some(f) = files.iter().find(|f| f.rel_path == rel_path) {
                    return f.id;
                }
                assert!(
                    Instant::now() < deadline,
                    "{rel_path} not indexed: {files:?}"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }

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

    /// Every file under `dir`, recursively.
    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in entries {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() {
                    stack.push(e.path());
                } else {
                    out.push(e.path());
                }
            }
        }
        out.sort();
        out
    }

    fn upload_ids(page: &Value) -> Vec<i64> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["id"].as_i64().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn the_queue_lists_pending_uploads_with_a_count() {
        let f = fixture().await;
        let (asha, asha_id) = f.guest("Asha").await;
        let (ravi, _) = f.guest("Ravi").await;
        let a = f.upload(&asha, "a.jpg", &jpeg(40, 30, 1)).await;
        let b = f.upload(&ravi, "b.jpg", &jpeg(40, 30, 2)).await;
        let c = f.upload(&asha, "c.jpg", &jpeg(40, 30, 3)).await;
        let ev = f.ev.id;

        let resp = f.admin("GET", &format!("/events/{ev}/uploads"), None).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let page = body_json(resp).await;
        assert_eq!(upload_ids(&page), [a, b, c]);
        assert_eq!(
            (page["total"].as_u64(), page["pending_count"].as_u64()),
            (Some(3), Some(3))
        );
        assert_eq!(page["next_offset"], Value::Null);
        let first = &page["items"][0];
        assert_eq!(first["guest_id"], asha_id);
        assert_eq!(first["guest_name"], "Asha");
        assert_eq!(first["file_name"], "a.jpg");
        assert_eq!(
            (first["width"].as_u64(), first["height"].as_u64()),
            (Some(40), Some(30))
        );
        assert_eq!(first["status"], "pending");
        assert_eq!(first["bytes"], jpeg(40, 30, 1).len());

        let page = body_json(
            f.admin(
                "GET",
                &format!("/events/{ev}/uploads?offset=1&limit=1"),
                None,
            )
            .await,
        )
        .await;
        assert_eq!(upload_ids(&page), [b]);
        assert_eq!(page["next_offset"], 2);

        assert_eq!(f.decide(&[b], true).await["pending_count"], 2);
        let page = body_json(f.admin("GET", &format!("/events/{ev}/uploads"), None).await).await;
        assert_eq!(upload_ids(&page), [a, c]);
        assert_eq!(
            (page["total"].as_u64(), page["pending_count"].as_u64()),
            (Some(2), Some(2))
        );
        let page = body_json(
            f.admin(
                "GET",
                &format!("/events/{ev}/uploads?status=approved"),
                None,
            )
            .await,
        )
        .await;
        assert_eq!(upload_ids(&page), [b]);
        assert_eq!(page["items"][0]["status"], "approved");
        assert_eq!(
            (page["total"].as_u64(), page["pending_count"].as_u64()),
            (Some(1), Some(2))
        );
        // The event list carries the badge count too.
        let event = body_json(f.admin("GET", &format!("/events/{ev}"), None).await).await;
        assert_eq!(event["pending_uploads"], 2);

        let resp = f.admin("GET", "/events/999/uploads", None).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let resp = f
            .admin("GET", &format!("/events/{ev}/uploads?status=lost"), None)
            .await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn thumbs_are_served_until_decided() {
        let f = fixture().await;
        let (asha, _) = f.guest("Asha").await;
        let a = f.upload(&asha, "a.jpg", &jpeg(800, 600, 1)).await;
        let ev = f.ev.id;
        let thumb = format!("/events/{ev}/uploads/{a}/thumb");
        let resp = f.admin("GET", &thumb, None).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(resp.headers()[header::CACHE_CONTROL], "private, no-store");
        let small = pf_imaging::decode_oriented(&body_bytes(resp).await, u64::MAX).unwrap();
        assert_eq!(small.dimensions(), (400, 300));

        // Another event's id and an unknown id are 404.
        let other = f.app.seed_event("Beta", "beta", &[]).await;
        let resp = f
            .admin(
                "GET",
                &format!("/events/{}/uploads/{a}/thumb", other.id),
                None,
            )
            .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let resp = f
            .admin("GET", &format!("/events/{ev}/uploads/9999/thumb"), None)
            .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);

        f.decide(&[a], false).await;
        let resp = f.admin("GET", &thumb, None).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);

        let b = f.upload(&asha, "b.jpg", &jpeg(80, 60, 2)).await;
        f.decide(&[b], true).await;
        let resp = f
            .admin("GET", &format!("/events/{ev}/uploads/{b}/thumb"), None)
            .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "approved");
    }

    #[tokio::test]
    async fn approving_moves_the_file_and_indexes_it() {
        let f = fixture().await;
        let (asha, asha_id) = f.guest("Asha").await;
        let bytes = jpeg(120, 90, 7);
        let a = f.upload(&asha, "IMG_1.jpg", &bytes).await;
        let photos_before = walk(Path::new(&f.ev.photo_dir));

        let decision = f.decide(&[a], true).await;
        assert_eq!(
            (
                decision["changed"].as_u64(),
                decision["pending_count"].as_u64()
            ),
            (Some(1), Some(0))
        );
        let below = format!("{asha_id}-Asha/{a}-IMG_1.jpg");
        let target = f
            .approved()
            .join(format!("{asha_id}-Asha"))
            .join(format!("{a}-IMG_1.jpg"));
        assert_eq!(std::fs::read(&target).unwrap(), bytes);
        assert!(
            names_in(&f.pending()).is_empty(),
            "{:?}",
            names_in(&f.pending())
        );
        let row = f.app.state.store.get_upload(f.ev.id, a).unwrap().unwrap();
        assert_eq!(row.status, UploadStatus::Approved);
        let rel_path = format!("{UPLOAD_PREFIX}{below}");
        assert_eq!(row.rel_path.as_deref(), Some(rel_path.as_str()));

        let photo = f.indexed(&rel_path).await;
        assert!(f.guest_ids(&asha).await.contains(&photo));
        let resp = f.guest_get(&asha, &format!("/photos/{photo}/thumb")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let resp = f
            .guest_get(&asha, &format!("/photos/{photo}/download"))
            .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_bytes(resp).await, bytes);

        let req = Request::post("/e/alpha/api/zip")
            .header(header::COOKIE, &asha)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!("ids={photo}")))
            .unwrap();
        let resp = call(&f.app.public, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let zip = body_bytes(resp).await;
        let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        assert_eq!(archive.len(), 1, "no MISSING.txt");
        let mut entry = archive.by_index(0).unwrap();
        // A guest's zip names neither the uploader nor their id.
        let file = below.rsplit('/').next().unwrap();
        assert_eq!(entry.name().unwrap(), format!("Guest uploads/{file}"));
        let mut got = Vec::new();
        entry.read_to_end(&mut got).unwrap();
        assert_eq!(got, bytes);

        assert_eq!(
            walk(Path::new(&f.ev.photo_dir)),
            photos_before,
            "photo folder untouched"
        );
    }

    #[tokio::test]
    async fn approving_twice_is_one_approval() {
        let f = fixture().await;
        let (asha, asha_id) = f.guest("Asha").await;
        let a = f.upload(&asha, "a.jpg", &jpeg(40, 30, 1)).await;
        let (twice, once) = ([a, a], [a]);
        let (one, two) = tokio::join!(f.decide(&twice, true), f.decide(&once, true));
        let changed = one["changed"].as_u64().unwrap() + two["changed"].as_u64().unwrap();
        assert_eq!(changed, 1, "a double click approves once");
        assert_eq!(f.decide(&[a], true).await["changed"], 0);
        assert_eq!(
            f.decide(&[a], false).await["changed"],
            0,
            "no reject after approve"
        );
        let rel_path = format!("{UPLOAD_PREFIX}{asha_id}-Asha/{a}-a.jpg");
        f.indexed(&rel_path).await;
        let uploads: Vec<_> = f
            .app
            .state
            .store
            .list_photo_files(f.ev.id)
            .unwrap()
            .into_iter()
            .filter(|p| p.rel_path.starts_with(UPLOAD_PREFIX))
            .collect();
        assert_eq!(uploads.len(), 1, "{uploads:?}");
        assert!(
            f.approved()
                .join(format!("{asha_id}-Asha"))
                .join(format!("{a}-a.jpg"))
                .is_file()
        );
    }

    #[tokio::test]
    async fn rejecting_deletes_the_file() {
        let f = fixture().await;
        let (asha, asha_id) = f.guest("Asha").await;
        let a = f.upload(&asha, "a.jpg", &jpeg(40, 30, 1)).await;
        let b = f.upload(&asha, "b.jpg", &jpeg(40, 30, 2)).await;
        let decision = f.decide(&[a, 9999], false).await;
        assert_eq!(
            (
                decision["changed"].as_u64(),
                decision["pending_count"].as_u64()
            ),
            (Some(1), Some(1))
        );
        assert_eq!(
            names_in(&f.pending()),
            [format!("{b}.jpg"), format!("{b}.thumb.jpg")]
        );
        let row = f.app.state.store.get_upload(f.ev.id, a).unwrap().unwrap();
        assert_eq!(row.status, UploadStatus::Rejected);
        assert_eq!(row.rel_path, None);
        assert!(row.decided_at.is_some());
        assert_eq!(f.app.state.store.count_guest_uploads(asha_id).unwrap(), 1);
        assert!(names_in(&f.approved()).is_empty());
        assert_eq!(
            f.decide(&[a], true).await["changed"],
            0,
            "no approve after reject"
        );
    }

    #[tokio::test]
    async fn export_copies_to_guest_folders() {
        let f = fixture().await;
        let (asha, _) = f.guest("Asha").await;
        let (ravi, _) = f.guest("Ravi Kumar").await;
        let (one, two, three) = (jpeg(40, 30, 1), jpeg(50, 30, 2), jpeg(60, 30, 3));
        let a = f.upload(&asha, "IMG_1.jpg", &one).await;
        let b = f.upload(&ravi, "IMG_1.jpg", &two).await;
        let c = f.upload(&asha, "party.jpg", &three).await;
        let pending = f.upload(&asha, "later.jpg", &jpeg(10, 10, 4)).await;
        let rejected = f.upload(&ravi, "no.jpg", &jpeg(10, 10, 5)).await;
        f.decide(&[a, b, c], true).await;
        f.decide(&[rejected], false).await;
        assert!(pending > 0);

        let dest = f.app.dir.path().join("export here");
        std::fs::create_dir_all(&dest).unwrap();
        let resp = f.export(&dest).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let result = body_json(resp).await;
        assert_eq!(
            (result["copied"].as_u64(), result["skipped"].as_u64()),
            (Some(3), Some(0))
        );
        let root = dest.join("Guest uploads");
        assert_eq!(names_in(&root), ["Asha", "Ravi Kumar"]);
        assert_eq!(
            std::fs::read(root.join("Asha").join("IMG_1.jpg")).unwrap(),
            one
        );
        assert_eq!(
            std::fs::read(root.join("Asha").join("party.jpg")).unwrap(),
            three
        );
        assert_eq!(
            std::fs::read(root.join("Ravi Kumar").join("IMG_1.jpg")).unwrap(),
            two
        );
        assert_eq!(walk(&dest).len(), 3);

        let again = body_json(f.export(&dest).await).await;
        assert_eq!(
            (again["copied"].as_u64(), again["skipped"].as_u64()),
            (Some(0), Some(3))
        );
        assert_eq!(walk(&dest).len(), 3, "nothing new");

        // A different file already there keeps its place; the upload gets ` (2)`.
        std::fs::write(
            root.join("Asha").join("party.jpg"),
            b"the couple's own file",
        )
        .unwrap();
        let third = body_json(f.export(&dest).await).await;
        assert_eq!(
            (third["copied"].as_u64(), third["skipped"].as_u64()),
            (Some(1), Some(2))
        );
        assert_eq!(
            std::fs::read(root.join("Asha").join("party.jpg")).unwrap(),
            b"the couple's own file"
        );
        assert_eq!(
            std::fs::read(root.join("Asha").join("party (2).jpg")).unwrap(),
            three
        );
    }

    #[tokio::test]
    async fn export_never_leaves_the_destination() {
        let f = fixture().await;
        let (evil, _) = f.guest("..\\..\\evil").await;
        let (slash, _) = f.guest("../../up").await;
        let a = f.upload(&evil, "..\\..\\x.jpg", &jpeg(40, 30, 1)).await;
        let b = f.upload(&slash, "../../../y.jpg", &jpeg(40, 30, 2)).await;
        f.decide(&[a, b], true).await;

        let parent = f.app.dir.path().join("exports");
        let dest = parent.join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let before = walk(&parent);
        assert!(before.is_empty());
        let result = body_json(f.export(&dest).await).await;
        assert_eq!(result["copied"], 2);
        let after = walk(&parent);
        assert_eq!(after.len(), 2);
        for file in &after {
            assert!(
                file.starts_with(dest.join("Guest uploads")),
                "{}",
                file.display()
            );
        }
        let names: Vec<String> = after
            .iter()
            .map(|p| {
                p.strip_prefix(&dest)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(
            names,
            [
                "Guest uploads/______evil/x.jpg",
                "Guest uploads/______up/y.jpg"
            ]
        );
        // Nothing appeared next to the photo or data folders either.
        assert!(!f.app.dir.path().join("evil").exists());
        assert!(!f.app.dir.path().join("x.jpg").exists());

        // The photo folder (or a folder inside it) and the data folder are refused.
        let photo_dir = PathBuf::from(&f.ev.photo_dir);
        let inside = photo_dir.join("sub");
        std::fs::create_dir_all(&inside).unwrap();
        // Approving the uploads queued them for indexing, and the indexer writes their
        // thumbnails into data/cache in the background, possibly while this test runs. Leave
        // that folder out: what matters is that the refused exports write nothing.
        let data_dir = f.app.state.cfg.data_dir.clone();
        let data_files = || -> Vec<PathBuf> {
            walk(&data_dir)
                .into_iter()
                .filter(|p| !p.starts_with(data_dir.join("cache")))
                .collect()
        };
        let photos_before = walk(&photo_dir);
        let data_before = data_files();
        for refused in [&photo_dir, &inside, &f.app.state.cfg.data_dir] {
            let resp = f.export(refused).await;
            assert_eq!(
                resp.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{}",
                refused.display()
            );
            assert_eq!(body_json(resp).await["error"], "invalid");
        }
        assert_eq!(walk(&photo_dir), photos_before);
        assert_eq!(data_files(), data_before);
        assert!(
            !walk(&data_dir)
                .iter()
                .any(|p| p.components().any(|c| c.as_os_str() == "Guest uploads")),
            "an export wrote into the data folder"
        );

        let missing = f.export(&parent.join("not here")).await;
        assert_eq!(missing.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body_json(missing).await["error"], "folder_not_found");
        let empty = f.export(Path::new("")).await;
        assert_eq!(empty.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn an_excluded_upload_is_hidden_like_any_photo() {
        let f = fixture().await;
        let (asha, asha_id) = f.guest("Asha").await;
        let a = f.upload(&asha, "a.jpg", &jpeg(40, 30, 1)).await;
        f.decide(&[a], true).await;
        let photo = f
            .indexed(&format!("{UPLOAD_PREFIX}{asha_id}-Asha/{a}-a.jpg"))
            .await;
        assert!(f.guest_ids(&asha).await.contains(&photo));

        let path = format!("/events/{}/photos/exclusion", f.ev.id);
        let body = json!({ "excluded": true, "photo_ids": [photo] });
        let resp = f.admin("POST", &path, Some(body)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_json(resp).await["changed"], 1);
        assert!(!f.guest_ids(&asha).await.contains(&photo));
        for image in ["thumb", "preview", "download"] {
            let resp = f
                .guest_get(&asha, &format!("/photos/{photo}/{image}"))
                .await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{image}");
        }
    }
}
