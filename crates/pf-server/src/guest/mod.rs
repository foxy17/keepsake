//! Guest API, mounted at `/e/{slug}/api` on both listeners.
//!
//! Every photo, thumbnail, preview and zip needs a session for the event in the path
//! ([`GuestSession`]). With "All photos" off, a guest may open only photos in their matching set
//! at the loosest threshold they can reach (`adjust = +GUEST_ADJUST_MAX`), which also holds the
//! matches of the family members they added, and the photos of the person or family link they
//! came in through while that link is live; see [`accessible_photo`].
//!
//! No guest route returns a person id, a face or a person's name; the one exception is the
//! label of the link the guest came in through (`session.link_label`).
//!
//! A photo the owner marked as not shared does not exist for guests: this module reads photos
//! only through the store's `*_shared_*` queries and searches with
//! `search_expanded_excluding`, so every route answers an excluded id exactly like an unknown
//! one, from the moment it is excluded (also for a guest whose allowed set still holds it).

use std::collections::HashSet;
use std::path::{Component, Path};
use std::sync::Arc;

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
mod folder;
pub(crate) use folder::{FolderRoute, folder_router, folder_unavailable};
mod heartbeat;
mod images;
mod link;
mod not_me;
mod original;
pub use original::{Exact as ExactPath, open_inside};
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
        .route("/link", post(enter::attach_link))
        .route("/selfie", post(selfie::upload))
        .route("/selfie/{ticket}", get(selfie::status))
        .route("/photos", get(photos::photos))
        .route("/photo-ids", get(photos::photo_ids))
        .route("/thumbs", get(thumbs::batch))
        .route("/photos/{id}/thumb", get(images::thumb))
        .route("/photos/{id}/preview", get(images::preview))
        .route("/photos/{id}/download", get(images::download))
        .route("/download-size", post(images::download_size))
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

/// Every embedding's matches, from one read of the index.
struct Searched {
    /// The first embedding's (the guest's own selfie's) matches at the loosest reachable
    /// threshold, plus the not-shared photos it would match (see [`refresh_matches`]).
    allowed: HashSet<PhotoId>,
    /// The same for every later embedding (the family members), together.
    family_allowed: HashSet<PhotoId>,
    /// Each embedding's matches at `adjust`, best score first, in the order given.
    matches: Vec<Vec<PhotoMatch>>,
}

/// Blocking: searches the event for each of `embeddings`. Photos that are not shared neither
/// match nor feed the query expansion.
fn search_all(
    state: &AppState,
    event: &EventRow,
    embeddings: &[&[f32]],
    adjust: i8,
) -> pf_core::Result<Searched> {
    let index = pf_indexer::ensure_index_loaded(&state.store, &state.registry, event.id)?;
    let index = index.read();
    // Read the exclusions after taking the index lock: the indexer writes a photo's row before
    // it takes the write lock to add its faces, so every id in the index we now hold is already
    // in the database and covered by this snapshot.
    let excluded = state.store.list_excluded_photo_ids(event.id)?;
    let loosest_threshold = threshold(event, GUEST_ADJUST_MAX);
    let mut allowed = HashSet::new();
    let mut family_allowed = HashSet::new();
    let mut matches = Vec::with_capacity(embeddings.len());
    for (i, embedding) in embeddings.iter().enumerate() {
        let allowed = if i == 0 {
            &mut allowed
        } else {
            &mut family_allowed
        };
        let loosest = index.search_expanded_excluding(embedding, loosest_threshold, &excluded);
        allowed.extend(loosest.iter().map(|m| m.photo_id));
        if !excluded.is_empty() {
            let unfiltered =
                index.search_expanded_excluding(embedding, loosest_threshold, &HashSet::new());
            allowed.extend(
                unfiltered
                    .into_iter()
                    .map(|m| m.photo_id)
                    .filter(|id| excluded.contains(id)),
            );
        }
        matches.push(if adjust >= GUEST_ADJUST_MAX {
            loosest
        } else {
            index.search_expanded_excluding(embedding, threshold(event, adjust), &excluded)
        });
    }
    Ok(Searched {
        allowed,
        family_allowed,
        matches,
    })
}

