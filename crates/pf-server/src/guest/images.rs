//! Thumbnails, previews and single-photo downloads. Each one applies the access rule
//! ([`super::accessible_photo`]): a photo of another event, or one outside the guest's allowed
//! set while "All photos" is off, is 404 `not_found`.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use pf_core::api::{DownloadMode, LogKind};
use pf_core::sources::resolve;
use pf_core::types::PhotoId;
use serde::Deserialize;
use serde_json::json;

use super::original::{open_converted, open_original};
use super::{
    IMMUTABLE, accessible_photo, attachment, basename, log, log_entry, page_or_json, serve_file,
    serve_open, with_jpg_ext,
};
use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

#[derive(Deserialize)]
pub(super) struct PhotoPath {
    id: String,
}

impl PhotoPath {
    /// A non-numeric id names no photo.
    fn id(&self) -> ApiResult<PhotoId> {
        parse_id(&self.id)
    }
}

/// A non-numeric id names no photo.
fn parse_id(id: &str) -> ApiResult<PhotoId> {
    id.parse().map_err(|_| ApiError::not_found())
}

/// Download cache policy: the same URL can switch between original and preview.
const DOWNLOAD_CACHE: &str = "private, no-cache";

pub(super) async fn thumb(
    State(state): State<AppState>,
    session: GuestSession,
    Path(path): Path<PhotoPath>,
) -> ApiResult<Response> {
    let photo = accessible_photo(&state, &session, path.id()?).await?;
    let (thumb, _) = pf_indexer::cache_paths(&state.cache_dir(), photo.event_id, photo.id);
    serve_file(&thumb, "image/jpeg", IMMUTABLE, None)
        .await
        .map_err(|_| ApiError::not_found())
}

/// Logs `view`.
pub(super) async fn preview(
    State(state): State<AppState>,
    session: GuestSession,
    client: ClientInfo,
    Path(path): Path<PhotoPath>,
) -> ApiResult<Response> {
    let photo = accessible_photo(&state, &session, path.id()?).await?;
    let (_, preview) = pf_indexer::cache_paths(&state.cache_dir(), photo.event_id, photo.id);
    let resp = serve_file(&preview, "image/jpeg", IMMUTABLE, None)
        .await
        .map_err(|_| ApiError::not_found())?;
    // The source basename lets the owner find the photo; the id is kept for older readers.
    let detail = json!({ "photo_id": photo.id, "name": basename(&photo.rel_path) });
    let entry = log_entry(
        photo.event_id,
        Some(session.guest.id),
        LogKind::View,
        detail,
        &client,
    );
    log(&state, entry).await;
    Ok(resp)
}

pub(super) fn downloads_disabled() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "downloads_disabled",
        "Downloads are turned off for this event.",
    )
}

#[derive(Deserialize)]
pub(super) struct DownloadPath {
    slug: String,
    id: String,
}

/// The original (`originals`) or the preview JPEG (`previews`) as an attachment; logs
/// `download`. For a converted (HEIC) photo the original is its JPEG copy, named `<stem>.jpg`
/// ([`open_converted`]); the HEIC itself is never sent. An original or copy that is moved,
/// deleted or resolves outside its folder (through a link), or an original whose content is
/// HEIC though its row says otherwise, is 404 `file_missing`; see [`open_original`]. The guest page uses a plain
/// link, so refusals (including session errors) are a small HTML page for browsers.
pub(super) async fn download(
    State(state): State<AppState>,
    Path(path): Path<DownloadPath>,
    headers: HeaderMap,
    folder: Option<axum::Extension<super::FolderRoute>>,
    session: Result<GuestSession, ApiError>,
    client: ClientInfo,
) -> Response {
    let result = match session {
        Ok(session) => send_download(&state, &session, &client, &path.id).await,
        Err(e) => Err(e),
    };
    page_or_json(folder.is_some(), result, &headers, &path.slug)
}

fn download_mode(session: &GuestSession) -> ApiResult<DownloadMode> {
    let mode = session.event.download_mode;
    if mode == DownloadMode::None {
        return Err(downloads_disabled());
    }
    if crate::expiry::downloads_closed(&session.event, crate::error::now()) {
        return Err(crate::expiry::downloads_closed_error());
    }
    Ok(mode)
}

