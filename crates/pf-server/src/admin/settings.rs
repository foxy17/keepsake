//! Global settings and the admin password.

use axum::extract::{Extension, Json, State};
use axum::http::StatusCode;
use pf_core::api::{ChangePassword, GlobalSettings, GlobalSettingsPatch, ModelsState};
use pf_inference::EngineConfig;

use super::auth::{
    attempt_lock, check_new_password, check_not_blocked, record_failure, wrong_password,
};
use super::{ApiJson, invalid};
use crate::auth::{AdminSession, hash_password, verify_limited};
use crate::client::ClientInfo;
use crate::config::{StoredSettings, Surface, detector_setting, keys};
use crate::error::{ApiError, ApiResult, db};
use crate::models_task::{ExtrasJob, load_extras, prepare_analyzer, prepare_grader, unload_extras};
use crate::state::AppState;

const PORT_RANGE: std::ops::RangeInclusive<u16> = 1024..=65534;
const THREADS_RANGE: std::ops::RangeInclusive<u32> = 1..=64;

fn startup_setting(state: &AppState, surface: Surface) -> Option<bool> {
    #[cfg(windows)]
    if surface == Surface::Local && crate::startup::available(state) {
        return Some(crate::startup::enabled(&state.cfg));
    }
    #[cfg(not(windows))]
    let _ = (state, surface);
    None
}

async fn current(state: &AppState, surface: Surface) -> ApiResult<GlobalSettings> {
    let stored = db(state, StoredSettings::load).await?;
    Ok(GlobalSettings {
        start_with_windows: startup_setting(state, surface),
        port_locked: state
            .ports
            .as_ref()
            .filter(|ports| ports.fixed)
            .map(|_| true),
        port: state
            .ports
            .as_ref()
            .map_or(stored.port, |ports| ports.dashboard()),
        data_dir: state.cfg.data_dir.to_string_lossy().into_owned(),
        detector_model: stored.detector_model,
        index_threads: stored.index_threads,
        use_directml: stored.use_directml,
        expose_admin: stored.expose_admin,
        extra_models: stored.extra_models,
    })
}

/// `GET /settings`.
pub(crate) async fn get(
    _: AdminSession,
    Extension(surface): Extension<Surface>,
    State(state): State<AppState>,
) -> ApiResult<Json<GlobalSettings>> {
    Ok(Json(current(&state, surface).await?))
}

/// `PATCH /settings`: all fields are validated before any is written.
pub(crate) async fn patch(
    session: AdminSession,
    State(state): State<AppState>,
    Extension(surface): Extension<Surface>,
    ApiJson(p): ApiJson<GlobalSettingsPatch>,
) -> ApiResult<Json<GlobalSettings>> {
    if let Some(enable) = p.start_with_windows {
        if startup_setting(&state, surface).is_none() {
            return Err(invalid(
                "Change startup from the Windows desktop dashboard.",
            ));
        }
        if p != (GlobalSettingsPatch {
            start_with_windows: Some(enable),
            ..Default::default()
        }) {
            return Err(invalid("Save Windows startup separately."));
        }
        #[cfg(windows)]
        crate::startup::set(&state.cfg, enable).map_err(invalid)?;
        return Ok(Json(current(&state, surface).await?));
    }
    if p.port.is_some_and(|v| !PORT_RANGE.contains(&v)) {
        return Err(invalid("The port must be between 1024 and 65534."));
    }
    // Fetch standard port blocking, for the supported range (https://fetch.spec.whatwg.org/#port-blocking).
    if let Some(port) = p.port
        && let Some(blocked) = [port, port + 1].into_iter().find(|n| {
            matches!(
                *n,
                1719 | 1720 | 1723 | 2049 | 3659 | 4045 | 4190 | 5060 | 5061 | 6000 | 6566 | 6665
                    ..=6669 | 6679 | 6697 | 10080
            )
        })
    {
        return Err(invalid(format!(
            "Browsers block port {blocked}. Choose a different pair."
        )));
    }
    if p.index_threads.is_some_and(|v| !THREADS_RANGE.contains(&v)) {
        return Err(invalid("Threads must be between 1 and 64."));
    }
    // Finish a validated switch even if the dashboard disconnects during a download.
    tokio::spawn(apply(state.clone(), session, p))
        .await
        .map_err(ApiError::internal)??;
    Ok(Json(current(&state, surface).await?))
}

