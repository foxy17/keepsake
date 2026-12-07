//! Hidden shots the owner shows to guests after all (`photo_unhide`, by path). Not built yet;
//! the route answers 501 after the session check.

use axum::extract::Json;
use axum::http::StatusCode;
use pf_core::api::UnhideResult;

use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `POST /events/{id}/photos/unhide` (`UnhideRequest`).
pub(crate) async fn unhide(_: AdminSession) -> ApiResult<Json<UnhideResult>> {
    Err(not_built())
}
