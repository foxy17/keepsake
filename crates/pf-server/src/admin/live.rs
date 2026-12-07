//! `GET /live`: guests active in the last 45 s, guest bandwidth, the selfie queue and, while the
//! built-in quick tunnel runs, the guest requests this PC is answering on the public listener.

use std::time::Instant;

use axum::extract::{Json, State};
use pf_core::api::{LiveStatus, TunnelLoad};
use pf_core::config::{TUNNEL_INFLIGHT_CAP, TUNNEL_INFLIGHT_SOFT};
use pf_tunnel::TunnelState;

use crate::auth::AdminSession;
use crate::state::AppState;

pub(crate) async fn live(_: AdminSession, State(state): State<AppState>) -> Json<LiveStatus> {
    let t = Instant::now();
    Json(LiveStatus {
        guests: state.presence.active(t),
        bandwidth_bps: state.meter.bps(t),
        selfie_queue: u32::try_from(state.selfie_jobs.pending()).unwrap_or(u32::MAX),
        tunnel_load: tunnel_load(&state, t),
    })
}

/// `Some` only while the built-in quick tunnel is running.
fn tunnel_load(state: &AppState, t: Instant) -> Option<TunnelLoad> {
    if !matches!(state.tunnel.state(), TunnelState::Running { .. }) {
        return None;
    }
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    Some(TunnelLoad {
        in_flight: n(state.inflight.current()),
        peak: n(state.inflight.peak(t)),
        soft_limit: n(TUNNEL_INFLIGHT_SOFT),
        cap: n(TUNNEL_INFLIGHT_CAP),
    })
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use serde_json::json;

    use crate::testing::{body_json, call, test_app};

    #[tokio::test]
    async fn live_reports_tunnel_load_only_while_the_free_link_runs() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let live = || async {
            let req = Request::get("/admin/api/live")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap();
            let resp = call(&app.local, req).await;
            assert_eq!(resp.status(), StatusCode::OK);
            body_json(resp).await
        };

        let body = live().await;
        assert!(body.get("tunnel_load").is_none(), "{body}");

        app.state
            .tunnel
            .start(app.state.cfg.public_port)
            .await
            .unwrap();
        let _guards: Vec<_> = (0..3).map(|_| app.state.inflight.enter()).collect();
        let load = live().await["tunnel_load"].clone();
        assert!(load["peak"].as_u64().is_some_and(|p| p >= 3), "{load}");
        assert_eq!(
            json!({
                "in_flight": load["in_flight"],
                "soft_limit": load["soft_limit"],
                "cap": load["cap"],
            }),
            json!({"in_flight": 3, "soft_limit": 150, "cap": 200})
        );
    }
}
