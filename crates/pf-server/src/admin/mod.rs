//! Admin API, mounted at `/admin/api` (on the public listener only while `expose_admin` is on).
//!
//! Except for state, setup, login and local password recovery, routes take an [`AdminSession`]
//! as its first extractor, so a request without a valid session is refused (401) before its
//! path, query or body is even looked at. `tests::every_route_requires_admin_session` walks
//! the whole table.
//!
//! [`AdminSession`]: crate::auth::AdminSession

mod analysis;
mod auth;
mod cleanup;
mod diagnostics;
pub(crate) mod drive;
mod events;
mod exclusion;
mod folder;
mod guests;
mod indexing;
mod links;
mod live;
mod log;
mod models;
mod people;
mod photo_source;
mod rebuild;
mod settings;
mod share_folders;
pub(crate) mod tunnel;
mod uploads;

pub use auth::{MIN_ADMIN_PASSWORD, hash_new_password};

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use axum::Router;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Json, Path, Query, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::routing::{get, patch, post};
use pf_core::types::EventId;
use pf_store::EventRow;
use serde::de::DeserializeOwned;

use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

/// Every row of the Admin HTTP table.
pub fn router(surface: crate::config::Surface) -> Router<AppState> {
    let mut routes = Router::new();
    if surface == crate::config::Surface::Local {
        routes = routes.route("/reset-password", post(auth::reset_password));
    }
    routes
        .route("/state", get(auth::state))
        .route("/setup", post(auth::setup))
        .route("/login", post(auth::login))
        .route("/logout", post(auth::logout))
        .route("/pick-folder", post(folder::pick))
        .route("/folders", post(folder::list))
        .route("/drive", get(drive::status))
        .route("/drive/start", post(drive::start))
        .route("/drive/finish", post(drive::finish))
        .route("/drive/disconnect", post(drive::disconnect))
        .route("/drive/import", post(drive::import))
        .route("/events", get(events::list).post(events::create))
        .route(
            "/events/{id}",
            get(events::get_one)
                .patch(events::patch)
                .delete(events::delete),
        )
        .route(
            "/events/{id}/index",
            get(indexing::status).post(indexing::command),
        )
        .route("/events/{id}/index/errors", get(indexing::errors))
        .route(
            "/events/{id}/rebuild",
            get(rebuild::status).post(rebuild::command),
        )
        .route(
            "/events/{id}/highlights",
            get(events::highlights).post(events::save_highlights),
        )
        .route(
            "/events/{id}/share-folders",
            get(share_folders::list).post(share_folders::edit),
        )
        .route(
            "/events/{id}/highlights/photos",
            post(events::highlight_photos),
        )
        .route("/events/{id}/diagnostics", post(diagnostics::run))
        .route("/events/{id}/photos", get(events::photos))
        .route("/events/{id}/photos/{pid}/thumb", get(events::thumb))
        .route("/events/{id}/photos/{pid}/analysis", get(analysis::photo))
        .route("/events/{id}/photos/{pid}/preview", get(analysis::preview))
        .route("/events/{id}/photos/exclusion", post(exclusion::set))
        .route("/events/{id}/photo-folders", get(exclusion::folders))
        .route(
            "/events/{id}/analysis",
            get(analysis::status).post(analysis::command),
        )
        .route("/events/{id}/uploads", get(uploads::list))
        .route("/events/{id}/uploads/{uid}/thumb", get(uploads::thumb))
        .route("/events/{id}/uploads/decide", post(uploads::decide))
        .route("/events/{id}/uploads/export", post(uploads::export))
        .route("/events/{id}/people", get(people::list))
        .route("/events/{id}/people/regroup", post(people::regroup))
        .route("/events/{id}/people/merge", post(people::merge))
        .route("/events/{id}/people/split", post(people::split))
        .route("/events/{id}/people/distinct", post(people::distinct))
        .route("/events/{id}/people/{pid}", patch(people::patch))
        .route("/events/{id}/people/{pid}/photos", get(people::photos))
        .route("/events/{id}/people/{pid}/faces", get(people::faces))
        .route("/events/{id}/families", post(people::save_family))
        .route("/events/{id}/families/{fid}", patch(people::patch_family))
        .route("/events/{id}/faces/{fid}/crop", get(people::face_crop))
        .route("/events/{id}/links", get(links::list).post(links::create))
        .route("/events/{id}/links/{lid}/revoke", post(links::revoke))
        .route("/events/{id}/photos/unhide", post(cleanup::unhide))
        .route("/tunnel", get(tunnel::status).post(tunnel::command))
        .route("/tunnel/origin", post(tunnel::set_origin))
        .route("/tunnel/ack", post(tunnel::ack))
        .route("/live", get(live::live))
        .route("/guests", get(guests::list))
        .route("/guests/{id}/revoke", post(guests::revoke))
        .route("/log", get(log::page))
        .route("/log/people", get(log::people))
        .route("/log.csv", get(log::csv))
        .route("/settings", get(settings::get).patch(settings::patch))
        .route("/settings/password", post(settings::change_password))
        .route("/models", get(models::status))
}

/// 422 `invalid` with `message`.
pub(crate) fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", message)
}

/// `Json<T>` whose rejection is an `ApiErrorBody` (422 `invalid`) instead of plain text.
pub(crate) struct ApiJson<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for ApiJson<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> ApiResult<Self> {
        Json::<T>::from_request(req, state)
            .await
            .map(|Json(v)| Self(v))
            .map_err(|e: JsonRejection| invalid(e.body_text()))
    }
}

/// `Path<T>` whose rejection (e.g. a non-numeric id) is 404 `not_found`.
pub(crate) struct ApiPath<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for ApiPath<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> ApiResult<Self> {
        Path::<T>::from_request_parts(parts, state)
            .await
            .map(|Path(v)| Self(v))
            .map_err(|_: PathRejection| ApiError::not_found())
    }
}

/// `Query<T>` whose rejection is 422 `invalid`.
pub(crate) struct ApiQuery<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> ApiResult<Self> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(v)| Self(v))
            .map_err(|e: QueryRejection| invalid(e.body_text()))
    }
}

/// The event, or 404 `not_found`.
pub(crate) async fn load_event(state: &AppState, id: EventId) -> ApiResult<EventRow> {
    db(state, move |s| s.get_event(id))
        .await?
        .ok_or_else(ApiError::not_found)
}

type OpLocks = Mutex<HashMap<(usize, EventId), Arc<tokio::sync::Mutex<()>>>>;

/// Per-event locks that serialize "start indexing" and "start rebuild" against "delete event".
static EVENT_OPS: LazyLock<OpLocks> = LazyLock::new(Default::default);

/// Holds the event's operation lock: `POST /index {start}`, `POST /rebuild {start}` and
/// `DELETE /events/{id}` take it, so a start can never slip in between the indexer's `forget`
/// and the row being deleted (and recreate a job that would then write into a deleted event).
/// Keyed by the indexer instance as well, so separate apps in one process (tests) never share
/// a lock.
pub(crate) async fn event_op_lock(
    state: &AppState,
    id: EventId,
) -> tokio::sync::OwnedMutexGuard<()> {
    let key = (Arc::as_ptr(&state.indexer) as usize, id);
    let lock = {
        let mut map = EVENT_OPS.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(map.entry(key).or_default())
    };
    lock.lock_owned().await
}

/// Drops the event's lock entry once the event is gone (callers still holding a clone of the
/// lock keep working; a later start finds no event and stops there).
pub(crate) fn drop_event_op_lock(state: &AppState, id: EventId) {
    let key = (Arc::as_ptr(&state.indexer) as usize, id);
    EVENT_OPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
}