async fn apply(state: AppState, session: AdminSession, p: GlobalSettingsPatch) -> ApiResult<()> {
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
    if let Some(v) = p.extra_models {
        state.require_processing()?;
        writes.push((keys::EXTRA_MODELS, v.to_string()));
    }
    let ports = state.ports.as_ref().filter(|_| p.port.is_some());
    let _port_guard = match ports {
        Some(ports) => Some(
            ports
                .switch
                .try_lock()
                .map_err(|_| invalid("Wait for the port or public link change to finish."))?,
        ),
        None => None,
    };
    let listeners = match (ports, p.port) {
        (Some(ports), Some(_)) if ports.fixed => {
            return Err(invalid(
                "The launch command or environment controls these ports.",
            ));
        }
        (Some(ports), Some(port)) if port != ports.dashboard() => {
            if !matches!(
                state.tunnel.state(),
                pf_tunnel::TunnelState::Stopped | pf_tunnel::TunnelState::Error { .. }
            ) {
                return Err(invalid(
                    "Stop the temporary public link before changing ports. Starting it again creates a new URL.",
                ));
            }
            let local = crate::router::bind(state.cfg.bind, port)
                .await
                .map_err(|e| invalid(e.to_string()))?;
            let public = crate::router::bind(state.cfg.bind, port + 1)
                .await
                .map_err(|e| invalid(e.to_string()))?;
            Some((ports, local, public))
        }
        _ => None,
    };
    let extra = p.extra_models;
    let processing =
        p.detector_model.is_some() || p.use_directml.is_some() || p.index_threads.is_some();
    let _models = if processing {
        state.require_processing()?;
        Some(state.models.switch_lock().await)
    } else {
        None
    };
    let _extras = if extra.is_some() || p.index_threads.is_some() {
        Some(state.extras.switch_lock().await)
    } else {
        None
    };
    let before = db(&state, StoredSettings::load).await?;
    let threads = p.index_threads.unwrap_or(before.index_threads) as usize;
    let resize = threads != before.index_threads as usize;
    let detector = p.detector_model.unwrap_or(before.detector_model);
    let use_directml = p.use_directml.unwrap_or(before.use_directml);
    let changed =
        resize || detector != before.detector_model || use_directml != before.use_directml;
    let replacement = if changed || (processing && state.analyzer.get().is_none()) {
        let cfg = EngineConfig {
            models_dir: state.cfg.models_dir.clone(),
            detector,
            use_directml,
            intra_threads: threads,
        };
        Some(
            prepare_analyzer(cfg, state.cfg.fake_analyzer, None)
                .await
                .map_err(|e| {
                    invalid(format!(
                        "Could not load face recognition. Previous settings kept. {e}"
                    ))
                })?,
        )
    } else {
        None
    };
    let grader = if resize && before.extra_models && extra != Some(false) {
        match state.extras.status().state {
            ModelsState::Loading | ModelsState::Downloading => {
                return Err(invalid(
                    "Wait for extra photo analysis to finish loading, then try again.",
                ));
            }
            ModelsState::Ready => Some(
                prepare_grader(
                    state.cfg.models_dir.clone(),
                    threads,
                    state.cfg.fake_analyzer,
                )
                .await
                .map_err(|e| {
                    invalid(format!(
                        "Could not reload extra analysis. Previous settings kept. {e}"
                    ))
                })?,
            ),
            _ => None,
        }
    } else {
        None
    };
    if !db(&state, move |s| {
        s.save_admin_settings(&session.token_hash, crate::error::now(), &writes)
    })
    .await?
    {
        return Err(ApiError::unauthorized());
    }
    if let Some((analyzer, provider)) = replacement {
        state.analyzer.set(analyzer);
        state.models.ready(provider);
    }
    if let Some(grader) = grader {
        *state.grader.write().unwrap_or_else(|e| e.into_inner()) = Some(grader);
    }
    if p.index_threads.is_some() {
        state.indexer.set_threads(threads);
    }
    match extra {
        // `load_extras` claims the tracker when called and does nothing while the models
        // are downloading, loading or ready.
        Some(true) => {
            tokio::spawn(load_extras(ExtrasJob {
                slot: state.grader.clone(),
                tracker: state.extras.clone(),
                models_dir: state.cfg.models_dir.clone(),
                fake: state.cfg.fake_analyzer,
                threads,
            }));
        }
        Some(false) => unload_extras(&state.grader, &state.extras),
        None => {}
    }
    if let Some((ports, local, public)) = listeners {
        let (applied, done) = tokio::sync::oneshot::channel();
        ports
            .changes
            .send(crate::router::PortChange {
                local,
                public,
                applied,
            })
            .await
            .map_err(ApiError::internal)?;
        done.await.map_err(ApiError::internal)?;
    }
    Ok(())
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
    let _guard = super::auth::PASSWORD_LOCK.write().await;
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
        s.replace_admin_password(keys::ADMIN_PASSWORD_HASH, &new_hash, Some(&keep))
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use serde_json::{Value, json};

    use crate::testing::{TestApp, body_json, call, test_app};

    async fn api(
        app: &TestApp,
        method: &str,
        path: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Value {
        let b = Request::builder()
            .method(method)
            .uri(format!("/admin/api{path}"))
            .header(header::COOKIE, cookie);
        let req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string())),
            None => b.body(Body::empty()),
        }
        .unwrap();
        let resp = call(&app.local, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        body_json(resp).await
    }

    #[tokio::test]
    async fn revoked_admin_cannot_finish_a_delayed_settings_change() {
        let app = test_app().await;
        let token_hash = [7; 32];
        let now = crate::error::now();
        app.state
            .store
            .create_admin_session(&token_hash, now, now + 60)
            .unwrap();
        let old = app.state.analyzer.get().unwrap();
        let change = super::apply(
            app.state.clone(),
            super::AdminSession { token_hash },
            super::GlobalSettingsPatch {
                detector_model: Some(pf_core::api::DetectorModel::Scrfd2_5g),
                expose_admin: Some(true),
                ..Default::default()
            },
        );
        let guard = app.state.models.switch_lock().await;
        tokio::pin!(change);
        assert!(futures_util::poll!(&mut change).is_pending());
        app.state.store.delete_admin_session(&token_hash).unwrap();
        drop(guard);
        assert!(change.await.is_err());
        assert!(Arc::ptr_eq(&old, &app.state.analyzer.get().unwrap()));
        assert!(
            !super::StoredSettings::load(&app.state.store)
                .unwrap()
                .expose_admin
        );
    }

    /// Polls `GET /models` until the extra models reach `state` (5 s).
    async fn wait_extras(app: &TestApp, cookie: &str, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let m = api(app, "GET", "/models", cookie, None).await;
            if m["extras"]["state"] == state {
                return m["extras"].clone();
            }
            assert!(Instant::now() < deadline, "extras never {state}: {m}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn grader(app: &TestApp) -> Option<Arc<dyn pf_core::FaceGrader>> {
        app.state.grader.read().unwrap().clone()
    }

    #[tokio::test]
    async fn extra_models_is_off_by_default_and_round_trips() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let s = api(&app, "GET", "/settings", &cookie, None).await;
        assert_eq!(s["extra_models"], false);
        let m = api(&app, "GET", "/models", &cookie, None).await;
        assert_eq!(m["extras"]["enabled"], false);
        assert_eq!(m["extras"]["state"], "missing");
        assert!(grader(&app).is_none());

        let s = api(
            &app,
            "PATCH",
            "/settings",
            &cookie,
            Some(json!({"extra_models": true})),
        )
        .await;
        assert_eq!(s["extra_models"], true);
        let extras = wait_extras(&app, &cookie, "ready").await;
        assert_eq!(extras["enabled"], true);
        assert_eq!(extras["total_bytes"], 28_353_400);
        assert_eq!(extras["error"], Value::Null);
        assert!(grader(&app).is_some());
        let s = api(&app, "GET", "/settings", &cookie, None).await;
        assert_eq!(s["extra_models"], true);

        let s = api(
            &app,
            "PATCH",
            "/settings",
            &cookie,
            Some(json!({"extra_models": false})),
        )
        .await;
        assert_eq!(s["extra_models"], false);
        assert!(
            grader(&app).is_none(),
            "switching off empties the slot at once"
        );
        let m = api(&app, "GET", "/models", &cookie, None).await;
        assert_eq!(m["extras"]["enabled"], false);
        assert_eq!(m["extras"]["state"], "missing");
    }

    #[tokio::test]
    async fn turning_it_on_twice_loads_once() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let on = Some(json!({"extra_models": true}));
        api(&app, "PATCH", "/settings", &cookie, on.clone()).await;
        api(&app, "PATCH", "/settings", &cookie, on.clone()).await;
        wait_extras(&app, &cookie, "ready").await;
        let first = grader(&app).expect("loaded");
        api(&app, "PATCH", "/settings", &cookie, on).await;
        wait_extras(&app, &cookie, "ready").await;
        // Give a second load, had one been started, the chance to replace the grader.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let second = grader(&app).expect("still loaded");
        assert!(Arc::ptr_eq(&first, &second), "the grader was loaded again");
    }

    #[tokio::test]
    async fn racing_on_and_off_ends_consistent() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        for round in 0..20 {
            let (a, b) = if round % 2 == 0 {
                (true, false)
            } else {
                (false, true)
            };
            tokio::join!(
                api(
                    &app,
                    "PATCH",
                    "/settings",
                    &cookie,
                    Some(json!({ "extra_models": a }))
                ),
                api(
                    &app,
                    "PATCH",
                    "/settings",
                    &cookie,
                    Some(json!({ "extra_models": b }))
                ),
            );
            let on = api(&app, "GET", "/settings", &cookie, None).await["extra_models"] == true;
            if on {
                wait_extras(&app, &cookie, "ready").await;
                assert!(
                    grader(&app).is_some(),
                    "round {round}: on but nothing loaded"
                );
            } else {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let m = api(&app, "GET", "/models", &cookie, None).await;
                assert_eq!(m["extras"]["state"], "missing", "round {round}: {m}");
                assert!(grader(&app).is_none(), "round {round}: off but loaded");
            }
        }
    }
}
