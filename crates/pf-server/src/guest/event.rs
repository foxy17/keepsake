//! `GET /event` (landing page data) and `GET /cover` (the one image served without a session).

use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use pf_core::api::{EventPublic, EventStatus, GuestSessionInfo};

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

/// The preview of the owner-picked cover photo; 404 when none is set, the event is closed, or
/// the id is not a shared photo of this event.
pub(super) async fn cover(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
) -> ApiResult<Response> {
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
    let (_, preview) = pf_indexer::cache_paths(&state.cache_dir(), event_id, photo_id);
    serve_file(&preview, "image/jpeg", "public, max-age=300", None)
        .await
        .map_err(|_| ApiError::not_found())
}
