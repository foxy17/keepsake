//! Guests: list (one event or all) and revoke.

use axum::extract::{Json, State};
use axum::http::StatusCode;
use pf_core::api::GuestAdmin;
use pf_core::types::{EventId, GuestId};
use pf_services::device_label;
use serde::Deserialize;

use super::{ApiPath, ApiQuery};
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

#[derive(Deserialize)]
pub(crate) struct GuestsQuery {
    /// Absent = every event (the dashboard's "All events").
    event_id: Option<EventId>,
}

/// `GET /guests?event_id`: most recently seen first.
pub(crate) async fn list(
    _: AdminSession,
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<GuestsQuery>,
) -> ApiResult<Json<Vec<GuestAdmin>>> {
    let rows = db(&state, move |s| s.list_guests(q.event_id)).await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let g = r.guest;
                GuestAdmin {
                    id: g.id,
                    event_id: g.event_id,
                    device: device_label(g.user_agent.as_deref().unwrap_or("")),
                    name: g.name,
                    phone: g.contact.phone,
                    email: g.contact.email,
                    first_seen: g.created_at,
                    last_seen: g.last_seen,
                    ip: g.ip,
                    country: g.country,
                    revoked: g.revoked_at.is_some(),
                    searches: r.searches,
                    views: r.views,
                    downloads: r.downloads,
                }
            })
            .collect(),
    ))
}

/// `POST /guests/{id}/revoke`: the session stops working at once and its in-memory selfie and
/// presence are dropped.
pub(crate) async fn revoke(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<GuestId>,
) -> ApiResult<StatusCode> {
    db(&state, move |s| s.get_guest(id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let t = now();
    db(&state, move |s| s.revoke_guest(id, t)).await?;
    state.presence.remove(id);
    state.guest_mem.forget(id);
    Ok(StatusCode::NO_CONTENT)
}
