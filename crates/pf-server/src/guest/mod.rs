//! Guest API, mounted at `/e/{slug}/api` on both listeners.
//!
//! Every photo, thumbnail, preview and zip needs a session for the event in the path
//! ([`GuestSession`]). With "All photos" off, a guest may open only photos in their matching set
//! at the loosest threshold they can reach (`adjust = +GUEST_ADJUST_MAX`); see
//! [`accessible_photo`].
//!
//! A photo the owner marked as not shared does not exist for guests: this module reads photos
//! only through the store's `*_shared_*` queries and searches with
//! `search_expanded_excluding`, so every route answers an excluded id exactly like an unknown
//! one, from the moment it is excluded (also for a guest whose allowed set still holds it).

use std::collections::HashSet;
use std::path::{Component, Path};

use axum::Router;
use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pf_core::api::LogKind;
use pf_core::config::{GUEST_ADJUST_MAX, GUEST_ADJUST_STEP, UPLOAD_BODY_HARD_MAX};
use pf_core::types::{GuestId, PhotoId};
use pf_search::PhotoMatch;
use pf_store::{EventRow, NewLogEntry, PhotoRow};
use serde::Deserialize;
use tokio_util::io::ReaderStream;

use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

mod collapse;
mod enter;
mod event;
mod family;
mod heartbeat;
mod images;
mod link;
mod not_me;
mod original;
mod photos;
mod selfie;
mod thumbs;
mod uploads;
mod zip;

#[cfg(test)]
mod tests;

/// Thumbnails and previews: a changed file gets a new photo id and ids are never reused
/// (AUTOINCREMENT, migration 002), so an image URL always names the same picture.
///
/// Excluding a photo does not change this. The server refuses an excluded photo at once and an
/// open guest page drops it within one heartbeat (`X-Exclusion-Rev`), but bytes a browser
/// already holds cannot be recalled; revalidating instead would cost one request per thumbnail
/// per visit through a tunnel with a request cap.
const IMMUTABLE: &str = "private, max-age=31536000, immutable";

/// Every row of the Guest HTTP table.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/event", get(event::event_info))
        .route("/cover", get(event::cover))
        .route("/enter", post(enter::enter))
        .route("/selfie", post(selfie::upload))
        .route("/selfie/{ticket}", get(selfie::status))
        .route("/photos", get(photos::photos))
        .route("/photo-ids", get(photos::photo_ids))
        .route("/thumbs", get(thumbs::batch))
        .route("/photos/{id}/thumb", get(images::thumb))
        .route("/photos/{id}/preview", get(images::preview))
        .route("/photos/{id}/download", get(images::download))
        .route("/zip", post(zip::zip))
        .route("/heartbeat", post(heartbeat::heartbeat))
        .route("/family", get(family::info))
        .route("/family/clear", post(family::clear))
        .route("/not-me", post(not_me::set))
        .route(
            "/uploads",
            get(uploads::info)
                .post(uploads::receive)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_HARD_MAX)),
        )
}

/// The `{slug}` path parameter (other parameters are ignored).
#[derive(Deserialize)]
struct SlugPath {
    slug: String,
}

/// 422 `invalid`.
fn invalid(message: &str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", message)
}

/// 429 `rate_limited` with a retry delay.
fn rate_limited(retry_after_secs: u32) -> ApiError {
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many tries. Please wait a moment.",
    )
    .retry_after(retry_after_secs.max(1))
}

/// `match_threshold − adjust × GUEST_ADJUST_STEP`, with `adjust` clamped to ±`GUEST_ADJUST_MAX`.
fn threshold(event: &EventRow, adjust: i8) -> f32 {
    let adjust = adjust.clamp(-GUEST_ADJUST_MAX, GUEST_ADJUST_MAX);
    event.match_threshold - f32::from(adjust) * GUEST_ADJUST_STEP
}

