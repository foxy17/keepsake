//! `GET /event` (landing page data) and `GET /cover` (the one image served without a session).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use pf_core::api::{EventPublic, EventStatus, GuestSessionInfo};
use pf_core::config::{COVER_PHONE_WIDTH, MAX_DECODE_PIXELS, PREVIEW_QUALITY};
use pf_core::types::{EventId, PhotoId};
use serde::Deserialize;

use super::{SlugPath, serve_file};
use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult, db, now};
use crate::expiry;
use crate::state::AppState;

/// `GET /event` query: `k`, the token of a person or family link the visitor opened.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct EventQuery {
    k: Option<String>,
}

/// Public event info; `session` is set when the request carries a valid session cookie for
/// this event (a closed or expired event answers with `session: null`). `expired` and
/// `downloads_closed` are sent only when true. `link_ok` is sent when the request carries `k`:
/// whether that link is live. A session carries the guest's family count (when they added a
/// member and the owner allows family members; absent means none) and, while the link they came
/// in through is live, its label.
pub(super) async fn event_info(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    query: Result<Query<EventQuery>, QueryRejection>,
    session: Option<GuestSession>,
) -> ApiResult<Json<EventPublic>> {
    let token = query.ok().and_then(|Query(q)| q.k);
    let ev = db(&state, move |s| s.get_event_by_slug(&slug))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let session = session.filter(|s| s.event.id == ev.id);
    let link = session.as_ref().and_then(|s| s.guest.link_id);
    let event = ev.clone();
    let (link_ok, link_label, highlights) = db(&state, move |s| {
        let link_ok = match token {
            Some(token) => Some(super::link::live_by_token(s, &event, &token)?.is_some()),
            None => None,
        };
        Ok((
            link_ok,
            super::link::live_label(s, &event, link)?,
            s.has_highlights(event.id)?,
        ))
    })
    .await?;
    let session = session.map(|s| GuestSessionInfo {
        has_selfie: state.guest_mem.selfie(s.guest.id).is_some(),
        family_count: Some(state.guest_mem.family(s.guest.id).len())
            .filter(|&n| n > 0 && ev.features.guest_family)
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
        name: s.guest.name,
        link_label,
    });
    let t = now();
    let expired = expiry::link_expired(&ev, t);
    let downloads_closed = expiry::downloads_closed(&ev, t);
    let uploads_open = expiry::uploads_open(&ev, t);
    Ok(Json(EventPublic {
        has_cover: ev.cover_photo_id.is_some() && ev.status != EventStatus::Closed && !expired,
        guest_family: Some(ev.features.guest_family),
        cleanup: Some(ev.features.cleanup),
        link_ok,
        gallery_only: state.cfg.gallery_only.then_some(true),
        slug: ev.slug,
        name: ev.name,
        status: ev.status,
        require_contact: ev.require_contact,
        theme: ev.theme,
        passwordless: (ev.password_hash == crate::auth::PASSWORDLESS).then_some(true),
        highlights: highlights.then_some(true),
        allow_all_photos: ev.allow_all_photos,
        download_mode: ev.download_mode,
        session,
        derivative_rev: Some(ev.derivative_rev),
        expires_at: ev.features.expires_at,
        expired: expired.then_some(true),
        downloads_closed: downloads_closed.then_some(true),
        uploads_open: Some(uploads_open),
    }))
}

/// `GET /cover` query: `size=phone` asks for the phone-sized copy; any other value is ignored.
#[derive(Deserialize)]
pub(super) struct CoverQuery {
    size: Option<String>,
}

const COVER_CACHE: &str = "public, max-age=300";

/// Makes phone covers one at a time, so a burst of first visits decodes the preview once.
static PHONE_COVER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The preview file a "serve the preview to phones" outcome was decided for. A rebuilt preview
/// has a new length or modification time, so it is looked at again.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewStamp {
    len: u64,
    modified: Option<SystemTime>,
}

