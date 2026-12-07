//! `GET /event` (landing page data) and `GET /cover` (the one image served without a session).

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use pf_core::api::{EventPublic, EventStatus, GuestSessionInfo};
use pf_core::config::{COVER_PHONE_WIDTH, MAX_DECODE_PIXELS, PREVIEW_QUALITY};
use serde::Deserialize;

use super::{SlugPath, serve_file};
use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

/// Public event info; `session` is set when the request carries a valid session cookie for
/// this event (a closed event answers with `session: null`).
pub(super) async fn event_info(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    session: Option<GuestSession>,
) -> ApiResult<Json<EventPublic>> {
    let ev = db(&state, move |s| s.get_event_by_slug(&slug))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let session = session
        .filter(|s| s.event.id == ev.id)
        .map(|s| GuestSessionInfo {
            has_selfie: state.guest_mem.selfie(s.guest.id).is_some(),
            name: s.guest.name,
        });
    Ok(Json(EventPublic {
        has_cover: ev.cover_photo_id.is_some() && ev.status != EventStatus::Closed,
        slug: ev.slug,
        name: ev.name,
        status: ev.status,
        require_contact: ev.require_contact,
        theme: ev.theme,
        allow_all_photos: ev.allow_all_photos,
        download_mode: ev.download_mode,
        session,
        derivative_rev: Some(ev.derivative_rev),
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

/// The preview of the owner-picked cover photo; 404 when none is set, the event is closed, or
/// the id is not a shared photo of this event. With `?size=phone`, a copy [`COVER_PHONE_WIDTH`]
/// px wide (made on first request), or the preview itself when it is no wider.
pub(super) async fn cover(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    query: Result<Query<CoverQuery>, QueryRejection>,
) -> ApiResult<Response> {
    let phone = matches!(query, Ok(Query(CoverQuery { size: Some(ref s) })) if s == "phone");
    let ev = db(&state, move |s| s.get_event_by_slug(&slug))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let photo_id = match ev.cover_photo_id {
        Some(id) if ev.status != EventStatus::Closed => id,
        _ => return Err(ApiError::not_found()),
    };
    let event_id = ev.id;
    db(&state, move |s| s.get_shared_photo(event_id, photo_id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let cache = state.cache_dir();
    let (_, preview) = pf_indexer::cache_paths(&cache, event_id, photo_id);
    if phone {
        let small = pf_indexer::cover_path(&cache, event_id, photo_id);
        if let Ok(resp) = serve_file(&small, "image/jpeg", COVER_CACHE, None).await {
            return Ok(resp);
        }
        let _guard = PHONE_COVER_LOCK.lock().await;
        if let Ok(resp) = serve_file(&small, "image/jpeg", COVER_CACHE, None).await {
            return Ok(resp);
        }
        let dir = pf_indexer::cover_dir(&cache, event_id);
        let src = preview.clone();
        let made = tokio::task::spawn_blocking(move || make_phone_cover(&src, &dir, &small))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e)));
        match made {
            Ok(Some(small)) => {
                if let Ok(resp) = serve_file(&small, "image/jpeg", COVER_CACHE, None).await {
                    return Ok(resp);
                }
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("phone cover for event {event_id} not made: {e}"),
        }
    }
    serve_file(&preview, "image/jpeg", COVER_CACHE, None)
        .await
        .map_err(|_| ApiError::not_found())
}

/// Blocking: writes the phone-sized copy of `preview` to `dest` (in `dir`, after removing every
/// other file there) and returns its path, or `None` when the preview is no wider than
/// [`COVER_PHONE_WIDTH`] and is served as it is.
fn make_phone_cover(
    preview: &std::path::Path,
    dir: &std::path::Path,
    dest: &std::path::Path,
) -> std::io::Result<Option<std::path::PathBuf>> {
    let bytes = std::fs::read(preview)?;
    let img = pf_imaging::decode_oriented(&bytes, MAX_DECODE_PIXELS).map_err(other)?;
    let (w, h) = img.dimensions();
    if w <= COVER_PHONE_WIDTH {
        return Ok(None);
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
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() {
            std::fs::remove_file(&path)?;
        }
    }
    let tmp = dest.with_extension("jpg.tmp");
    std::fs::write(&tmp, jpeg)?;
    std::fs::rename(&tmp, dest)?;
    Ok(Some(dest.to_path_buf()))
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
    async fn changing_the_cover_replaces_the_stored_file() {
        let (app, ev, a, b) = setup().await;
        big_preview(&app, &ev, a, 1500, 1000);
        big_preview(&app, &ev, b, 1500, 1000);
        set_cover(&app, &ev, a);
        phone_ok(&app).await;
        set_cover(&app, &ev, b);
        phone_ok(&app).await;
        assert_eq!(files_in(&cover_folder(&app, &ev)), vec![format!("{b}.jpg")]);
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
        assert_eq!(files_in(&cover_folder(&app, &ev)), vec![format!("{a}.jpg")]);
    }
}
