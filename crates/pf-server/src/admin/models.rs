//! `GET /models`: face model download / load progress.

use axum::extract::{Json, State};
use pf_core::api::ModelsStatus;

use crate::auth::AdminSession;
use crate::state::AppState;

pub(crate) async fn status(_: AdminSession, State(state): State<AppState>) -> Json<ModelsStatus> {
    Json(state.models.status())
}
