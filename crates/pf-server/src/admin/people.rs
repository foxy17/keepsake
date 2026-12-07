//! The event's people: the list with merge suggestions and families, a person's photos and
//! faces, the owner's corrections (rename, hide, mark as couple, merge, split, "not the same
//! person"), families and face crops. Not built yet; every route answers 501 after the session
//! check.

use axum::extract::Json;
use axum::http::StatusCode;
use axum::response::Response;
use pf_core::api::{
    AdminPhotoPage, FamilySummary, PeopleList, PersonFacePage, PersonSummary, SplitResult,
};

use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `GET /events/{id}/people`.
pub(crate) async fn list(_: AdminSession) -> ApiResult<Json<PeopleList>> {
    Err(not_built())
}

/// `POST /events/{id}/people/regroup`: asks for a regroup; the list with `regrouping: true`.
pub(crate) async fn regroup(_: AdminSession) -> ApiResult<Json<PeopleList>> {
    Err(not_built())
}

/// `PATCH /events/{id}/people/{pid}` (`PersonPatch`).
pub(crate) async fn patch(_: AdminSession) -> ApiResult<Json<PersonSummary>> {
    Err(not_built())
}

/// `GET /events/{id}/people/{pid}/photos?group=&with=1,2&main_only=&offset=&limit=`.
pub(crate) async fn photos(_: AdminSession) -> ApiResult<Json<AdminPhotoPage>> {
    Err(not_built())
}

/// `GET /events/{id}/people/{pid}/faces?offset=&limit=`.
pub(crate) async fn faces(_: AdminSession) -> ApiResult<Json<PersonFacePage>> {
    Err(not_built())
}

/// `POST /events/{id}/people/merge` (`MergeRequest`): the merged person.
pub(crate) async fn merge(_: AdminSession) -> ApiResult<Json<PersonSummary>> {
    Err(not_built())
}

/// `POST /events/{id}/people/split` (`SplitRequest`).
pub(crate) async fn split(_: AdminSession) -> ApiResult<Json<SplitResult>> {
    Err(not_built())
}

/// `POST /events/{id}/people/distinct` (`DistinctRequest`): 204.
pub(crate) async fn distinct(_: AdminSession) -> ApiResult<StatusCode> {
    Err(not_built())
}

/// `PATCH /events/{id}/families/{fid}` (`FamilyPatch`).
pub(crate) async fn patch_family(_: AdminSession) -> ApiResult<Json<FamilySummary>> {
    Err(not_built())
}

/// `GET /events/{id}/faces/{fid}/crop`: a 160 px square JPEG of the face.
pub(crate) async fn face_crop(_: AdminSession) -> ApiResult<Response> {
    Err(not_built())
}