/// Blocking: the guest's matches at `adjust`, best score first. Also replaces the guest's
/// allowed set with the matches at the loosest reachable threshold. Photos that are not shared
/// neither match nor feed the query expansion, so they are never in the matches or their count.
///
/// The allowed set also keeps the not-shared photos the guest would match if they were shared.
/// That grants nothing while they are excluded (every route reads photos through the shared-only
/// queries, so they are refused like unknown ids), but sharing one again restores it at once,
/// without waiting for the guest's next search.
fn refresh_matches(
    state: &AppState,
    event: &EventRow,
    guest: GuestId,
    selfie: &[f32],
    adjust: i8,
) -> pf_core::Result<Vec<PhotoMatch>> {
    let index = pf_indexer::ensure_index_loaded(&state.store, &state.registry, event.id)?;
    let index = index.read();
    // Read the exclusions after taking the index lock: the indexer writes a photo's row before
    // it takes the write lock to add its faces, so every id in the index we now hold is already
    // in the database and covered by this snapshot.
    let excluded = state.store.list_excluded_photo_ids(event.id)?;
    let loosest_threshold = threshold(event, GUEST_ADJUST_MAX);
    let loosest = index.search_expanded_excluding(selfie, loosest_threshold, &excluded);
    let mut allowed: HashSet<PhotoId> = loosest.iter().map(|m| m.photo_id).collect();
    if !excluded.is_empty() {
        let unfiltered =
            index.search_expanded_excluding(selfie, loosest_threshold, &HashSet::new());
        allowed.extend(
            unfiltered
                .into_iter()
                .map(|m| m.photo_id)
                .filter(|id| excluded.contains(id)),
        );
    }
    state.guest_mem.set_allowed(guest, allowed);
    if adjust >= GUEST_ADJUST_MAX {
        Ok(loosest)
    } else {
        Ok(index.search_expanded_excluding(selfie, threshold(event, adjust), &excluded))
    }
}

/// The session guest's matches at `adjust` (409 `no_selfie` without a selfie).
async fn guest_matches(
    state: &AppState,
    session: &GuestSession,
    adjust: Option<i8>,
) -> ApiResult<Vec<PhotoMatch>> {
    let selfie = state.guest_mem.selfie(session.guest.id).ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "no_selfie",
            "Take a selfie to find your photos.",
        )
    })?;
    let (state, event, guest) = (state.clone(), session.event.clone(), session.guest.id);
    tokio::task::spawn_blocking(move || {
        refresh_matches(&state, &event, guest, &selfie, adjust.unwrap_or(0))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::from)
}

/// The access rule for one photo: it belongs to the session's event, it is shared with guests
/// (checked on every request, not only when the allowed set was built) and, when "All photos"
/// is off, it is in the guest's allowed set. Anything else is 404 `not_found`.
async fn accessible_photo(
    state: &AppState,
    session: &GuestSession,
    id: PhotoId,
) -> ApiResult<PhotoRow> {
    if !may_open(state, session, id) {
        return Err(ApiError::not_found());
    }
    let event = session.event.id;
    db(state, move |s| s.get_shared_photo(event, id))
        .await?
        .ok_or_else(ApiError::not_found)
}

/// [`accessible_photo`] for many ids in one database call: the photos the guest may open, in
/// the order of `ids`. An id that fails the rule is left out, with nothing to say why.
async fn accessible_photos(
    state: &AppState,
    session: &GuestSession,
    ids: &[PhotoId],
) -> ApiResult<Vec<PhotoRow>> {
    let ids: Vec<PhotoId> = ids
        .iter()
        .copied()
        .filter(|&id| may_open(state, session, id))
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let event = session.event.id;
    db(state, move |s| s.get_shared_photos_by_ids(event, &ids)).await
}

/// The allowed-set half of the access rule (the event and shared halves are checked by the
/// query).
fn may_open(state: &AppState, session: &GuestSession, id: PhotoId) -> bool {
    session.event.allow_all_photos || state.guest_mem.allowed(session.guest.id, id)
}

fn log_entry(
    event_id: i64,
    guest_id: Option<GuestId>,
    kind: LogKind,
    detail: serde_json::Value,
    client: &ClientInfo,
) -> NewLogEntry {
    NewLogEntry {
        ts: now(),
        event_id,
        guest_id,
        kind,
        detail,
        ip: Some(client.ip.clone()),
        country: client.country.clone(),
        user_agent: (!client.user_agent.is_empty()).then(|| client.user_agent.clone()),
    }
}

/// Writes an access-log row; a failure is logged, never shown to the guest.
async fn log(state: &AppState, entry: NewLogEntry) {
    if let Err(e) = db(state, move |s| s.log_access(entry)).await {
        tracing::warn!("access log write failed: {e}");
    }
}

/// Streams a regular file. `Err` when it is missing, unreadable or not a file.
async fn serve_file(
    path: &Path,
    content_type: &str,
    cache_control: &'static str,
    disposition: Option<String>,
) -> std::io::Result<Response> {
    let file = tokio::fs::File::open(path).await?;
    let meta = file.metadata().await?;
    if !meta.is_file() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(serve_open(
        file,
        meta.len(),
        content_type,
        cache_control,
        disposition,
    ))
}