pub(super) async fn download_size(
    State(state): State<AppState>,
    session: GuestSession,
    axum::Json(mut selection): axum::Json<pf_core::api::PhotoIds>,
) -> ApiResult<axum::Json<Option<u64>>> {
    let mode = download_mode(&session)?;
    let ids = &mut selection.ids;
    if ids.is_empty() || ids.len() > pf_core::config::PAGE_MAX as usize {
        return Ok(axum::Json(None));
    }
    ids.sort_unstable();
    ids.dedup();
    let photos = super::accessible_photos(&state, &session, ids).await?;
    if photos.len() != ids.len() {
        return Err(ApiError::not_found());
    }
    let cache = state.cache_dir();
    let mut total = 0u64;
    for photo in photos {
        let bytes = if mode == DownloadMode::Previews {
            let (_, path) = pf_indexer::cache_paths(&cache, photo.event_id, photo.id);
            tokio::fs::symlink_metadata(path)
                .await
                .ok()
                .filter(|m| m.is_file())
                .map(|m| m.len())
        } else if photo.converted {
            open_converted(&cache, photo.event_id, photo.id)
                .await
                .ok()
                .map(|f| f.len)
        } else {
            Some(photo.file_size)
        };
        let Some(next) = bytes.and_then(|size| total.checked_add(size)) else {
            return Ok(axum::Json(None));
        };
        total = next;
    }
    Ok(axum::Json(Some(total)))
}

