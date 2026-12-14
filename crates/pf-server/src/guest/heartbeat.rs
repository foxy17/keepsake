//! `POST /heartbeat`: marks the guest live (with their current page) and updates `last_seen`.
//!
//! The 204 carries `X-Exclusion-Rev`, the event's exclusion revision: when it changes, an open
//! gallery re-reads `/photo-ids` and drops photos the owner stopped sharing.

use std::time::Instant;

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderName, HeaderValue, StatusCode};
use pf_core::api::{Heartbeat, LiveGuest};

use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiResult, db, now};
use crate::state::AppState;

/// Response header with the event's exclusion revision.
const EXCLUSION_REV: HeaderName = HeaderName::from_static("x-exclusion-rev");

pub(super) async fn heartbeat(
    State(state): State<AppState>,
    session: GuestSession,
    client: ClientInfo,
    body: Result<Json<Heartbeat>, JsonRejection>,
) -> ApiResult<(StatusCode, [(HeaderName, HeaderValue); 3])> {
    let Json(beat) = body.map_err(|_| super::invalid("Send the current page."))?;
    let t = now();
    let uploads = session.folder_id.is_none() && crate::expiry::uploads_open(&session.event, t);
    let (guest_id, event_id) = (session.guest.id, session.event.id);
    state.presence.beat(
        LiveGuest {
            guest_id,
            event_id,
            event_name: session.event.name,
            name: session.guest.name,
            device: client.device,
            country: client.country,
            page: beat.page,
            last_seen: t,
        },
        Instant::now(),
    );
    let rev = db(&state, move |s| {
        s.touch_guest(guest_id, t)?;
        s.exclusion_rev(event_id)
    })
    .await?;
    Ok((
        StatusCode::NO_CONTENT,
        [
            (EXCLUSION_REV, HeaderValue::from(rev)),
            (
                HeaderName::from_static("x-uploads-open"),
                HeaderValue::from_static(if uploads { "true" } else { "false" }),
            ),
            (
                HeaderName::from_static("x-has-selfie"),
                HeaderValue::from_static(if state.guest_mem.selfie(guest_id).is_some() {
                    "true"
                } else {
                    "false"
                }),
            ),
        ],
    ))
}