/// Cover previews that phones get as they are (no wider than [`COVER_PHONE_WIDTH`], or not
/// decodable), so later requests skip the lock and the decode. At most one per event.
static PREVIEW_ONLY: Mutex<BTreeMap<PathBuf, PreviewStamp>> = Mutex::new(BTreeMap::new());

fn is_preview_only(preview: &FsPath, stamp: PreviewStamp) -> bool {
    let map = PREVIEW_ONLY.lock().unwrap_or_else(PoisonError::into_inner);
    map.get(preview) == Some(&stamp)
}

fn remember_preview_only(preview: &FsPath, stamp: PreviewStamp) {
    let mut map = PREVIEW_ONLY.lock().unwrap_or_else(PoisonError::into_inner);
    // Previews of one event share a folder: forget the event's earlier cover.
    map.retain(|p, _| p.parent() != preview.parent());
    map.insert(preview.to_path_buf(), stamp);
}

async fn preview_stamp(preview: &FsPath) -> Option<PreviewStamp> {
    let meta = tokio::fs::metadata(preview).await.ok()?;
    Some(PreviewStamp {
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// Serves the stored phone cover at `path`; `None` when it is missing or empty.
async fn serve_stored(path: &FsPath) -> Option<Response> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    if meta.len() == 0 {
        return None;
    }
    serve_file(path, "image/jpeg", COVER_CACHE, None).await.ok()
}

pub(crate) async fn public_cover(
    state: &AppState,
    slug: String,
    folder: bool,
) -> ApiResult<(String, EventId, PhotoId)> {
    db(state, move |s| {
        let event = if folder {
            let Some((_, event, _)) = s.folder_by_token(&slug)? else {
                return Ok(None);
            };
            s.get_event(event)?
        } else {
            s.get_event_by_slug(&slug)?
        };
        let Some(ev) = event else { return Ok(None) };
        let Some(id) = ev.cover_photo_id else {
            return Ok(None);
        };
        if ev.status == EventStatus::Closed
            || expiry::link_expired(&ev, now())
            || !s
                .get_shared_photo(ev.id, id)?
                .is_some_and(|p| !p.all_hidden)
        {
            return Ok(None);
        }
        Ok(Some((ev.name, ev.id, id)))
    })
    .await?
    .ok_or_else(ApiError::not_found)
}

/// The preview of the owner-picked cover photo; 404 when none is set, the event is closed or its
/// link has expired, or the id is not a shared photo of this event. With `?size=phone`, a copy
/// [`COVER_PHONE_WIDTH`] px wide (made on first request), or the preview itself when it is no
/// wider.
pub(super) async fn cover(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    folder: Option<axum::Extension<super::FolderRoute>>,
    query: Result<Query<CoverQuery>, QueryRejection>,
) -> ApiResult<Response> {
    let phone = matches!(query, Ok(Query(CoverQuery { size: Some(ref s) })) if s == "phone");
    let (_, event_id, photo_id) = public_cover(&state, slug, folder.is_some()).await?;
    let cache = state.cache_dir();
    let (_, preview) = pf_indexer::cache_paths(&cache, event_id, photo_id);
    if phone && let Some(resp) = phone_cover(&cache, event_id, photo_id, &preview).await {
        return Ok(resp);
    }
    serve_file(&preview, "image/jpeg", COVER_CACHE, None)
        .await
        .map_err(|_| ApiError::not_found())
}

/// The stored phone cover, made first when needed; `None` when phones get the preview.
async fn phone_cover(
    cache: &FsPath,
    event: EventId,
    photo: PhotoId,
    preview: &FsPath,
) -> Option<Response> {
    let small = pf_indexer::cover_path(cache, event, photo);
    if let Some(resp) = serve_stored(&small).await {
        return Some(resp);
    }
    // A missing preview is a 404 either way; nothing to make or remember.
    let stamp = preview_stamp(preview).await?;
    if is_preview_only(preview, stamp) {
        return None;
    }
    let _guard = PHONE_COVER_LOCK.lock().await;
    if let Some(resp) = serve_stored(&small).await {
        return Some(resp);
    }
    if is_preview_only(preview, stamp) {
        return None;
    }
    let dir = pf_indexer::cover_dir(cache, event);
    let src = preview.to_path_buf();
    let dest = small.clone();
    let made = tokio::task::spawn_blocking(move || make_phone_cover(&src, &dir, &dest))
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)));
    match made {
        Ok(Made::Cover) if !made_from_current(preview, stamp, &small).await => None,
        Ok(Made::Cover) => serve_stored(&small).await,
        Ok(Made::Nothing) => {
            remember_preview_only(preview, stamp);
            None
        }
        Ok(Made::Undecodable(e)) => {
            tracing::warn!("phone cover for event {event} not made, preview not decodable: {e}");
            remember_preview_only(preview, stamp);
            None
        }
        Err(e) => {
            tracing::warn!("phone cover for event {event} not made: {e}");
            None
        }
    }
}