async fn send_download(
    state: &AppState,
    session: &GuestSession,
    client: &ClientInfo,
    id: &str,
) -> ApiResult<Response> {
    let mode = download_mode(session)?;
    let photo = accessible_photo(state, session, parse_id(id)?).await?;
    let name = basename(&photo.rel_path);
    // The filename the guest receives, also recorded in the log.
    let delivered: String;
    let resp = match mode {
        DownloadMode::Previews => {
            let (_, preview) =
                pf_indexer::cache_paths(&state.cache_dir(), photo.event_id, photo.id);
            delivered = with_jpg_ext(name);
            let disposition = attachment(&delivered);
            serve_file(&preview, "image/jpeg", DOWNLOAD_CACHE, Some(disposition))
                .await
                .map_err(|_| ApiError::not_found())?
        }
        _ => {
            // A converted (HEIC) photo is served only as its JPEG copy, never its source.
            // Streams from the handle the containment check opened, never from a path.
            let (opened, mime, filename) = if photo.converted {
                let opened = open_converted(&state.cache_dir(), photo.event_id, photo.id).await;
                (opened, "image/jpeg".to_owned(), with_jpg_ext(name))
            } else {
                // An approved guest upload lives in the data folder, not the photo folder.
                let (folder, rel) = resolve(
                    std::path::Path::new(&session.event.photo_dir),
                    &state.uploads_dir(),
                    photo.event_id,
                    &photo.rel_path,
                );
                let opened = open_original(&folder, rel).await;
                let mime = mime_guess::from_path(&photo.rel_path).first_or_octet_stream();
                (opened, mime.as_ref().to_owned(), name.to_owned())
            };
            let opened = opened.map_err(|e| match e.kind() {
                std::io::ErrorKind::InvalidInput if !photo.converted => ApiError::not_found(),
                _ => ApiError::new(
                    StatusCode::NOT_FOUND,
                    "file_missing",
                    "This photo's file has been moved or deleted.",
                ),
            })?;
            let resp = serve_open(
                opened.file,
                opened.len,
                &mime,
                DOWNLOAD_CACHE,
                Some(attachment(&filename)),
            );
            delivered = filename;
            resp
        }
    };
    let detail = json!({ "photo_id": photo.id, "mode": mode, "name": delivered });
    let entry = log_entry(
        photo.event_id,
        Some(session.guest.id),
        LogKind::Download,
        detail,
        client,
    );
    log(state, entry).await;
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;

    use crate::error::now;
    use crate::expiry::test_times::{set_downloads_until, set_expiry};
    use crate::testing::{SeedPhoto, body_bytes, body_json, call, test_app};

    async fn send(router: &Router, method: &str, uri: &str, cookie: &str, html: bool) -> Response {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie);
        if html {
            req = req.header(header::ACCEPT, "text/html");
        }
        let body = if method == "POST" {
            req = req.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
            Body::from("ids=1")
        } else {
            Body::empty()
        };
        call(router, req.body(body).unwrap()).await
    }

    #[tokio::test]
    async fn size_matches_the_permitted_download_and_refuses_unshared_ids() {
        let app = test_app().await;
        let ev = app
            .seed_event(
                "Alpha",
                "alpha",
                &[SeedPhoto {
                    rel_path: "sample.png",
                    left: [255, 0, 0],
                    right: [0, 0, 255],
                }],
            )
            .await;
        let id = app.state.store.list_shared_photo_ids(ev.id).unwrap()[0];
        let cookie = app.guest_cookie("alpha", "Ann").await;
        let estimate = |ids: Vec<i64>| {
            call(
                &app.public,
                Request::post("/e/alpha/api/download-size")
                    .header(header::COOKIE, &cookie)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::json!({"ids":ids}).to_string()))
                    .unwrap(),
            )
        };
        for mode in [
            super::DownloadMode::Originals,
            super::DownloadMode::Previews,
        ] {
            app.state
                .store
                .update_event(
                    ev.id,
                    pf_store::EventUpdate {
                        download_mode: Some(mode),
                        ..Default::default()
                    },
                )
                .unwrap();
            let file = send(
                &app.public,
                "GET",
                &format!("/e/alpha/api/photos/{id}/download"),
                &cookie,
                false,
            )
            .await;
            assert_eq!(file.status(), StatusCode::OK);
            assert_eq!(
                body_json(estimate(vec![id, id]).await).await,
                body_bytes(file).await.len()
            );
        }
        assert_eq!(
            estimate(vec![id, 999999]).await.status(),
            StatusCode::NOT_FOUND
        );
        app.state
            .store
            .update_event(
                ev.id,
                pf_store::EventUpdate {
                    download_mode: Some(super::DownloadMode::None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(estimate(vec![id]).await.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn downloads_close_before_the_link() {
        let app = test_app().await;
        let seed = SeedPhoto {
            rel_path: "a.png",
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Alpha", "alpha", &[seed]).await;
        let id = app.state.store.list_shared_photo_ids(ev.id).unwrap()[0];
        assert_eq!(id, 1, "the zip form below asks for photo 1");
        let cookie = app.guest_cookie("alpha", "Asha").await;
        let r = &app.public;
        let download = format!("/e/alpha/api/photos/{id}/download");
        assert_eq!(
            send(r, "GET", &download, &cookie, false).await.status(),
            StatusCode::OK
        );

        set_expiry(&app, &ev, Some(now() + 3600));
        set_downloads_until(&app, &ev, Some(now() - 1));
        let event = body_json(send(r, "GET", "/e/alpha/api/event", &cookie, false).await).await;
        assert_eq!(event["downloads_closed"], true);
        assert!(event.get("expired").is_none(), "{event}");

        let photos = send(r, "GET", "/e/alpha/api/photos?scope=all", &cookie, false).await;
        assert_eq!(photos.status(), StatusCode::OK);
        let preview = format!("/e/alpha/api/photos/{id}/preview");
        assert_eq!(
            send(r, "GET", &preview, &cookie, false).await.status(),
            StatusCode::OK
        );

        let resp = send(r, "GET", &download, &cookie, false).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let body = body_json(resp).await;
        assert_eq!(body["error"], "downloads_closed");
        assert_eq!(body["message"], "Downloads for this album have closed.");

        // The guest page posts the zip form as a navigation: a page, not JSON.
        let resp = send(r, "POST", "/e/alpha/api/zip", &cookie, true).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let ct = resp.headers()[header::CONTENT_TYPE].to_str().unwrap();
        assert!(ct.starts_with("text/html"), "{ct}");
        let page = String::from_utf8(body_bytes(resp).await.to_vec()).unwrap();
        assert!(
            page.contains("Downloads for this album have closed."),
            "{page}"
        );

        // Cleared: downloads follow the link again, which is still open.
        set_downloads_until(&app, &ev, None);
        assert_eq!(
            send(r, "GET", &download, &cookie, false).await.status(),
            StatusCode::OK
        );
    }
}
