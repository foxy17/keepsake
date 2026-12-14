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

pub(super) async fn tunnel_status(state: &AppState) -> ApiResult<TunnelStatus> {
    let (last, permanent_url) = db(state, |s| {
        Ok((
            s.get_setting(keys::LAST_SHARED_URL)?,
            s.get_setting(keys::PERMANENT_URL)?
                .filter(|v| !v.is_empty()),
        ))
    })
    .await?;
    let (phase, url, error) = match state.tunnel.state() {
        TunnelState::Stopped => (TunnelPhase::Stopped, None, None),
        TunnelState::Downloading => (TunnelPhase::Downloading, None, None),
        TunnelState::Starting => (TunnelPhase::Starting, None, None),
        TunnelState::Running { url } => (TunnelPhase::Running, Some(url), None),
        TunnelState::Error { message } => (TunnelPhase::Error, None, Some(message)),
    };
    let current = permanent_url.as_ref().or(url.as_ref());
    Ok(TunnelStatus {
        state: phase,
        url_changed: current
            .zip(last)
            .is_some_and(|(url, last)| !last.is_empty() && *url != last),
        url,
        error,
        permanent_url,
        public_port: Some(state.guest_port()),
    })
}

#[derive(serde::Deserialize)]
pub(crate) struct Origin {
    origin: String,
}

fn normalize_origin(input: &str) -> ApiResult<String> {
    let input = input.trim().to_ascii_lowercase();
    if input.is_empty() {
        return Ok(input);
    }
    let bad =
        || super::invalid("Enter an HTTPS domain without a path, credentials, query or fragment.");
    let authority = input.strip_prefix("https://").ok_or_else(bad)?;
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(h, p)| (h, Some(p)));
    if host.len() > 253
        || !host.contains('.')
        || host.split('.').any(|part| {
            part.is_empty()
                || part.len() > 63
                || part.starts_with('-')
                || part.ends_with('-')
                || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(bad());
    }
    if host == "trycloudflare.com" || host.ends_with(".trycloudflare.com") {
        return Err(super::invalid(
            "Quick Tunnel addresses change. Use your own permanent domain.",
        ));
    }
    let port = match port {
        None => 443,
        Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(bad)?
        }
        _ => return Err(bad()),
    };
    Ok(if port == 443 {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    })
}

pub(crate) fn seed_origin(store: &pf_store::Store, url: &str) -> pf_core::Result<()> {
    if store.get_setting(keys::PERMANENT_URL)?.is_none() {
        let origin =
            normalize_origin(url).map_err(|e| pf_core::Error::Invalid(e.message().into()))?;
        store.set_setting(keys::PERMANENT_URL, &origin)?;
    }
    Ok(())
}

pub(crate) async fn set_origin(
    _: AdminSession,
    State(state): State<AppState>,
    ApiJson(request): ApiJson<Origin>,
) -> ApiResult<Json<TunnelStatus>> {
    let origin = normalize_origin(&request.origin)?;
    db(&state, move |s| s.set_setting(keys::PERMANENT_URL, &origin)).await?;
    Ok(Json(tunnel_status(&state).await?))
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
            let guard = match &state.ports {
                Some(ports) => Some(ports.switch.clone().try_lock_owned().map_err(|_| {
                    super::invalid("A port or public link change is already in progress.")
                })?),
                None => None,
            };
            let start = state.tunnel.start(state.guest_port());
            tokio::spawn(async move {
                let _guard = guard;
                if let Err(e) = start.await {
                    tracing::warn!("tunnel did not start: {e}");
                }
            });
            tokio::task::yield_now().await;
            let mut st = tunnel_status(&state).await?;
            // The background task may not have run yet: don't echo a stale "stopped" or an
            // old error back to the owner who just pressed Start.
            if matches!(st.state, TunnelPhase::Stopped | TunnelPhase::Error) {
                st.state = TunnelPhase::Starting;
                st.error = None;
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
    let st = tunnel_status(&state).await?;
    if let Some(url) = st.permanent_url.or(st.url) {
        db(&state, move |s| s.set_setting(keys::LAST_SHARED_URL, &url)).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
