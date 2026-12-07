//! Thumbnails, previews and single-photo downloads. Each one applies the access rule
//! ([`super::accessible_photo`]): a photo of another event, or one outside the guest's allowed
//! set while "All photos" is off, is 404 `not_found`.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use pf_core::api::{DownloadMode, LogKind};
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
    session: Result<GuestSession, ApiError>,
    client: ClientInfo,
) -> Response {
    let result = match session {
        Ok(session) => send_download(&state, &session, &client, &path.id).await,
        Err(e) => Err(e),
    };
    page_or_json(result, &headers, &path.slug)
}

async fn send_download(
    state: &AppState,
    session: &GuestSession,
    client: &ClientInfo,
    id: &str,
) -> ApiResult<Response> {
    let mode = session.event.download_mode;
    if mode == DownloadMode::None {
        return Err(downloads_disabled());
    }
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
                let opened = open_original(&session.event.photo_dir, &photo.rel_path).await;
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
