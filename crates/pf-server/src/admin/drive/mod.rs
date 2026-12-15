mod auth;
mod google;
mod mirror;

use std::{path::Path, sync::Arc};

use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::photo_source::{PhotoSource, RemotePhoto};
use super::{ApiJson, invalid};
use crate::{
    auth::AdminSession,
    error::{ApiError, ApiResult},
    state::AppState,
};

#[derive(Default)]
pub(crate) struct Drive {
    auth: auth::Auth,
    #[cfg(test)]
    test_files: Option<String>,
    progress: Mutex<Progress>,
}

#[derive(Default)]
struct Progress {
    busy: bool,
    error: Option<String>,
}

impl Drive {
    #[cfg(test)]
    pub(crate) fn fixture(base: &str) -> Self {
        Self {
            auth: auth::Auth::with_endpoint(format!("{base}/token")),
            test_files: Some(format!("{base}/files")),
            ..Default::default()
        }
    }
    async fn idle(&self) -> ApiResult<tokio::sync::MutexGuard<'_, Progress>> {
        let progress = self.progress.lock().await;
        if progress.busy {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "import_busy",
                "A Drive import is already running.",
            ));
        }
        Ok(progress)
    }

    async fn sync(&self, data: &Path, request: Import) -> Result<(), String> {
        let service = request.service;
        let mut retry = true;
        loop {
            let token = self.auth.token(data, service).await?;
            let source = google::GoogleDrive::new(token)?;
            #[cfg(test)]
            let source = if let Some(endpoint) = &self.test_files {
                source.with_endpoint(endpoint.clone())
            } else {
                source
            };
            let result = mirror::sync(&source, data, &request.folder, service).await;
            if retry && matches!(&result, Err(e) if e == google::EXPIRED) {
                self.auth.invalidate(service).await;
                retry = false;
            } else {
                return result;
            }
        }
    }
}

pub(super) async fn status(
    _: AdminSession,
    State(state): State<AppState>,
) -> ApiResult<Json<Value>> {
    let progress = state.drive.progress.lock().await;
    let data = state.cfg.data_dir.clone();
    let email = auth::service_email(&data).await;
    let (oauth, service, connected, imports) = tokio::task::spawn_blocking(move || {
        let config = data.join("connectors");
        (
            config.join("google-client.json").is_file(),
            config.join("google-service.json").is_file(),
            config.join("google-refresh.json").is_file(),
            mirror::imports(&data),
        )
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "oauth_configured": oauth, "service_configured": service, "service_email": email, "connected": connected && oauth,
        "imports": imports.map_err(invalid)?, "busy": progress.busy, "error": progress.error,
    })))
}

#[derive(Deserialize)]
pub(super) struct Start {
    redirect_uri: String,
}

pub(super) async fn start(
    _: AdminSession,
    State(state): State<AppState>,
    ApiJson(body): ApiJson<Start>,
) -> ApiResult<Json<Value>> {
    let _guard = state.drive.idle().await?;
    let url = state
        .drive
        .auth
        .begin(&state.cfg.data_dir, &body.redirect_uri)
        .await
        .map_err(invalid)?;
    Ok(Json(json!({ "url": url })))
}

#[derive(Deserialize)]
pub(super) struct Finish {
    state: String,
    code: String,
}

pub(super) async fn finish(
    _: AdminSession,
    State(state): State<AppState>,
    ApiJson(body): ApiJson<Finish>,
) -> ApiResult<StatusCode> {
    let _guard = state.drive.idle().await?;
    state
        .drive
        .auth
        .finish(&state.cfg.data_dir, &body.state, &body.code)
        .await
        .map_err(invalid)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn disconnect(
    _: AdminSession,
    State(state): State<AppState>,
) -> ApiResult<StatusCode> {
    let _guard = state.drive.idle().await?;
    state
        .drive
        .auth
        .disconnect(&state.cfg.data_dir)
        .await
        .map_err(invalid)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(super) struct Import {
    folder: String,
    service: bool,
}

pub(super) async fn import(
    _: AdminSession,
    State(state): State<AppState>,
    ApiJson(mut request): ApiJson<Import>,
) -> ApiResult<Json<Value>> {
    state.require_processing()?;
    request.folder = google::folder_id(&request.folder).map_err(invalid)?;
    let response = Json(json!({ "folder": request.folder }));
    let mut progress = state.drive.idle().await?;
    progress.busy = true;
    progress.error = None;
    let drive = Arc::clone(&state.drive);
    tokio::spawn(async move {
        let worker = drive.clone();
        let result =
            tokio::spawn(async move { worker.sync(&state.cfg.data_dir, request).await }).await;
        let mut progress = drive.progress.lock().await;
        progress.error = match result {
            Ok(result) => result.err(),
            Err(_) => Some("Drive import stopped. Try again.".into()),
        };
        progress.busy = false;
    });
    Ok(response)
}
