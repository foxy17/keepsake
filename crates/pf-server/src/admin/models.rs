//! `GET /models`: face model download / load progress, and the extra models'.

use axum::extract::{Json, State};
use pf_core::api::{ExtrasStatus, ModelsStatus};
use pf_core::models::extra_total_bytes;

use crate::auth::AdminSession;
use crate::config::StoredSettings;
use crate::error::{ApiResult, db};
use crate::state::AppState;

pub(crate) async fn status(
    _: AdminSession,
    State(state): State<AppState>,
) -> ApiResult<Json<ModelsStatus>> {
    let enabled = db(&state, |s| Ok(StoredSettings::load(s)?.extra_models)).await?;
    let extras = state.extras.status();
    let mut status = state.models.status();
    status.extras = Some(ExtrasStatus {
        enabled,
        state: extras.state,
        files: extras.files,
        total_bytes: extra_total_bytes(),
        error: extras.error,
    });
    Ok(Json(status))
}
