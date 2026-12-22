//! Shared folders (`/s/{token}/`). The link stands in for the event password; the visitor still
//! fills in the event's entry form. Their session works for this folder only.

use super::identity::{Admission, Identity, admit};
use super::{SlugPath, heartbeat, images, invalid, not_me, photos, selfie, thumbs, zip};
use crate::{
    auth::{GuestSession, folder_session_hash, guest_cookie, new_token},
    client::ClientInfo,
    error::{ApiError, ApiResult, db, now},
    expiry,
    state::AppState,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    routing::{get, post},
};
use axum_extra::extract::cookie::SignedCookieJar;
use pf_core::api::{CleanupMode, EnterRequest, EventPublic, EventStatus, GuestSessionInfo};
use pf_store::EventRow;
use serde_json::json;

#[derive(Clone)]
pub(crate) struct FolderRoute;

pub(crate) fn folder_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::GONE,
        "folder_gone",
        "This folder link is no longer active.",
    )
}

pub(crate) fn folder_router() -> Router<AppState> {
    Router::new()
        .route("/open", post(open))
        .route("/enter", post(enter))
        .route("/banner.jpg", get(super::event::cover))
        .route("/uploads", super::upload_routes())
        .route("/selfie", post(selfie::upload))
        .route("/selfie/{ticket}", get(selfie::status))
        .route("/not-me", post(not_me::set))
        .route("/photos", get(photos::photos))
        .route("/photo-ids", get(photos::photo_ids))
        .route("/thumbs", get(thumbs::batch))
        .route("/photos/{id}/thumb", get(images::thumb))
        .route("/photos/{id}/preview", get(images::preview))
        .route("/photos/{id}/download", get(images::download))
        .route("/download-size", post(images::download_size))
        .route("/zip", post(zip::zip))
        .route("/heartbeat", post(heartbeat::heartbeat))
        .layer(Extension(FolderRoute))
        .layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("private, no-store"),
                );
                response
            },
        ))
}

/// A folder link's folder and its event, when a visitor may use it now.
struct OpenFolder {
    id: i64,
    name: String,
    event: EventRow,
}

/// 410 when the link was revoked or has expired; 403 `event_closed` when the event is closed, or
/// locked to someone who is not in yet.
async fn open_folder(state: &AppState, token: String, already_in: bool) -> ApiResult<OpenFolder> {
    let folder = db(state, move |s| {
        let Some((id, event, name)) = s.folder_by_token(&token)? else {
            return Ok(None);
        };
        Ok(s.get_event(event)?
            .map(|event| OpenFolder { id, name, event }))
    })
    .await?
    .ok_or_else(folder_unavailable)?;
    if expiry::link_expired(&folder.event, now()) {
        return Err(expiry::expired_error());
    }
    let status = folder.event.status;
    if status == EventStatus::Closed || (status == EventStatus::Locked && !already_in) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "event_closed",
            "This folder is closed.",
        ));
    }
    Ok(folder)
}

/// `POST /open`: what the folder page needs. `session` is null until the visitor has entered.
async fn open(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    session: Option<GuestSession>,
) -> ApiResult<Json<EventPublic>> {
    let folder = open_folder(&state, slug, session.is_some()).await?;
    let ev = folder.event;
    let time = now();
    let uploads_open = expiry::uploads_open(&ev, time);
    let downloads_closed = expiry::downloads_closed(&ev, time);
    Ok(Json(EventPublic {
        slug: format!("folder.{}", folder.id),
        name: ev.name,
        has_cover: false,
        theme: ev.theme,
        status: ev.status,
        entry_fields: ev.entry_fields,
        allow_all_photos: false,
        download_mode: ev.download_mode,
        session: session.map(|s| GuestSessionInfo {
            has_selfie: state.guest_mem.selfie(s.guest.id).is_some(),
            name: s.guest.name,
            family_count: None,
            link_label: Some(folder.name),
        }),
        derivative_rev: Some(ev.derivative_rev),
        expires_at: ev.features.expires_at,
        expired: None,
        downloads_closed: downloads_closed.then_some(true),
        uploads_open: Some(uploads_open),
        guest_family: None,
        cleanup: Some(CleanupMode::Off),
        link_ok: None,
        gallery_only: state.cfg.gallery_only.then_some(true),
        passwordless: Some(true),
        highlights: None,
    }))
}

/// `POST /enter`: the event's entry form without a password gives a session cookie for this
/// folder alone.
async fn enter(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    client: ClientInfo,
    jar: SignedCookieJar,
    body: Result<Json<EnterRequest>, JsonRejection>,
) -> ApiResult<(SignedCookieJar, Json<GuestSessionInfo>)> {
    let Json(req) = body.map_err(|_| invalid("Send a name."))?;
    let folder = open_folder(&state, slug.clone(), false).await?;
    let identity = Identity::check(&req, folder.event.entry_fields)?;
    let (token, _) = new_token();
    let admission = Admission {
        token_hash: folder_session_hash(folder.id, &token),
        link_id: None,
        detail: json!({ "folder_id": folder.id, "folder": folder.name }),
    };
    let guest = admit(&state, &client, &folder.event, identity, admission).await?;
    let mut cookie = guest_cookie(&slug, token, client.https);
    cookie.set_path(format!("/s/{slug}"));
    Ok((
        jar.add(cookie),
        Json(GuestSessionInfo {
            name: guest.name,
            has_selfie: false,
            family_count: None,
            link_label: Some(folder.name),
        }),
    ))
}
