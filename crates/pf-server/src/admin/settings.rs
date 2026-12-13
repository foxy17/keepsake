//! Global settings and the admin password.
//!
//! Port, detector model, indexing threads and DirectML apply after a restart (the dashboard
//! says so); `expose_admin` applies at once because the public gate reads it per request.
//! `extra_models` applies at once too: on starts downloading and loading the extra models (see
//! [`crate::models_task::load_extras`]), off empties their slot and keeps the files.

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
use crate::error::{ApiError, ApiResult, db};
use crate::models_task::{ExtrasJob, load_extras, unload_extras};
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
        extra_models: stored.extra_models,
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
    if let Some(v) = p.extra_models {
        state.require_processing()?;
        writes.push((keys::EXTRA_MODELS, v.to_string()));
    }
    // In a task of its own, so a client that goes away mid-request cannot leave the setting
    // written but the models not started or stopped. With `extra_models` it runs under the
    // tracker's switch lock: of two racing patches the last one wins for both the setting and
    // the slot.
    let task_state = state.clone();
    tokio::spawn(async move {
        let state = task_state;
        let extra = p.extra_models;
        let _switch = match extra {
            Some(_) => Some(state.extras.switch_lock().await),
            None => None,
        };
        let threads = db(&state, move |s| {
            for (k, v) in &writes {
                s.set_setting(k, v)?;
            }
            Ok(StoredSettings::load(s)?.index_threads)
        })
        .await?;
        match extra {
            // `load_extras` claims the tracker when called and does nothing while the models
            // are downloading, loading or ready.
            Some(true) => {
                tokio::spawn(load_extras(ExtrasJob {
                    slot: state.grader.clone(),
                    tracker: state.extras.clone(),
                    models_dir: state.cfg.models_dir.clone(),
                    fake: state.cfg.fake_analyzer,
                    threads: threads as usize,
                }));
            }
            Some(false) => unload_extras(&state.grader, &state.extras),
            None => {}
        }
        ApiResult::Ok(())
    })
    .await
    .map_err(ApiError::internal)??;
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
