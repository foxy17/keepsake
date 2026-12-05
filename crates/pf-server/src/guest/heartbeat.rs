//! `POST /heartbeat`: marks the guest live (with their current page) and updates `last_seen`.

use std::time::Instant;

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use pf_core::api::{Heartbeat, LiveGuest};

use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiResult, db, now};
use crate::state::AppState;

pub(super) async fn heartbeat(
    State(state): State<AppState>,
    session: GuestSession,
    client: ClientInfo,
    body: Result<Json<Heartbeat>, JsonRejection>,
) -> ApiResult<StatusCode> {
    let Json(beat) = body.map_err(|_| super::invalid("Send the current page."))?;
    let t = now();
    let guest_id = session.guest.id;
    state.presence.beat(
        LiveGuest {
            guest_id,
            event_id: session.event.id,
            event_name: session.event.name,
            name: session.guest.name,
            device: client.device,
            country: client.country,
            page: beat.page,
            last_seen: t,
        },
        Instant::now(),
    );
    db(&state, move |s| s.touch_guest(guest_id, t)).await?;
    Ok(StatusCode::NO_CONTENT)
}
