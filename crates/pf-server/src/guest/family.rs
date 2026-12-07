//! `GET /family` and `POST /family/clear`: the family members a guest added with another selfie
//! (`POST /selfie?member=1`). Their embeddings live only in `GuestMemory`. Not built yet; both
//! answer 501 after the session check.

use axum::extract::Json;
use axum::http::StatusCode;
use pf_core::api::FamilyInfo;

use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `GET /family`: how many family members the guest added, and how many they may.
pub(super) async fn info(_: GuestSession) -> ApiResult<Json<FamilyInfo>> {
    Err(not_built())
}

/// `POST /family/clear`: forgets every family member the guest added.
pub(super) async fn clear(_: GuestSession) -> ApiResult<Json<FamilyInfo>> {
    Err(not_built())
}
