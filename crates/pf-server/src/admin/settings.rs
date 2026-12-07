//! Global settings and the admin password.
//!
//! Port, detector model, indexing threads and DirectML apply after a restart (the dashboard
//! says so); `expose_admin` applies at once because the public gate reads it per request.

use axum::extract::{Json, State};
use axum::http::StatusCode;
use pf_core::api::{ChangePassword, GlobalSettings, GlobalSettingsPatch};

use super::auth::{
    attempt_lock, check_new_password, check_not_blocked, record_failure, wrong_password,
};
use super::{ApiJson, invalid};
use crate::auth::{AdminSession, hash_password, verify_limited};
use crate::client::ClientInfo;
use crate::config::{StoredSettings, detector_setting, keys};
use crate::error::{ApiResult, db};
use crate::state::AppState;

const PORT_RANGE: std::ops::RangeInclusive<u16> = 1024..=65534;
const THREADS_RANGE: std::ops::RangeInclusive<u32> = 1..=64;

async fn current(state: &AppState) -> ApiResult<GlobalSettings> {
    let (stored, port_set) = db(state, |s| {
        let port_set = s
            .get_setting(keys::PORT)?
            .and_then(|v| v.trim().parse::<u16>().ok())
            .filter(|p| *p != 0);
        Ok((StoredSettings::load(s)?, port_set))
    })
    .await?;
    Ok(GlobalSettings {
        // The saved port if there is one, else the port this run is using.
        port: port_set.unwrap_or(state.cfg.port),
        data_dir: state.cfg.data_dir.to_string_lossy().into_owned(),
        detector_model: stored.detector_model,
        index_threads: stored.index_threads,
        use_directml: stored.use_directml,
        expose_admin: stored.expose_admin,
        extra_models: false,
    })
}

/// `GET /settings`.
pub(crate) async fn get(
    _: AdminSession,
    State(state): State<AppState>,
) -> ApiResult<Json<GlobalSettings>> {
    Ok(Json(current(&state).await?))
}

/// `PATCH /settings`: all fields are validated before any is written.
pub(crate) async fn patch(
    _: AdminSession,
    State(state): State<AppState>,
    ApiJson(p): ApiJson<GlobalSettingsPatch>,
) -> ApiResult<Json<GlobalSettings>> {
    if p.port.is_some_and(|v| !PORT_RANGE.contains(&v)) {
        return Err(invalid("The port must be between 1024 and 65534."));
    }
    if p.index_threads.is_some_and(|v| !THREADS_RANGE.contains(&v)) {
        return Err(invalid("Threads must be between 1 and 64."));
    }
    let mut writes: Vec<(&'static str, String)> = Vec::new();
    if let Some(v) = p.port {
        writes.push((keys::PORT, v.to_string()));
    }
    if let Some(v) = p.detector_model {
        writes.push((keys::DETECTOR_MODEL, detector_setting(v).to_string()));
    }
    if let Some(v) = p.index_threads {
        writes.push((keys::INDEX_THREADS, v.to_string()));
    }
    if let Some(v) = p.use_directml {
        writes.push((keys::USE_DIRECTML, v.to_string()));
    }
    if let Some(v) = p.expose_admin {
        writes.push((keys::EXPOSE_ADMIN, v.to_string()));
    }
    db(&state, move |s| {
        for (k, v) in &writes {
            s.set_setting(k, v)?;
        }
        Ok(())
    })
    .await?;
    Ok(Json(current(&state).await?))
}

/// `POST /settings/password`: needs the current password; every other admin session ends.
/// Wrong current passwords count toward the same per-address limit as logins.
pub(crate) async fn change_password(
    session: AdminSession,
    State(state): State<AppState>,
    client: ClientInfo,
    ApiJson(body): ApiJson<ChangePassword>,
) -> ApiResult<StatusCode> {
    let _attempt = attempt_lock(&client).await;
    check_not_blocked(&state, &client)?;
    let hash = db(&state, |s| s.get_setting(keys::ADMIN_PASSWORD_HASH)).await?;
    let ok = match hash {
        Some(h) => verify_limited(body.current, h).await,
        None => false,
    };
    if !ok {
        record_failure(&state, &client);
        return Err(wrong_password());
    }
    check_new_password(&body.new)?;
    let new_hash = hash_password(body.new).await?;
    let keep = session.token_hash;
    db(&state, move |s| {
        s.set_setting(keys::ADMIN_PASSWORD_HASH, &new_hash)?;
        s.delete_admin_sessions_except(Some(&keep))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