/// After a phone cover was made at `small` from the preview stamped `stamp`: whether the preview
/// is still that one. If a rebuild replaced it meanwhile, the cover shows the old preview: it is
/// deleted (the next request makes it again from the new one) and phones get the preview.
async fn made_from_current(preview: &FsPath, stamp: PreviewStamp, small: &FsPath) -> bool {
    if preview_stamp(preview).await == Some(stamp) {
        return true;
    }
    if let Err(e) = tokio::fs::remove_file(small).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("outdated phone cover {} not removed: {e}", small.display());
    }
    false
}

/// What [`make_phone_cover`] did.
enum Made {
    /// The phone cover is stored.
    Cover,
    /// The preview is no wider than [`COVER_PHONE_WIDTH`]; phones get it as it is.
    Nothing,
    /// The preview cannot be decoded, or our decoder would misread its colours
    /// ([`pf_imaging::decodes_correctly`]); phones get it as it is.
    Undecodable(pf_core::Error),
}

/// Blocking: writes the phone-sized copy of `preview` to `dest`, then removes every other file
/// in `dir` (best effort). Errors are I/O failures worth trying again on a later request.
fn make_phone_cover(preview: &FsPath, dir: &FsPath, dest: &FsPath) -> std::io::Result<Made> {
    let bytes = std::fs::read(preview)?;
    if !pf_imaging::decodes_correctly(&bytes) {
        // Browsers read the preview fine; a cover made from our decode of it would not be.
        return Ok(Made::Undecodable(pf_core::Error::Image(
            "written before the colour fix, or not a complete JPEG (Rebuild thumbnails makes it again)"
                .into(),
        )));
    }
    let img = match pf_imaging::decode_oriented(&bytes, MAX_DECODE_PIXELS) {
        Ok(img) => img,
        Err(e) => return Ok(Made::Undecodable(e)),
    };
    let (w, h) = img.dimensions();
    if w <= COVER_PHONE_WIDTH {
        return Ok(Made::Nothing);
    }
    // The long edge that makes the width COVER_PHONE_WIDTH, rounded.
    let long_edge = if w >= h {
        COVER_PHONE_WIDTH
    } else {
        let scaled =
            (u64::from(COVER_PHONE_WIDTH) * u64::from(h) + u64::from(w) / 2) / u64::from(w);
        u32::try_from(scaled).map_err(other)?
    };
    let small = pf_imaging::resize_long_edge(&img, long_edge);
    let jpeg = pf_imaging::encode_derivative(&small, PREVIEW_QUALITY).map_err(other)?;
    std::fs::create_dir_all(dir)?;
    let tmp = dest.with_extension("jpg.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(&jpeg)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, dest)?;
    // Covers of earlier cover photos; one that cannot be removed now goes with the next change.
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path != dest
            && path.is_file()
            && let Err(e) = std::fs::remove_file(&path)
        {
            tracing::debug!("old phone cover {} not removed: {e}", path.display());
        }
    }
    Ok(Made::Cover)
}