/// The family members whose matches count for the guest: none while the owner has "Guests may
/// add family members" off.
fn members(state: &AppState, event: &EventRow, guest: GuestId) -> Vec<Arc<Vec<f32>>> {
    if event.features.guest_family {
        state.guest_mem.family(guest)
    } else {
        Vec::new()
    }
}

/// Blocking: the guest's matches at `adjust`, best score first. Also replaces the guest's
/// allowed set with the matches at the loosest reachable threshold of `selfie` and of every
/// family member the guest added. Photos that are not shared neither match nor feed the query
/// expansion, so they are never in the matches or their count.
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
    let members = members(state, event, guest);
    let mut embeddings: Vec<&[f32]> = vec![selfie];
    embeddings.extend(members.iter().map(|m| m.as_slice()));
    let mut searched = search_all(state, event, &embeddings, adjust)?;
    state
        .guest_mem
        .set_allowed_with_family(guest, searched.allowed, searched.family_allowed);
    Ok(searched.matches.swap_remove(0))
}

fn selfie_matches(
    state: &AppState,
    event: &EventRow,
    guest: GuestId,
    selfie: &[f32],
    adjust: i8,
    folder: Option<i64>,
) -> pf_core::Result<Vec<PhotoMatch>> {
    let Some(folder) = folder else {
        return refresh_matches(state, event, guest, selfie, adjust);
    };
    let index = pf_indexer::ensure_index_loaded(&state.store, &state.registry, event.id)?;
    let index = index.read();
    let ids = state.store.folder_photo_ids(event.id, folder)?;
    Ok(index.search_expanded_in(selfie, threshold(event, adjust), &ids.into_iter().collect()))
}

/// 409 `no_selfie`.
fn no_selfie() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "no_selfie",
        "Take a selfie to find your photos.",
    )
}

/// The session guest's matches at `adjust` (409 `no_selfie` without a selfie).
async fn guest_matches(
    state: &AppState,
    session: &GuestSession,
    adjust: Option<i8>,
) -> ApiResult<Vec<PhotoMatch>> {
    let selfie = state
        .guest_mem
        .selfie(session.guest.id)
        .ok_or_else(no_selfie)?;
    let folder = session.folder_id;
    let (state, event, guest) = (state.clone(), session.event.clone(), session.guest.id);
    tokio::task::spawn_blocking(move || {
        selfie_matches(&state, &event, guest, &selfie, adjust.unwrap_or(0), folder)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::from)
}

/// What the guest's memory says about opening a photo, before the database is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grant {
    /// The photo is browsable, or the photo is in the guest's own matches, or in their family
    /// members' matches while "Guests can add a family member" is on.
    Open,
    /// Only the link the guest came in through grants it; the link must still be live.
    Link(i64),
    No,
}

/// The in-memory half of the access rule. Family members' matches count only while "Guests can
/// add a family member" is on, so turning it off closes them at once. A link grant needs
/// "Person links allowed" and "People grouping" on (else the link's photos are forgotten at
/// once) and still has to be checked live in the database.
fn grant(state: &AppState, session: &GuestSession, photo: &PhotoRow, via_link: bool) -> Grant {
    let id = photo.id;
    let guest = session.guest.id;
    if (session.event.allow_all_photos && !photo.all_hidden)
        || state.guest_mem.allowed(guest, id)
        || (session.event.features.guest_family && state.guest_mem.family_allowed(guest, id))
    {
        return Grant::Open;
    }
    match session.guest.link_id {
        Some(link) if via_link => {
            if link::links_on(&session.event) {
                Grant::Link(link)
            } else {
                state.guest_mem.clear_link_allowed(guest);
                Grant::No
            }
        }
        _ => Grant::No,
    }
}