/// Streams an already opened regular file of `len` bytes.
fn serve_open(
    file: tokio::fs::File,
    len: u64,
    content_type: &str,
    cache_control: &'static str,
    disposition: Option<String>,
) -> Response {
    let mut resp = Response::new(Body::from_stream(ReaderStream::new(file)));
    let headers = resp.headers_mut();
    let content_type = HeaderValue::from_str(content_type)
        .unwrap_or(HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::CONTENT_TYPE, content_type);
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    if let Some(d) = disposition.and_then(|d| HeaderValue::from_str(&d).ok()) {
        headers.insert(header::CONTENT_DISPOSITION, d);
    }
    resp
}

/// True when `rel_path` is non-empty and made only of plain components (no `..`, root or drive
/// prefix), so it can neither leave a folder nor become an unsafe zip entry name.
fn is_inside(rel_path: &str) -> bool {
    !rel_path.is_empty()
        && Path::new(rel_path)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Last segment of a forward-slash relative path.
fn basename(rel_path: &str) -> &str {
    rel_path.rsplit('/').next().unwrap_or(rel_path)
}

/// `rel_path` with the extension of its last segment replaced by `.jpg`.
fn with_jpg_ext(rel_path: &str) -> String {
    let start = rel_path.rfind('/').map_or(0, |i| i + 1);
    match rel_path[start..].rfind('.') {
        Some(dot) if dot > 0 => format!("{}.jpg", &rel_path[..start + dot]),
        _ => format!("{rel_path}.jpg"),
    }
}

/// `attachment; filename="..."`, plus an RFC 5987 `filename*` when the name is not plain ASCII.
fn attachment(filename: &str) -> String {
    let plain = |c: char| (c.is_ascii_graphic() || c == ' ') && c != '"' && c != '\\';
    if filename.chars().all(plain) {
        return format!("attachment; filename=\"{filename}\"");
    }
    let fallback: String = filename
        .chars()
        .map(|c| if plain(c) && c != '%' { c } else { '_' })
        .collect();
    let mut encoded = String::new();
    for b in filename.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            encoded.push(char::from(b));
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

/// For routes a browser opens directly (the zip form post, the single download link): a refusal
/// becomes a small HTML page when the request accepts `text/html`, else the usual JSON body.
fn page_or_json(result: ApiResult<Response>, headers: &HeaderMap, slug: &str) -> Response {
    match result {
        Ok(resp) => resp,
        Err(e) if wants_html(headers) => html_error(slug, &e),
        Err(e) => e.into_response(),
    }
}

fn wants_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/html"))
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The refusal as a small page with a link back to the gallery; same status code and
/// `Retry-After`.
fn html_error(slug: &str, e: &ApiError) -> Response {
    let mut back = String::from("/e/");
    for b in slug.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            back.push(char::from(b));
        } else {
            back.push_str(&format!("%{b:02X}"));
        }
    }
    back.push('/');
    let page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Download unavailable</title></head>\
         <body style=\"font-family:system-ui,sans-serif;max-width:32rem;margin:3rem auto;padding:0 1rem;line-height:1.5\">\
         <h1 style=\"font-size:1.25rem\">Download unavailable</h1><p>{}</p>\
         <p><a href=\"{}\">Back to the photos</a></p></body></html>\n",
        escape_html(e.message()),
        escape_html(&back),
    );
    let mut resp = (e.status(), page).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(secs) = e.retry_after_secs() {
        headers.insert(header::RETRY_AFTER, HeaderValue::from(secs));
    }
    resp
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn html_is_escaped() {
        assert_eq!(
            escape_html("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }

    #[test]
    fn file_names() {
        assert_eq!(basename("a/b/c.png"), "c.png");
        assert_eq!(basename("c.png"), "c.png");
        assert_eq!(with_jpg_ext("a/b/c.png"), "a/b/c.jpg");
        assert_eq!(with_jpg_ext("a.b/c"), "a.b/c.jpg");
        assert_eq!(with_jpg_ext(".hidden"), ".hidden.jpg");
        assert_eq!(attachment("r1.png"), "attachment; filename=\"r1.png\"");
        assert_eq!(
            attachment("Ünï \"q\".jpg"),
            "attachment; filename=\"_n_ _q_.jpg\"; filename*=UTF-8''%C3%9Cn%C3%AF%20%22q%22.jpg"
        );
    }

    #[test]
    fn relative_paths_stay_inside_the_folder() {
        assert!(is_inside("sub dir/a.jpg"));
        assert!(is_inside("./a.jpg"));
        for bad in ["../a.jpg", "sub/../../a.jpg", "/etc/passwd", ""] {
            assert!(!is_inside(bad), "{bad}");
        }
        #[cfg(windows)]
        for bad in ["C:\\x.jpg", "..\\a.jpg", "\\\\server\\share\\a.jpg"] {
            assert!(!is_inside(bad), "{bad}");
        }
    }
}
