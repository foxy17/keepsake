//! `POST /selfie` (queue a search) and `GET /selfie/{ticket}` (poll it).
//!
//! The upload is read into memory and handed to a queued job together with a `SelfieGuard`
//! (so indexing yields while selfies wait). The job keeps only the embedding, in
//! `GuestMemory`; the bytes and the decoded image are dropped when it ends. Nothing is written
//! to disk.

use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::multipart::MultipartRejection;
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use pf_core::api::{LogKind, SelfieFailure, SelfieStatus, SelfieTicket};
use pf_core::config::{
    MAX_SELFIE_PIXELS, SELFIE_MAX_BYTES, SELFIE_PER_IP_PER_MIN, SELFIE_PER_SESSION_PER_MIN,
};
use pf_core::types::{AnalyzeOpts, AnalyzedFace, EventId, GuestId};
use pf_services::JobStatus;
use pf_store::EventRow;
use serde::Deserialize;
use serde_json::json;

use super::{invalid, log_entry, rate_limited, refresh_matches};
use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// The analyzer, then rate limits (a tap while the models load costs nothing), then the
/// upload, then the queue.
pub(super) async fn upload(
    State(state): State<AppState>,
    session: GuestSession,
    client: ClientInfo,
    multipart: Result<Multipart, MultipartRejection>,
) -> ApiResult<(StatusCode, Json<SelfieTicket>)> {
    if state.analyzer.get().is_none() {
        return Err(models_not_ready());
    }
    let now = Instant::now();
    let minute = Duration::from_secs(60);
    let limits = [
        (
            format!("selfie:s:{}", session.guest.id),
            SELFIE_PER_SESSION_PER_MIN,
        ),
        (
            format!("selfie:ip:{}", client.limit_key()),
            SELFIE_PER_IP_PER_MIN,
        ),
    ];
    for (key, limit) in &limits {
        state
            .limiter
            .hit(key, *limit, minute, now)
            .map_err(rate_limited)?;
    }
    let mut multipart = multipart.map_err(|_| invalid("Upload a photo as `selfie`."))?;
    let bytes = read_selfie(&mut multipart).await?;

    let guard = state.gate.selfie_guard();
    let job_state = state.clone();
    let event = session.event.clone();
    let guest = session.guest.id;
    let ticket = state
        .selfie_jobs
        .submit(Box::new(move || {
            let _guard = guard;
            run_job(&job_state, &event, guest, &client, bytes)
        }))
        .map_err(|_| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "queue_full",
                "Lots of guests are searching right now. Try again in a moment.",
            )
        })?;
    Ok((StatusCode::ACCEPTED, Json(SelfieTicket { ticket })))
}

fn models_not_ready() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "models_not_ready",
        "The gallery is still starting up. Try again in a minute.",
    )
}

/// The bytes of the `selfie` field; 422 `invalid` when it is missing or over `SELFIE_MAX_BYTES`.
async fn read_selfie(multipart: &mut Multipart) -> ApiResult<Vec<u8>> {
    let unreadable = |_| invalid("The upload could not be read.");
    while let Some(mut field) = multipart.next_field().await.map_err(unreadable)? {
        if field.name() != Some("selfie") {
            continue;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(unreadable)? {
            if bytes.len() + chunk.len() > SELFIE_MAX_BYTES {
                return Err(invalid("That photo is too large (10 MB at most)."));
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(bytes);
    }
    Err(invalid("Upload a photo as `selfie`."))
}

fn area(face: &AnalyzedFace) -> f32 {
    face.bbox.w * face.bbox.h
}

/// Blocking job: decode, detect, keep the largest face's embedding, count matches, log.
pub(super) fn run_job(
    state: &AppState,
    event: &EventRow,
    guest: GuestId,
    client: &ClientInfo,
    bytes: Vec<u8>,
) -> SelfieStatus {
    let failed = |reason| SelfieStatus::Failed { reason };
    let Some(analyzer) = state.analyzer.get().cloned() else {
        return failed(SelfieFailure::NotReady);
    };
    let Ok(img) = pf_imaging::decode_oriented(&bytes, MAX_SELFIE_PIXELS) else {
        return failed(SelfieFailure::BadImage);
    };
    drop(bytes);
    let faces = match analyzer.analyze(&img, &AnalyzeOpts::SELFIE) {
        Ok(faces) => faces,
        Err(e) => {
            tracing::warn!("selfie analysis failed: {e}");
            return failed(SelfieFailure::BadImage);
        }
    };
    drop(img);
    let Some(face) = faces.into_iter().max_by(|a, b| area(a).total_cmp(&area(b))) else {
        return failed(SelfieFailure::NoFace);
    };
    // The search runs first: if it fails, the previous selfie (if any) stays in place and the
    // guest is asked to try again (the contract has no "server error" reason).
    let matches = match refresh_matches(state, event, guest, &face.embedding, 0) {
        Ok(m) => m.len(),
        Err(e) => {
            tracing::error!("selfie search for event {} failed: {e}", event.id);
            return failed(SelfieFailure::BadImage);
        }
    };
    state.guest_mem.set_selfie(guest, face.embedding);
    // A revoke, password change or event delete while this job waited has already forgotten
    // the guest (each writes the database first, then forgets). Checked after storing, so a
    // forget that lands in between is not undone either.
    if !session_still_valid(state, event.id, guest) {
        state.guest_mem.forget(guest);
        return failed(SelfieFailure::NotReady);
    }
    let entry = log_entry(
        event.id,
        Some(guest),
        LogKind::Search,
        json!({ "matches": matches }),
        client,
    );
    if let Err(e) = state.store.log_access(entry) {
        tracing::warn!("access log write failed: {e}");
    }
    SelfieStatus::Done {
        match_count: u32::try_from(matches).unwrap_or(u32::MAX),
    }
}

/// The guest still exists, is not revoked and entered with the event's current password.
/// A database error counts as "no", so nothing is kept for a session that may be gone.
fn session_still_valid(state: &AppState, event: EventId, guest: GuestId) -> bool {
    let (Ok(Some(g)), Ok(Some(ev))) = (state.store.get_guest(guest), state.store.get_event(event))
    else {
        return false;
    };
    g.event_id == ev.id && g.revoked_at.is_none() && g.password_version == ev.password_version
}

#[derive(Deserialize)]
pub(super) struct TicketPath {
    ticket: String,
}

/// The job's state; 404 `not_found` for unknown or expired tickets.
pub(super) async fn status(
    State(state): State<AppState>,
    _session: GuestSession,
    Path(TicketPath { ticket }): Path<TicketPath>,
) -> ApiResult<Json<SelfieStatus>> {
    let status = match state.selfie_jobs.status(&ticket) {
        Some(JobStatus::Queued { position }) => SelfieStatus::Queued { position },
        Some(JobStatus::Running) => SelfieStatus::Processing,
        Some(JobStatus::Done(s)) => s,
        None => return Err(ApiError::not_found()),
    };
    Ok(Json(status))
}
