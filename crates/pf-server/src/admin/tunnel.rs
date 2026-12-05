//! Sharing: the Cloudflare quick tunnel and the "link changed" notice.

use axum::extract::{Json, State};
use axum::http::StatusCode;
use pf_core::api::{TunnelAction, TunnelCommand, TunnelPhase, TunnelStatus};
use pf_tunnel::TunnelState;

use super::ApiJson;
use crate::auth::AdminSession;
use crate::config::keys;
use crate::error::{ApiResult, db};
use crate::state::AppState;

/// `url_changed` = running, a link was shared before, and it differs from the current one.
async fn tunnel_status(state: &AppState) -> ApiResult<TunnelStatus> {
    let last = db(state, |s| s.get_setting(keys::LAST_SHARED_URL)).await?;
    Ok(match state.tunnel.state() {
        TunnelState::Stopped => plain(TunnelPhase::Stopped),
        TunnelState::Downloading => plain(TunnelPhase::Downloading),
        TunnelState::Starting => plain(TunnelPhase::Starting),
        TunnelState::Running { url } => TunnelStatus {
            state: TunnelPhase::Running,
            url_changed: last.is_some_and(|l| !l.is_empty() && l != url),
            url: Some(url),
            error: None,
        },
        TunnelState::Error { message } => TunnelStatus {
            state: TunnelPhase::Error,
            url: None,
            url_changed: false,
            error: Some(message),
        },
    })
}

fn plain(state: TunnelPhase) -> TunnelStatus {
    TunnelStatus {
        state,
        url: None,
        url_changed: false,
        error: None,
    }
}

/// `GET /tunnel`.
pub(crate) async fn status(
    _: AdminSession,
    State(state): State<AppState>,
) -> ApiResult<Json<TunnelStatus>> {
    Ok(Json(tunnel_status(&state).await?))
}

/// `POST /tunnel`: `start` runs in the background (it can take a while: download, then
/// waiting for the URL) and the current status is returned at once; `stop` waits for it.
pub(crate) async fn command(
    _: AdminSession,
    State(state): State<AppState>,
    ApiJson(cmd): ApiJson<TunnelCommand>,
) -> ApiResult<Json<TunnelStatus>> {
    match cmd.action {
        TunnelAction::Start => {
            let tunnel = state.tunnel.clone();
            let port = state.cfg.public_port;
            tokio::spawn(async move {
                if let Err(e) = tunnel.start(port).await {
                    tracing::warn!("tunnel did not start: {e}");
                }
            });
            tokio::task::yield_now().await;
            let mut st = tunnel_status(&state).await?;
            // The background task may not have run yet: don't echo a stale "stopped" or an
            // old error back to the owner who just pressed Start.
            if matches!(st.state, TunnelPhase::Stopped | TunnelPhase::Error) {
                st = plain(TunnelPhase::Starting);
            }
            Ok(Json(st))
        }
        TunnelAction::Stop => {
            state.tunnel.stop().await;
            Ok(Json(tunnel_status(&state).await?))
        }
    }
}

/// `POST /tunnel/ack`: the owner has seen (and shared) the current link.
pub(crate) async fn ack(_: AdminSession, State(state): State<AppState>) -> ApiResult<StatusCode> {
    if let TunnelState::Running { url } = state.tunnel.state() {
        db(&state, move |s| s.set_setting(keys::LAST_SHARED_URL, &url)).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
