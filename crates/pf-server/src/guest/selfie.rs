//! `POST /selfie` (queue a search) and `GET /selfie/{ticket}` (poll it). With `?member=1` the
//! selfie adds a family member instead of replacing the guest's own ([`super::family`]).
//!
//! The upload is read into memory and handed to a queued job together with a `SelfieGuard`
//! (so indexing yields while selfies wait). The job keeps only the embedding, in
//! `GuestMemory` (the guest's own, or one more family member's); the bytes and the decoded
//! image are dropped when it ends. Nothing is written to disk.

use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::multipart::MultipartRejection;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::StatusCode;
use pf_core::api::{LogKind, SelfieFailure, SelfieStatus, SelfieTicket};
use pf_core::config::{
    FAMILY_MEMBERS_MAX, MAX_SELFIE_PIXELS, SELFIE_MAX_BYTES, SELFIE_PER_IP_PER_MIN,
    SELFIE_PER_SESSION_PER_MIN,
};
use pf_core::types::{AnalyzeOpts, AnalyzedFace, EventId, GuestId};
use pf_services::JobStatus;
use pf_store::EventRow;
use serde::Deserialize;
use serde_json::json;

use super::family::{family_full, family_off};
use super::{invalid, log_entry, members, no_selfie, rate_limited, search_all, selfie_matches};
use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `?member=1` (or `true`): the selfie is a family member's.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct SelfieQuery {
    member: Option<String>,
}

/// For a family member: "Guests may add family members" (403 `family_off`), the guest's own
/// selfie (409 `no_selfie`) and the cap (409 `family_full`). Then the analyzer, then rate limits
/// (a tap while the models load costs nothing), then the upload, then the queue.
pub(super) async fn upload(
    State(state): State<AppState>,
    session: GuestSession,
    client: ClientInfo,
    query: Result<Query<SelfieQuery>, QueryRejection>,
    multipart: Result<Multipart, MultipartRejection>,
) -> ApiResult<(StatusCode, Json<SelfieTicket>)> {
    state.require_processing()?;
    let member = query
        .ok()
        .and_then(|Query(q)| q.member)
        .is_some_and(|m| m == "1" || m == "true");
    if member {
        let guest = session.guest.id;
        if session.folder_id.is_some() || !session.event.features.guest_family {
            return Err(family_off());
        }
        if state.guest_mem.selfie(guest).is_none() {
            return Err(no_selfie());
        }
        if state.guest_mem.family(guest).len() >= FAMILY_MEMBERS_MAX {
            return Err(family_full());
        }
    }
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
            if member {
                run_member_job(&job_state, &event, guest, &client, bytes)
            } else {
                run_job(&job_state, &event, guest, &client, bytes, session.folder_id)
            }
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

/// Blocking: decode and detect; the largest face, or the failure to report.
fn largest_face(state: &AppState, bytes: Vec<u8>) -> Result<AnalyzedFace, SelfieStatus> {
    let failed = |reason| SelfieStatus::Failed { reason };
    let Some(analyzer) = state.analyzer.get() else {
        return Err(failed(SelfieFailure::NotReady));
    };
    let Ok(img) = pf_imaging::decode_oriented(&bytes, MAX_SELFIE_PIXELS) else {
        return Err(failed(SelfieFailure::BadImage));
    };
    drop(bytes);
    let faces = match analyzer.analyze(&img, &AnalyzeOpts::SELFIE) {
        Ok(faces) => faces,
        Err(e) => {
            tracing::warn!("selfie analysis failed: {e}");
            return Err(failed(SelfieFailure::BadImage));
        }
    };
    drop(img);
    faces
        .into_iter()
        .max_by(|a, b| area(a).total_cmp(&area(b)))
        .ok_or_else(|| failed(SelfieFailure::NoFace))
}

/// After storing an embedding: forgets the guest when their session ended meanwhile (else
/// writes the search log row) and reports `match_count`.
fn finish(
    state: &AppState,
    event: &EventRow,
    guest: GuestId,
    client: &ClientInfo,
    detail: serde_json::Value,
    matches: usize,
) -> SelfieStatus {
    // A revoke, password change or event delete while this job waited has already forgotten
    // the guest (each writes the database first, then forgets). Checked after storing, so a
    // forget that lands in between is not undone either.
    if !session_still_valid(state, event.id, guest) {
        state.guest_mem.forget(guest);
        return SelfieStatus::Failed {
            reason: SelfieFailure::NotReady,
        };
    }
    let entry = log_entry(event.id, Some(guest), LogKind::Search, detail, client);
    if let Err(e) = state.store.log_access(entry) {
        tracing::warn!("access log write failed: {e}");
    }
    SelfieStatus::Done {
        match_count: u32::try_from(matches).unwrap_or(u32::MAX),
    }
}

/// Blocking job: decode, detect, keep the largest face's embedding, count matches, log.
pub(super) fn run_job(
    state: &AppState,
    event: &EventRow,
    guest: GuestId,
    client: &ClientInfo,
    bytes: Vec<u8>,
    folder: Option<i64>,
) -> SelfieStatus {
    let face = match largest_face(state, bytes) {
        Ok(face) => face,
        Err(status) => return status,
    };
    // The search runs first: if it fails, the previous selfie (if any) stays in place and the
    // guest is asked to try again (the contract has no "server error" reason).
    let matches = match selfie_matches(state, event, guest, &face.embedding, 0, folder) {
        Ok(m) => m.len(),
        Err(e) => {
            tracing::error!("selfie search for event {} failed: {e}", event.id);
            return SelfieStatus::Failed {
                reason: SelfieFailure::BadImage,
            };
        }
    };
    state.guest_mem.set_selfie(guest, face.embedding);
    finish(
        state,
        event,
        guest,
        client,
        json!({ "matches": matches }),
        matches,
    )
}

/// Blocking job for `?member=1`: like [`run_job`], but the largest face becomes one more family
/// member (the guest's own selfie stays) and the count is that member's matches. The guest's
/// allowed set grows by the member's matches. A guest whose own selfie was forgotten meanwhile,
/// or who reached the cap with another upload, gets `not_ready` and nothing is stored.
fn run_member_job(
    state: &AppState,
    event: &EventRow,
    guest: GuestId,
    client: &ClientInfo,
    bytes: Vec<u8>,
) -> SelfieStatus {
    let not_ready = SelfieStatus::Failed {
        reason: SelfieFailure::NotReady,
    };
    let face = match largest_face(state, bytes) {
        Ok(face) => face,
        Err(status) => return status,
    };
    let Some(own) = state.guest_mem.selfie(guest) else {
        return not_ready;
    };
    let members = members(state, event, guest);
    let mut embeddings: Vec<&[f32]> = vec![own.as_slice()];
    embeddings.extend(members.iter().map(|m| m.as_slice()));
    embeddings.push(&face.embedding);
    let searched = match search_all(state, event, &embeddings, 0) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("family selfie search for event {} failed: {e}", event.id);
            return SelfieStatus::Failed {
                reason: SelfieFailure::BadImage,
            };
        }
    };
    let matches = searched.matches.last().map_or(0, Vec::len);
    drop(embeddings);
    if state.guest_mem.add_family(guest, face.embedding).is_err() {
        return not_ready;
    }
    state
        .guest_mem
        .set_allowed_with_family(guest, searched.allowed, searched.family_allowed);
    finish(
        state,
        event,
        guest,
        client,
        json!({ "matches": matches, "member": true }),
        matches,
    )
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
