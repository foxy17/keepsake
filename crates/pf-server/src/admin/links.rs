//! Person and family links: `/e/{slug}/?k=<token>` opens that person's or family's photos after
//! the event password. Not built yet; every route answers 501 after the session check.

use axum::extract::Json;
use axum::http::StatusCode;
use pf_core::api::ShareLink;

use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `GET /events/{id}/links`.
pub(crate) async fn list(_: AdminSession) -> ApiResult<Json<Vec<ShareLink>>> {
    Err(not_built())
}

/// `POST /events/{id}/links` (`LinkCreate`).
pub(crate) async fn create(_: AdminSession) -> ApiResult<Json<ShareLink>> {
    Err(not_built())
}

/// `POST /events/{id}/links/{lid}/revoke`.
pub(crate) async fn revoke(_: AdminSession) -> ApiResult<Json<ShareLink>> {
    Err(not_built())
}