fn other(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::api::EventStatus;
    use pf_core::types::PhotoId;
    use pf_store::{EventRow, EventUpdate};

    use crate::testing::{SeedPhoto, TestApp, body_bytes, call, test_app};

    const COVER: &str = "/e/alpha/api/cover";
    const PHONE: &str = "/e/alpha/api/cover?size=phone";

    /// Event "alpha" with two shared 300 × 200 photos.
    async fn setup() -> (TestApp, EventRow, PhotoId, PhotoId) {
        let app = test_app().await;
        let ev = app.seed_event("Alpha", "alpha", &[]).await;
        let seed = |rel_path, c| SeedPhoto {
            rel_path,
            left: c,
            right: c,
        };
        let a = app.seed_photo(&ev, seed("a.png", [255, 0, 0]), false);
        let b = app.seed_photo(&ev, seed("b.png", [0, 255, 0]), false);
        (app, ev, a, b)
    }

    async fn get(app: &TestApp, uri: &str) -> Response {
        let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
        call(&app.public, req).await
    }

    fn update(app: &TestApp, ev: &EventRow, u: EventUpdate) {
        app.state.store.update_event(ev.id, u).unwrap();
    }

    fn set_cover(app: &TestApp, ev: &EventRow, photo: PhotoId) {
        let u = EventUpdate {
            cover_photo_id: Some(Some(photo)),
            ..Default::default()
        };
        update(app, ev, u);
    }

    fn preview_path(app: &TestApp, ev: &EventRow, photo: PhotoId) -> std::path::PathBuf {
        pf_indexer::cache_paths(&app.state.cache_dir(), ev.id, photo).1
    }

    fn cover_file(app: &TestApp, ev: &EventRow, photo: PhotoId) -> std::path::PathBuf {
        pf_indexer::cover_path(&app.state.cache_dir(), ev.id, photo)
    }

    fn cover_folder(app: &TestApp, ev: &EventRow) -> std::path::PathBuf {
        pf_indexer::cover_dir(&app.state.cache_dir(), ev.id)
    }

    /// Replaces the cached preview of `photo` with a `w` × `h` JPEG.
    fn big_preview(app: &TestApp, ev: &EventRow, photo: PhotoId, w: u32, h: u32) {
        let pixels = (0..h)
            .flat_map(|y| (0..w).flat_map(move |x| [(x % 256) as u8, (y % 256) as u8, 128]))
            .collect();
        let img = pf_imaging::RgbImage::from_raw(w, h, pixels).unwrap();
        let jpeg = pf_imaging::encode_jpeg(&img, 85).unwrap();
        std::fs::write(preview_path(app, ev, photo), jpeg).unwrap();
    }

    fn dimensions(jpeg: &[u8]) -> (u32, u32) {
        pf_imaging::decode_oriented(jpeg, u64::MAX)
            .unwrap()
            .dimensions()
    }

    fn files_in(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    async fn phone_ok(app: &TestApp) -> Vec<u8> {
        let resp = get(app, PHONE).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(resp.headers()[header::CACHE_CONTROL], "public, max-age=300");
        body_bytes(resp).await.to_vec()
    }

    /// `/cover?size=phone` and `/cover` are both 404 with the same body.
    async fn both_404(app: &TestApp) {
        let plain = get(app, COVER).await;
        let phone = get(app, PHONE).await;
        assert_eq!(plain.status(), StatusCode::NOT_FOUND);
        assert_eq!(phone.status(), StatusCode::NOT_FOUND);
        assert_eq!(body_bytes(phone).await, body_bytes(plain).await);
    }

    async fn info(app: &TestApp) -> serde_json::Value {
        let resp = get(app, "/e/alpha/api/event").await;
        assert_eq!(resp.status(), StatusCode::OK);
        crate::testing::body_json(resp).await
    }

    const EXPIRY_KEYS: [&str; 4] = ["expires_at", "expired", "downloads_closed", "uploads_open"];

    #[tokio::test]
    async fn event_info_reports_expiry() {
        use crate::error::now;
        use crate::expiry::test_times::set_expiry;

        let (app, ev, a, _) = setup().await;
        set_cover(&app, &ev, a);

        // No expiry: only `uploads_open`, which is false while uploads are off.
        let body = info(&app).await;
        for key in EXPIRY_KEYS {
            let want = (key == "uploads_open").then_some(&serde_json::Value::Bool(false));
            assert_eq!(body.get(key), want, "{key}: {body}");
        }
        assert_eq!(body["has_cover"], true);
        let uploads_on = pf_core::api::EventFeaturesPatch {
            uploads_enabled: Some(true),
            ..Default::default()
        };
        update(
            &app,
            &ev,
            EventUpdate {
                features: Some(uploads_on),
                ..Default::default()
            },
        );
        assert_eq!(info(&app).await["uploads_open"], true);

        let later = now() + 3600;
        set_expiry(&app, &ev, Some(later));
        let body = info(&app).await;
        assert_eq!(body["expires_at"], later);
        assert!(body.get("expired").is_none(), "{body}");
        assert!(body.get("downloads_closed").is_none(), "{body}");
        assert_eq!(body["has_cover"], true);
        assert_eq!(get(&app, COVER).await.status(), StatusCode::OK);

        let earlier = now() - 1;
        set_expiry(&app, &ev, Some(earlier));
        let body = info(&app).await;
        assert_eq!(body["expires_at"], earlier);
        assert_eq!(body["expired"], true);
        assert_eq!(body["downloads_closed"], true);
        assert_eq!(body["uploads_open"], false);
        assert_eq!(body["has_cover"], false);
        assert_eq!(body["status"], "open", "expiry never changes the status");
        both_404(&app).await;
    }

    #[tokio::test]
    async fn phone_cover_is_720_wide() {
        let (app, ev, a, b) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        let first = phone_ok(&app).await;
        assert_eq!(dimensions(&first), (720, 480));
        assert_eq!(std::fs::read(cover_file(&app, &ev, a)).unwrap(), first);
        assert_eq!(phone_ok(&app).await, first);

        // Portrait: 720 wide, so the long edge is 1080.
        big_preview(&app, &ev, b, 1000, 1500);
        set_cover(&app, &ev, b);
        let portrait = phone_ok(&app).await;
        assert_eq!(dimensions(&portrait), (720, 1080));
        assert!(cover_file(&app, &ev, b).is_file());
    }

    #[tokio::test]
    async fn small_preview_is_served_as_is() {
        let (app, ev, a, _) = setup().await;
        set_cover(&app, &ev, a);
        let body = phone_ok(&app).await;
        assert_eq!(body, std::fs::read(preview_path(&app, &ev, a)).unwrap());
        assert!(!cover_folder(&app, &ev).exists());
    }

    #[tokio::test]
    async fn phone_cover_follows_the_cover_rules() {
        let (app, ev, a, _) = setup().await;
        both_404(&app).await;

        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        phone_ok(&app).await;
        assert!(cover_file(&app, &ev, a).is_file());

        let status = |s| EventUpdate {
            status: Some(s),
            ..Default::default()
        };
        update(&app, &ev, status(EventStatus::Closed));
        both_404(&app).await;
        update(&app, &ev, status(EventStatus::Open));
        phone_ok(&app).await;

        // Excluded after the file was made: the stored file stays on disk but is not served.
        app.state
            .store
            .set_photos_excluded(ev.id, &[a], true, 0)
            .unwrap();
        both_404(&app).await;
        assert!(cover_file(&app, &ev, a).is_file());
    }

    #[tokio::test]
    async fn a_cover_from_another_event_is_refused_for_phones() {
        let (app, ev, _, _) = setup().await;
        let beta = app.seed_event("Beta", "beta", &[]).await;
        let seed = SeedPhoto {
            rel_path: "x.png",
            left: [0, 0, 255],
            right: [0, 0, 255],
        };
        let x = app.seed_photo(&beta, seed, false);
        big_preview(&app, &beta, x, 1500, 1000);
        // Even a stored phone cover under alpha's folder is not served: the checks come first.
        let stored = cover_file(&app, &ev, x);
        std::fs::create_dir_all(stored.parent().unwrap()).unwrap();
        std::fs::write(
            &stored,
            std::fs::read(preview_path(&app, &beta, x)).unwrap(),
        )
        .unwrap();
        set_cover(&app, &ev, x);
        both_404(&app).await;
    }

    /// A phone request answered while `PHONE_COVER_LOCK` is held, so without making anything.
    async fn phone_ok_without_the_lock(app: &TestApp) -> Vec<u8> {
        let _held = super::PHONE_COVER_LOCK.lock().await;
        tokio::time::timeout(std::time::Duration::from_secs(10), phone_ok(app))
            .await
            .expect("answered without taking the lock")
    }

    #[tokio::test]
    async fn serving_the_preview_is_remembered_until_it_changes() {
        let (app, ev, a, _) = setup().await;
        set_cover(&app, &ev, a);
        let preview = preview_path(&app, &ev, a);
        let small = std::fs::read(&preview).unwrap();
        assert_eq!(phone_ok(&app).await, small);
        assert_eq!(phone_ok_without_the_lock(&app).await, small);

        // Not decodable: served as it is, and remembered too.
        std::fs::write(&preview, b"not a jpeg").unwrap();
        assert_eq!(phone_ok(&app).await, b"not a jpeg");
        assert_eq!(phone_ok_without_the_lock(&app).await, b"not a jpeg");
        assert!(!cover_folder(&app, &ev).exists());

        // A rebuilt preview is looked at again.
        big_preview(&app, &ev, a, 1500, 1000);
        assert_eq!(dimensions(&phone_ok(&app).await), (720, 480));
        assert!(cover_file(&app, &ev, a).is_file());
    }

    #[tokio::test]
    async fn an_empty_stored_cover_is_made_again() {
        let (app, ev, a, _) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        std::fs::create_dir_all(cover_folder(&app, &ev)).unwrap();
        std::fs::write(cover_file(&app, &ev, a), b"").unwrap();
        let body = phone_ok(&app).await;
        assert_eq!(dimensions(&body), (720, 480));
        assert_eq!(std::fs::read(cover_file(&app, &ev, a)).unwrap(), body);
    }

    #[tokio::test]
    async fn a_stale_file_that_cannot_be_removed_does_not_stop_the_cover() {
        let (app, ev, a, b) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        // Read-only: on Windows it cannot be removed.
        let stale = cover_file(&app, &ev, b);
        std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
        std::fs::write(&stale, b"old").unwrap();
        let mut perms = std::fs::metadata(&stale).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&stale, perms.clone()).unwrap();

        let body = phone_ok(&app).await;
        assert_eq!(dimensions(&body), (720, 480));
        assert_eq!(std::fs::read(cover_file(&app, &ev, a)).unwrap(), body);

        if stale.exists() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            std::fs::set_permissions(&stale, perms).unwrap();
        }
    }

    /// A cover stored under the name used before the colour fix (`<photo>.jpg`) has wrong
    /// colours: it is not served, a new one is made, and the old file is deleted.
    #[tokio::test]
    async fn a_cover_from_before_the_colour_fix_is_made_again() {
        let (app, ev, a, _) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        let old = cover_folder(&app, &ev).join(format!("{a}.jpg"));
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        let old_bytes = pf_imaging::encode_jpeg(&pf_imaging::RgbImage::new(720, 480), 85).unwrap();
        std::fs::write(&old, &old_bytes).unwrap();

        let body = phone_ok(&app).await;
        assert_ne!(body, old_bytes);
        assert_eq!(dimensions(&body), (720, 480));
        assert_eq!(std::fs::read(cover_file(&app, &ev, a)).unwrap(), body);
        assert_eq!(
            files_in(&cover_folder(&app, &ev)),
            vec![format!("{a}.v2.jpg")]
        );
    }

    /// A preview written before the colour fix (one baseline scan per component, which our
    /// decoder misreads): phones get it as it is rather than a cover with wrong colours.
    #[tokio::test]
    async fn a_preview_from_before_the_colour_fix_is_served_as_is() {
        let (app, ev, a, _) = setup().await;
        set_cover(&app, &ev, a);
        let red = [230u8, 20, 20].repeat(1500 * 1000);
        let img = pf_imaging::RgbImage::from_raw(1500, 1000, red).unwrap();
        let mut old = Vec::new();
        let mut enc = jpeg_encoder::Encoder::new(&mut old, 85);
        enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
        enc.set_optimized_huffman_tables(true);
        enc.encode(img.as_raw(), 1500, 1000, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        assert!(!pf_imaging::decodes_correctly(&old));
        std::fs::write(preview_path(&app, &ev, a), &old).unwrap();

        assert_eq!(phone_ok(&app).await, old);
        assert!(!cover_folder(&app, &ev).exists());
    }

    #[tokio::test]
    async fn changing_the_cover_replaces_the_stored_file() {
        let (app, ev, a, b) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        big_preview(&app, &ev, b, 1500, 1000);
        set_cover(&app, &ev, a);
        phone_ok(&app).await;
        set_cover(&app, &ev, b);
        phone_ok(&app).await;
        assert_eq!(
            files_in(&cover_folder(&app, &ev)),
            vec![format!("{b}.v2.jpg")]
        );
    }

    #[tokio::test]
    async fn a_deleted_cover_folder_is_made_again() {
        let (app, ev, a, _) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        let first = phone_ok(&app).await;
        std::fs::remove_dir_all(cover_folder(&app, &ev)).unwrap();
        let again = phone_ok(&app).await;
        assert_eq!(dimensions(&again), dimensions(&first));
        assert!(cover_file(&app, &ev, a).is_file());
    }

    #[tokio::test]
    async fn plain_cover_is_unchanged() {
        let (app, ev, a, _) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        let preview = std::fs::read(preview_path(&app, &ev, a)).unwrap();
        for uri in [COVER, "/e/alpha/api/cover?size=other"] {
            let resp = get(&app, uri).await;
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
            assert_eq!(resp.headers()[header::CACHE_CONTROL], "public, max-age=300");
            assert_eq!(body_bytes(resp).await, preview, "{uri}");
        }
        assert!(!cover_folder(&app, &ev).exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn thirty_first_requests_make_one_file() {
        let (app, ev, a, _) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        set_cover(&app, &ev, a);
        let mut set = tokio::task::JoinSet::new();
        for _ in 0..30 {
            let router = app.public.clone();
            set.spawn(async move {
                let req = Request::builder().uri(PHONE).body(Body::empty()).unwrap();
                let resp = call(&router, req).await;
                assert_eq!(resp.status(), StatusCode::OK);
                body_bytes(resp).await
            });
        }
        let bodies = set.join_all().await;
        assert!(bodies.iter().all(|b| *b == bodies[0]));
        assert_eq!(dimensions(&bodies[0]), (720, 480));
        assert_eq!(
            files_in(&cover_folder(&app, &ev)),
            vec![format!("{a}.v2.jpg")]
        );
    }

    /// A rebuild replacing the preview while a phone cover is made from the old one.
    #[tokio::test]
    async fn a_cover_made_from_a_replaced_preview_is_dropped() {
        let (app, ev, a, _) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        let preview = preview_path(&app, &ev, a);
        let small = cover_file(&app, &ev, a);
        std::fs::create_dir_all(small.parent().unwrap()).unwrap();
        let stamp = super::preview_stamp(&preview).await.unwrap();

        // Unchanged: kept.
        std::fs::write(&small, b"cover").unwrap();
        assert!(super::made_from_current(&preview, stamp, &small).await);
        assert!(small.is_file());

        // Rebuilt meanwhile: deleted, and phones get the new preview.
        big_preview(&app, &ev, a, 1600, 1000);
        assert!(!super::made_from_current(&preview, stamp, &small).await);
        assert!(!small.exists());
        assert!(
            !super::made_from_current(&preview, stamp, &small).await,
            "already gone"
        );

        set_cover(&app, &ev, a);
        let body = phone_ok(&app).await;
        assert_eq!(
            dimensions(&body),
            (720, 450),
            "made again from the new preview"
        );
    }
}

#[cfg(test)]
mod people_tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use pf_core::api::{CleanupMode, EventFeaturesPatch, LinkKind};
    use serde_json::Value;

    use super::super::people_fx::{GREEN, Px, RED, fixture};
    use crate::testing::{body_json, call};

    /// `GET /event` without a session.
    async fn public(px: &Px, query: &str) -> Value {
        let req = Request::get(format!("/e/alpha/api/event{query}"))
            .body(Body::empty())
            .unwrap();
        let resp = call(&px.app.public, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        body_json(resp).await
    }

    #[tokio::test]
    async fn event_info_reports_family_cleanup_and_link_state() {
        let px = fixture().await;
        let green = px.people(&[GREEN])[0];
        px.name(green, "Greta Green");
        let (link, token) = px.link(LinkKind::Person, green);

        let plain = public(&px, "").await;
        assert_eq!(plain["guest_family"], true);
        assert_eq!(plain["cleanup"], "collapse");
        assert!(plain.get("link_ok").is_none(), "absent without k");
        assert_eq!(public(&px, &format!("?k={token}")).await["link_ok"], true);
        assert_eq!(public(&px, "?k=nope").await["link_ok"], false);

        px.features(EventFeaturesPatch {
            guest_family: Some(false),
            cleanup: Some(CleanupMode::Off),
            ..Default::default()
        });
        let off = public(&px, &format!("?k={token}")).await;
        assert_eq!(
            (&off["guest_family"], &off["cleanup"]),
            (&Value::from(false), &Value::from("off"))
        );
        px.features(EventFeaturesPatch {
            guest_family: Some(true),
            person_links: Some(false),
            ..Default::default()
        });
        assert_eq!(public(&px, &format!("?k={token}")).await["link_ok"], false);
        px.features(EventFeaturesPatch {
            person_links: Some(true),
            ..Default::default()
        });

        // A session: the family count, and the label while the link is live.
        let visitor = px.enter("Lena", Some(&token)).await;
        let plain_guest = px.enter("Ann", None).await;
        px.selfie(&plain_guest, RED, RED, false).await;
        px.selfie(&plain_guest, GREEN, GREEN, true).await;
        let session = |v: Value| v["session"].clone();
        let lena = session(body_json(px.get(&visitor, "event").await).await);
        assert_eq!(lena["link_label"], "Greta Green");
        assert!(lena.get("family_count").is_none(), "none added");
        let ann = session(body_json(px.get(&plain_guest, "event").await).await);
        assert!(ann.get("link_label").is_none());
        assert_eq!(ann["family_count"], 1);
        assert_eq!(ann["has_selfie"], true);

        px.revoke(link);
        assert_eq!(public(&px, &format!("?k={token}")).await["link_ok"], false);
        let lena = session(body_json(px.get(&visitor, &format!("event?k={token}")).await).await);
        assert!(lena.get("link_label").is_none(), "a dead link has no label");
    }
}
