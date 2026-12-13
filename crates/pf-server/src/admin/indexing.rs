//! Indexing: status, start/pause, and the list of files that could not be indexed.

use axum::extract::{Json, State};
use axum::http::StatusCode;
use pf_core::api::{IndexAction, IndexCommand, IndexErrorItem, IndexErrorKind, IndexStatus};
use pf_core::types::EventId;

use super::events::check_folder;
use super::{ApiJson, ApiPath, event_op_lock, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

/// The indexer's status (its store reads run on the blocking pool).
async fn index_status(state: &AppState, id: EventId) -> ApiResult<IndexStatus> {
    let indexer = state.indexer.clone();
    tokio::task::spawn_blocking(move || indexer.status(id))
        .await
        .map_err(ApiError::internal)
}

/// `GET /events/{id}/index`.
pub(crate) async fn status(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<IndexStatus>> {
    load_event(&state, id).await?;
    Ok(Json(index_status(&state, id).await?))
}

/// `POST /events/{id}/index`: `start` (also resume and rescan) or `pause`; returns the new
/// status.
///
/// `start` checks the photo folder first so the owner gets an immediate 422 `folder_not_found`
/// (the indexer itself would only report it later through the status, keeping the index).
pub(crate) async fn command(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(cmd): ApiJson<IndexCommand>,
) -> ApiResult<Json<IndexStatus>> {
    match cmd.action {
        IndexAction::Start => {
            state.require_processing()?;
            // Serialized against DELETE: once the event is deleted, this finds no event.
            let _op = event_op_lock(&state, id).await;
            let ev = load_event(&state, id).await?;
            check_folder(&ev.photo_dir).await?;
            state.indexer.start(id).map_err(|e| match e {
                pf_core::Error::Invalid(code) if code == "models_not_ready" => ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "models_not_ready",
                    "Face models are still loading. Try again in a moment.",
                ),
                pf_core::Error::Invalid(code) if code == "rebuild_running" => ApiError::new(
                    StatusCode::CONFLICT,
                    "rebuild_running",
                    "Thumbnails are being rebuilt. Wait for that to finish, or cancel it.",
                ),
                pf_core::Error::Invalid(code) if code == "analysis_running" => {
                    super::analysis::analysis_running()
                }
                other => ApiError::from(other),
            })?;
        }
        IndexAction::Pause => {
            load_event(&state, id).await?;
            state.indexer.pause(id);
        }
    }
    Ok(Json(index_status(&state, id).await?))
}

/// `GET /events/{id}/index/errors`.
pub(crate) async fn errors(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<Vec<IndexErrorItem>>> {
    load_event(&state, id).await?;
    let rows = db(&state, move |s| s.list_index_errors(id)).await?;
    Ok(Json(
        rows.into_iter()
            .map(|e| IndexErrorItem {
                kind: Some(error_kind(&e.message)),
                rel_path: e.rel_path,
                message: e.message,
                ts: e.ts,
            })
            .collect(),
    ))
}

/// Classifies a stored index error. Only the decoder-unavailable marker (also matched by the
/// indexer to retry such files) is special; anything else, whatever the file's extension, is
/// a generic unreadable file. Works on older rows too, since it reads the stored text.
fn error_kind(message: &str) -> IndexErrorKind {
    if message.contains(pf_imaging::HEIC_UNAVAILABLE) {
        IndexErrorKind::HeicUnavailable
    } else {
        IndexErrorKind::Unreadable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_heic_unavailable_and_everything_else() {
        assert_eq!(
            error_kind(pf_imaging::HEIC_UNAVAILABLE),
            IndexErrorKind::HeicUnavailable
        );
        assert_eq!(
            error_kind(&format!("IMG_4198.HEIC: {}", pf_imaging::HEIC_UNAVAILABLE)),
            IndexErrorKind::HeicUnavailable
        );
        assert_eq!(
            error_kind("No 'iloc' box found in HEIF file"),
            IndexErrorKind::Unreadable
        );
        assert_eq!(
            error_kind("the file is cut short (truncated)"),
            IndexErrorKind::Unreadable
        );
    }
}
