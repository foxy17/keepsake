//! The analysis of an event's photos: the backfill job, one photo's signals and its preview.
//! Not built yet; every route answers 501 after the session check.

use axum::extract::Json;
use axum::http::StatusCode;
use axum::response::Response;
use pf_core::api::{PhotoAnalysis, RebuildStatus};

use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `GET /events/{id}/analysis`: the backfill's progress.
pub(crate) async fn status(_: AdminSession) -> ApiResult<Json<RebuildStatus>> {
    Err(not_built())
}

/// `POST /events/{id}/analysis`: start or stop the backfill (`RebuildCommand`).
pub(crate) async fn command(_: AdminSession) -> ApiResult<Json<RebuildStatus>> {
    Err(not_built())
}

/// `GET /events/{id}/photos/{pid}/analysis`.
pub(crate) async fn photo(_: AdminSession) -> ApiResult<Json<PhotoAnalysis>> {
    Err(not_built())
}

/// `GET /events/{id}/photos/{pid}/preview`: the cached preview JPEG.
pub(crate) async fn preview(_: AdminSession) -> ApiResult<Response> {
    Err(not_built())
}
