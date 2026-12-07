//! The owner's queue of guest uploads: list, thumbnails, approve or reject, export. Not built
//! yet; every route answers 501 after the session check.

use axum::extract::Json;
use axum::http::StatusCode;
use axum::response::Response;
use pf_core::api::{UploadDecision, UploadExport, UploadPage};

use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `GET /events/{id}/uploads?status=&offset=&limit=`.
pub(crate) async fn list(_: AdminSession) -> ApiResult<Json<UploadPage>> {
    Err(not_built())
}

/// `GET /events/{id}/uploads/{uid}/thumb`.
pub(crate) async fn thumb(_: AdminSession) -> ApiResult<Response> {
    Err(not_built())
}

/// `POST /events/{id}/uploads/decide` (`UploadDecisionRequest`).
pub(crate) async fn decide(_: AdminSession) -> ApiResult<Json<UploadDecision>> {
    Err(not_built())
}

/// `POST /events/{id}/uploads/export` (`UploadExportRequest`).
pub(crate) async fn export(_: AdminSession) -> ApiResult<Json<UploadExport>> {
    Err(not_built())
}