/// The access rule for one photo: it belongs to the session's event, it is shared with guests
/// (checked on every request, not only when the allowed set was built) and, when browsing
/// cannot grant it, it is in the guest's allowed set or granted by the guest's link. A photo granted by
/// the link alone is read together with the link's state ([`link::check`]): a link that is no
/// longer live grants nothing and its photos are forgotten, and a set computed before the
/// event's people or sharing changed is computed again first. Anything else is 404 `not_found`.
async fn accessible_photo(
    state: &AppState,
    session: &GuestSession,
    id: PhotoId,
) -> ApiResult<PhotoRow> {
    accessible_photos(state, session, &[id])
        .await?
        .pop()
        .ok_or_else(ApiError::not_found)
}

/// [`accessible_photo`] for many ids in one database call (one link check for the whole
/// batch): the photos the guest may open, in the order of `ids`. An id that fails the rule is
/// left out, with nothing to say why.
async fn accessible_photos(
    state: &AppState,
    session: &GuestSession,
    ids: &[PhotoId],
) -> ApiResult<Vec<PhotoRow>> {
    let ids = ids.to_vec();
    if let Some(folder) = session.folder_id {
        let event = session.event.id;
        return db(state, move |s| s.shared_folder_photos(event, folder, &ids)).await;
    }
    let guest = session.guest.id;
    let session = session.clone();
    let app = state.clone();
    let (check, photos) = db(state, move |s| {
        let photos = s.get_shared_photos_by_ids(session.event.id, &ids)?;
        let snapshot = app.guest_mem.link_snapshot(guest);
        let mut check: Option<link::LinkCheck> = None;
        let mut allowed = Vec::with_capacity(photos.len());
        for photo in photos {
            // After expiry there is no set. A missing stamp forces a fresh link membership check.
            let via_link = snapshot
                .as_ref()
                .is_none_or(|(ids, _)| ids.contains(&photo.id));
            if !session.event.allow_all_photos
                && !photo.all_hidden
                && s.is_shared_highlight(session.event.id, photo.id)?
            {
                allowed.push(photo);
                continue;
            }
            match grant(&app, &session, &photo, via_link) {
                Grant::Open => allowed.push(photo),
                Grant::Link(link) => {
                    let checked = match &check {
                        Some(c) => c,
                        None => check.insert(link::check(
                            s,
                            &session.event,
                            link,
                            snapshot.as_ref().and_then(|(_, stamp)| *stamp),
                        )?),
                    };
                    if checked.grants(photo.id) {
                        allowed.push(photo);
                    }
                }
                Grant::No => {}
            }
        }
        Ok((check, allowed))
    })
    .await?;
    if let Some(check) = check {
        check.remember(state, guest);
    }
    Ok(photos)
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
fn page_or_json(
    folder: bool,
    result: ApiResult<Response>,
    headers: &HeaderMap,
    slug: &str,
) -> Response {
    match result {
        Ok(resp) => resp,
        Err(e) if wants_html(headers) => html_error(folder, slug, &e),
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
fn html_error(folder: bool, slug: &str, e: &ApiError) -> Response {
    let mut back = String::from(if folder { "/s/" } else { "/e/" });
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

/// Shared by the person-link, family and "Not me" tests: event "Alpha" (slug and password
/// "alpha", "All photos" off) holding `r1` RED|RED, `r2` RED|RED, `rg` RED|GREEN, `g1`
/// GREEN|GREEN, `gb` GREEN|BLUE, `b1` BLUE|BLUE and `k` BLACK|BLACK. Each non-black colour is one
/// `FakeAnalyzer` face, and every face is a main subject.
#[cfg(test)]
pub(super) mod people_fx {
    use std::collections::HashSet;

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::api::{
        EventFeaturesPatch, FamilyPatch, FamilyStatus, LinkKind, PhotoIds, PhotoPage, SelfieStatus,
        SelfieTicket,
    };
    use pf_core::fake::FakeAnalyzer;
    use pf_core::traits::FaceAnalyzer;
    use pf_core::types::{AnalyzeOpts, GuestId};
    use pf_store::{EventRow, EventUpdate, GroupWrite};
    use serde_json::{Value, json};

    use crate::error::now;
    use crate::testing::{SeedPhoto, TestApp, body_bytes, body_json, call, test_app};

    pub const RED: [u8; 3] = [255, 0, 0];
    pub const GREEN: [u8; 3] = [0, 255, 0];
    pub const BLUE: [u8; 3] = [0, 0, 255];
    pub const BLACK: [u8; 3] = [0, 0, 0];

    pub struct Px {
        pub app: TestApp,
        pub ev: EventRow,
    }

    pub async fn fixture() -> Px {
        let app = test_app().await;
        let photo = |rel_path, left, right| SeedPhoto {
            rel_path,
            left,
            right,
        };
        let ev = app
            .seed_event(
                "Alpha",
                "alpha",
                &[
                    photo("r1.png", RED, RED),
                    photo("r2.png", RED, RED),
                    photo("rg.png", RED, GREEN),
                    photo("g1.png", GREEN, GREEN),
                    photo("gb.png", GREEN, BLUE),
                    photo("b1.png", BLUE, BLUE),
                    photo("k.png", BLACK, BLACK),
                ],
            )
            .await;
        let px = Px { app, ev };
        px.update(EventUpdate {
            allow_all_photos: Some(false),
            ..Default::default()
        });
        px
    }

    /// A `left|right` PNG as a selfie upload would send it.
    pub fn png(left: [u8; 3], right: [u8; 3]) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("selfie.png");
        pf_core::testing::write_color_png(&path, 300, 200, left, right);
        std::fs::read(path).unwrap()
    }

    /// The `FakeAnalyzer` embedding of a face of `colour`.
    pub fn embedding(colour: [u8; 3]) -> Vec<f32> {
        let img = pf_imaging::decode_oriented(&png(colour, colour), 1 << 24).unwrap();
        FakeAnalyzer
            .analyze(&img, &AnalyzeOpts::SELFIE)
            .unwrap()
            .remove(0)
            .embedding
    }

    const BOUNDARY: &str = "pf-people-boundary";

    impl Px {
        pub fn id(&self, rel: &str) -> i64 {
            self.app
                .state
                .store
                .list_photo_files(self.ev.id)
                .unwrap()
                .into_iter()
                .find(|p| p.rel_path == rel)
                .unwrap_or_else(|| panic!("no photo {rel}"))
                .id
        }

        pub fn ids(&self, rels: &[&str]) -> HashSet<i64> {
            rels.iter().map(|r| self.id(r)).collect()
        }

        pub fn update(&self, u: EventUpdate) {
            self.app.state.store.update_event(self.ev.id, u).unwrap();
        }

        pub fn features(&self, f: EventFeaturesPatch) {
            self.update(EventUpdate {
                features: Some(f),
                ..Default::default()
            });
        }

        pub fn allow_all(&self, on: bool) {
            self.update(EventUpdate {
                allow_all_photos: Some(on),
                ..Default::default()
            });
        }

        /// Groups the faces of each colour into one person (one regroup); the people's ids, in
        /// the order of `colours`.
        pub fn people(&self, colours: &[[u8; 3]]) -> Vec<i64> {
            let store = &self.app.state.store;
            let inputs = store.people_inputs(self.ev.id).unwrap();
            let groups: Vec<GroupWrite> = colours
                .iter()
                .map(|&c| {
                    let e = embedding(c);
                    let faces = inputs
                        .faces
                        .iter()
                        .filter(|f| {
                            f.embedding.iter().zip(&e).map(|(a, b)| a * b).sum::<f32>() > 0.99
                        })
                        .map(|f| f.id)
                        .collect::<Vec<_>>();
                    assert!(!faces.is_empty(), "no face of {c:?}");
                    GroupWrite {
                        person: None,
                        faces,
                    }
                })
                .collect();
            store
                .apply_grouping(
                    self.ev.id,
                    inputs.rev,
                    inputs.max_face_id,
                    &groups,
                    &[],
                    &[],
                    now(),
                )
                .unwrap()
                .expect("no correction in between")
        }

        /// Names a person (the name is what a guest must never see, except as a link label).
        pub fn name(&self, person: i64, name: &str) {
            let patch = pf_core::api::PersonPatch {
                name: Some(Some(name.into())),
                hidden: None,
                is_couple: None,
            };
            self.app
                .state
                .store
                .patch_person(self.ev.id, person, &patch)
                .unwrap();
        }

        /// A family of `people`, accepted when `accepted`; its id.
        pub fn family(&self, colours: &[[u8; 3]], accepted: bool) -> i64 {
            let store = &self.app.state.store;
            let inputs = store.people_inputs(self.ev.id).unwrap();
            let groups: Vec<GroupWrite> = colours
                .iter()
                .map(|&c| {
                    let e = embedding(c);
                    let faces: Vec<i64> = inputs
                        .faces
                        .iter()
                        .filter(|f| {
                            f.embedding.iter().zip(&e).map(|(a, b)| a * b).sum::<f32>() > 0.99
                        })
                        .map(|f| f.id)
                        .collect();
                    GroupWrite {
                        person: faces
                            .iter()
                            .find_map(|id| inputs.faces.iter().find(|f| f.id == *id)?.person_id),
                        faces,
                    }
                })
                .collect();
            store
                .apply_grouping(
                    self.ev.id,
                    inputs.rev,
                    inputs.max_face_id,
                    &groups,
                    &[],
                    &[(0..colours.len()).collect()],
                    now(),
                )
                .unwrap()
                .expect("no correction in between");
            let family = store.list_families(self.ev.id).unwrap().remove(0).id;
            if accepted {
                self.set_family(family, FamilyStatus::Accepted);
            }
            family
        }

        pub fn set_family(&self, family: i64, status: FamilyStatus) {
            let patch = FamilyPatch {
                status: Some(status),
                name: None,
            };
            self.app
                .state
                .store
                .patch_family(self.ev.id, family, &patch)
                .unwrap();
        }

        /// A link to the person (or, with `LinkKind::Family`, the family) `target`: `(id, token)`.
        pub fn link(&self, kind: LinkKind, target: i64) -> (i64, String) {
            let token = format!("tok-{kind:?}-{target}-{}", rand::random::<u64>());
            let row = self
                .app
                .state
                .store
                .create_link(self.ev.id, kind, target, &token, now())
                .unwrap();
            (row.id, token)
        }

        pub fn revoke(&self, link: i64) {
            let store = &self.app.state.store;
            assert!(
                store
                    .revoke_link(self.ev.id, link, now())
                    .unwrap()
                    .is_some()
            );
        }

        /// The photos the store says the link grants.
        pub fn link_photos(&self, link: i64) -> Vec<i64> {
            self.app
                .state
                .store
                .link_photo_ids(link, self.ev.features.bg_face_ratio)
                .unwrap()
        }

        /// `POST /enter` as `name` with the event password (or `password`) and `link`.
        pub async fn enter_with(&self, name: &str, password: &str, link: Option<&str>) -> Response {
            let mut body = json!({"name": name, "contact": null, "password": password});
            if let Some(link) = link {
                body["link"] = json!(link);
            }
            let req = Request::post("/e/alpha/api/enter")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            call(&self.app.public, req).await
        }

        /// Enters with the right password and `link`; the session cookie.
        pub async fn enter(&self, name: &str, link: Option<&str>) -> String {
            let resp = self.enter_with(name, "alpha", link).await;
            assert_eq!(resp.status(), StatusCode::OK, "enter {name}");
            resp.headers()[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_string()
        }

        pub fn guest_id(&self, name: &str) -> GuestId {
            self.guest(name).id
        }

        pub fn guest(&self, name: &str) -> pf_store::GuestRow {
            self.app
                .state
                .store
                .list_guests(Some(self.ev.id))
                .unwrap()
                .into_iter()
                .find(|g| g.guest.name == name)
                .unwrap_or_else(|| panic!("no guest {name}"))
                .guest
        }

        pub fn guest_count(&self) -> usize {
            self.app
                .state
                .store
                .list_guests(Some(self.ev.id))
                .unwrap()
                .len()
        }

        /// A guest GET of `uri` (relative to `/e/alpha/api/`).
        pub async fn get(&self, cookie: &str, uri: &str) -> Response {
            let req = Request::get(format!("/e/alpha/api/{uri}"))
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            call(&self.app.public, req).await
        }

        pub async fn post(&self, cookie: &str, uri: &str, body: Value) -> Response {
            let req = Request::post(format!("/e/alpha/api/{uri}"))
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            call(&self.app.public, req).await
        }

        /// `(status, error code)` of a guest GET.
        pub async fn refused(&self, cookie: &str, uri: &str) -> (StatusCode, String) {
            let resp = self.get(cookie, uri).await;
            let status = resp.status();
            let body = body_json(resp).await;
            (status, body["error"].as_str().unwrap_or("").to_string())
        }

        pub async fn page(&self, cookie: &str, query: &str) -> PhotoPage {
            let resp = self.get(cookie, &format!("photos?{query}")).await;
            assert_eq!(resp.status(), StatusCode::OK, "photos?{query}");
            serde_json::from_value(body_json(resp).await).unwrap()
        }

        /// Every photo of a list (collapsed frames included), in list order.
        pub async fn listed(&self, cookie: &str, scope: &str) -> Vec<i64> {
            self.page(cookie, &format!("scope={scope}&limit=200"))
                .await
                .items
                .iter()
                .flat_map(|i| std::iter::once(i.id).chain(i.similar.iter().flatten().map(|s| s.id)))
                .collect()
        }

        pub async fn listed_set(&self, cookie: &str, scope: &str) -> HashSet<i64> {
            self.listed(cookie, scope).await.into_iter().collect()
        }

        pub async fn photo_ids(&self, cookie: &str, scope: &str) -> Vec<i64> {
            let resp = self.get(cookie, &format!("photo-ids?scope={scope}")).await;
            assert_eq!(resp.status(), StatusCode::OK, "photo-ids?scope={scope}");
            serde_json::from_value::<PhotoIds>(body_json(resp).await)
                .unwrap()
                .ids
        }

        /// Uploads a `left|right` selfie (a family member's with `member`) and waits for it.
        pub async fn selfie(
            &self,
            cookie: &str,
            left: [u8; 3],
            right: [u8; 3],
            member: bool,
        ) -> SelfieStatus {
            let resp = self.post_selfie(cookie, left, right, member).await;
            assert_eq!(
                resp.status(),
                StatusCode::ACCEPTED,
                "selfie (member {member})"
            );
            let ticket: SelfieTicket = serde_json::from_value(body_json(resp).await).unwrap();
            let start = std::time::Instant::now();
            loop {
                let resp = self.get(cookie, &format!("selfie/{}", ticket.ticket)).await;
                let s: SelfieStatus = serde_json::from_value(body_json(resp).await).unwrap();
                if matches!(s, SelfieStatus::Done { .. } | SelfieStatus::Failed { .. }) {
                    return s;
                }
                assert!(start.elapsed().as_secs() < 10, "selfie stuck: {s:?}");
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }

        pub async fn post_selfie(
            &self,
            cookie: &str,
            left: [u8; 3],
            right: [u8; 3],
            member: bool,
        ) -> Response {
            let mut body = format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"selfie\"; filename=\"s.png\"\r\nContent-Type: image/png\r\n\r\n"
            )
            .into_bytes();
            body.extend_from_slice(&png(left, right));
            body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
            let uri = if member {
                "/e/alpha/api/selfie?member=1"
            } else {
                "/e/alpha/api/selfie"
            };
            let req = Request::post(uri)
                .header(header::COOKIE, cookie)
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(Body::from(body))
                .unwrap();
            call(&self.app.public, req).await
        }

        /// The status of each single-photo route for `id`: thumb, preview, download.
        pub async fn routes(&self, cookie: &str, id: i64) -> [StatusCode; 3] {
            let mut out = [StatusCode::OK; 3];
            for (i, route) in ["thumb", "preview", "download"].iter().enumerate() {
                out[i] = self
                    .get(cookie, &format!("photos/{id}/{route}"))
                    .await
                    .status();
            }
            out
        }

        /// Whether the thumbnail of `id` opens.
        pub async fn opens(&self, cookie: &str, id: i64) -> bool {
            self.get(cookie, &format!("photos/{id}/thumb"))
                .await
                .status()
                == StatusCode::OK
        }

        /// The ids the thumbnail batch sends bytes for.
        pub async fn batch(&self, cookie: &str, ids: &[i64]) -> HashSet<i64> {
            let csv = ids
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let resp = self.get(cookie, &format!("thumbs?ids={csv}")).await;
            assert_eq!(resp.status(), StatusCode::OK);
            let bytes = body_bytes(resp).await;
            let mut at = 6;
            let mut out = HashSet::new();
            while at < bytes.len() {
                let id = i64::from_be_bytes(bytes[at..at + 8].try_into().unwrap());
                let len = u32::from_be_bytes(bytes[at + 8..at + 12].try_into().unwrap()) as usize;
                if len > 0 {
                    out.insert(id);
                }
                at += 12 + len;
            }
            out
        }

        /// The number of entries in the zip of `ids`.
        pub async fn zip_count(&self, cookie: &str, ids: &[i64]) -> usize {
            let csv = ids
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join("%2C");
            let req = Request::post("/e/alpha/api/zip")
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!("ids={csv}")))
                .unwrap();
            let resp = call(&self.app.public, req).await;
            assert_eq!(resp.status(), StatusCode::OK);
            let bytes = body_bytes(resp).await;
            zip::ZipArchive::new(std::io::Cursor::new(bytes))
                .unwrap()
                .len()
        }
    }
}

#[cfg(test)]
mod people_privacy_tests {
    use axum::http::{StatusCode, header};
    use pf_core::api::{LinkKind, SelfieTicket};
    use pf_store::EventUpdate;
    use serde_json::Value;

    use super::people_fx::{BLUE, GREEN, Px, RED, fixture};
    use crate::testing::{body_bytes, body_json};

    const NAMES: [&str; 3] = ["Rosa Red", "Greta Green", "Bea Blue"];
    const BANNED_KEYS: [&str; 4] = ["person_id", "people", "face_id", "faces"];

    /// Every `(path, key or string)` of `v` that names people: a banned key anywhere, or a
    /// string holding a person's name.
    fn people_in(v: &Value, path: &str, out: &mut Vec<(String, String)>) {
        match v {
            Value::Object(map) => {
                for (k, v) in map {
                    let at = if path.is_empty() {
                        k.clone()
                    } else {
                        format!("{path}.{k}")
                    };
                    if BANNED_KEYS.contains(&k.as_str()) {
                        out.push((at.clone(), format!("key {k}")));
                    }
                    people_in(v, &at, out);
                }
            }
            Value::Array(items) => {
                for (i, v) in items.iter().enumerate() {
                    people_in(v, &format!("{path}[{i}]"), out);
                }
            }
            Value::String(s) => {
                for name in NAMES {
                    if s.contains(name) {
                        out.push((path.to_string(), name.to_string()));
                    }
                }
            }
            _ => {}
        }
    }

    /// Walks every guest GET route as the session `cookie` and returns what named people.
    async fn walk(px: &Px, cookie: &str, token: &str) -> Vec<(String, String)> {
        let ticket = {
            let resp = px.post_selfie(cookie, RED, RED, false).await;
            assert_eq!(resp.status(), StatusCode::ACCEPTED);
            serde_json::from_value::<SelfieTicket>(body_json(resp).await)
                .unwrap()
                .ticket
        };
        let photo = px.id("rg.png");
        let mut uris = vec![
            "event".to_string(),
            format!("event?k={token}"),
            "cover".into(),
            "cover?size=phone".into(),
            format!("selfie/{ticket}"),
            "family".into(),
            "uploads".into(),
            format!("thumbs?ids={photo}"),
        ];
        for scope in ["mine", "all", "family", "together", "link"] {
            uris.push(format!("photos?scope={scope}&limit=200"));
            uris.push(format!("photos?scope={scope}&limit=200&show_hidden=true"));
            uris.push(format!("photo-ids?scope={scope}"));
        }
        for route in ["thumb", "preview", "download"] {
            uris.push(format!("photos/{photo}/{route}"));
        }
        let mut found = Vec::new();
        for uri in uris {
            let resp = px.get(cookie, &uri).await;
            let json = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .is_some_and(|t| t.to_str().unwrap().starts_with("application/json"));
            let bytes = body_bytes(resp).await;
            if json {
                let v: Value = serde_json::from_slice(&bytes).unwrap();
                let mut here = Vec::new();
                people_in(&v, "", &mut here);
                found.extend(here.into_iter().map(|(p, w)| (format!("{uri}: {p}"), w)));
            } else {
                let text = String::from_utf8_lossy(&bytes);
                for name in NAMES {
                    if text.contains(name) {
                        found.push((format!("{uri}: body"), name.to_string()));
                    }
                }
            }
        }
        found
    }

    #[tokio::test]
    async fn guest_routes_never_expose_people() {
        let px = fixture().await;
        px.allow_all(true);
        px.update(EventUpdate {
            cover_photo_id: Some(Some(px.id("rg.png"))),
            ..Default::default()
        });
        let ids = px.people(&[RED, GREEN, BLUE]);
        for (id, name) in ids.iter().zip(NAMES) {
            px.name(*id, name);
        }
        let (_, token) = px.link(LinkKind::Person, ids[1]);

        let visitor = px.enter("Lena", Some(&token)).await;
        px.selfie(&visitor, RED, RED, false).await;
        px.selfie(&visitor, BLUE, BLUE, true).await;
        let found = walk(&px, &visitor, &token).await;
        assert!(!found.is_empty(), "the link label is sent");
        for (at, what) in &found {
            assert!(
                at.ends_with(": session.link_label") && what == "Greta Green",
                "{at} names {what}"
            );
        }

        let guest = px.enter("Ann", None).await;
        px.selfie(&guest, RED, RED, false).await;
        px.selfie(&guest, GREEN, GREEN, true).await;
        assert_eq!(
            walk(&px, &guest, &token).await,
            Vec::<(String, String)>::new()
        );

        // Taking the link later says no more than entering through it.
        let resp = px
            .post(&guest, "link", serde_json::json!({ "link": token }))
            .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let mut here = Vec::new();
        people_in(&body_json(resp).await, "", &mut here);
        assert_eq!(here, [("link_label".into(), "Greta Green".into())]);
        for (at, what) in walk(&px, &guest, &token).await {
            assert!(
                at.ends_with(": session.link_label") && what == "Greta Green",
                "{at} names {what}"
            );
        }
    }
}
