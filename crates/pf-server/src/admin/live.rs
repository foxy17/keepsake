//! `GET /live`: guests active in the last 45 s, guest bandwidth and the selfie queue.

use std::time::Instant;

use axum::extract::{Json, State};
use pf_core::api::LiveStatus;

use crate::auth::AdminSession;
use crate::state::AppState;

pub(crate) async fn live(_: AdminSession, State(state): State<AppState>) -> Json<LiveStatus> {
    let t = Instant::now();
    Json(LiveStatus {
        guests: state.presence.active(t),
        bandwidth_bps: state.meter.bps(t),
        selfie_queue: u32::try_from(state.selfie_jobs.pending()).unwrap_or(u32::MAX),
        tunnel_load: None,
    })
}
