//! Rebuilding an event's thumbnails and previews: status, start and cancel.

use axum::extract::{Json, State};
use axum::http::StatusCode;
use pf_core::api::{RebuildAction, RebuildCommand, RebuildStatus};
use pf_core::types::EventId;

use super::{ApiJson, ApiPath, event_op_lock, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// `GET /events/{id}/rebuild`.
pub(crate) async fn status(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<RebuildStatus>> {
    load_event(&state, id).await?;
    Ok(Json(state.indexer.rebuild_status(id)))
}

/// `POST /events/{id}/rebuild`: `start` or `cancel`; returns the new status.
pub(crate) async fn command(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(cmd): ApiJson<RebuildCommand>,
) -> ApiResult<Json<RebuildStatus>> {
    match cmd.action {
        RebuildAction::Start => {
            state.require_processing()?;
            // Serialized against DELETE: once the event is deleted, this finds no event.
            let _op = event_op_lock(&state, id).await;
            load_event(&state, id).await?;
            state.indexer.rebuild(id).map_err(|e| match e {
                pf_core::Error::Invalid(code) if code == "indexing_running" => ApiError::new(
                    StatusCode::CONFLICT,
                    "indexing_running",
                    "Wait for indexing to finish, or pause it, before rebuilding thumbnails.",
                ),
                pf_core::Error::Invalid(code) if code == "analysis_running" => {
                    super::analysis::analysis_running()
                }
                other => ApiError::from(other),
            })?;
        }
        RebuildAction::Cancel => {
            load_event(&state, id).await?;
            state.indexer.cancel_rebuild(id);
        }
    }
    Ok(Json(state.indexer.rebuild_status(id)))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::api::RebuildState;
    use serde_json::{Value, json};

    use crate::testing::{SeedPhoto, TestApp, body_json, call, test_app};

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];

    fn photo(rel_path: &'static str) -> SeedPhoto {
        SeedPhoto {
            rel_path,
            left: RED,
            right: GREEN,
        }
    }

    async fn api(
        app: &TestApp,
        method: &str,
        path: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> Response {
        let mut b = Request::builder()
            .method(method)
            .uri(format!("/admin/api{path}"));
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        let req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string())),
            None => b.body(Body::empty()),
        };
        call(&app.local, req.unwrap()).await
    }

    async fn expect(resp: Response, status: StatusCode) -> Value {
        assert_eq!(resp.status(), status);
        body_json(resp).await
    }

    async fn rebuild_status(app: &TestApp, cookie: &str, id: i64) -> Value {
        let path = format!("/events/{id}/rebuild");
        expect(
            api(app, "GET", &path, Some(cookie), None).await,
            StatusCode::OK,
        )
        .await
    }

    async fn post(app: &TestApp, cookie: &str, path: &str, action: &str) -> Response {
        api(
            app,
            "POST",
            path,
            Some(cookie),
            Some(json!({ "action": action })),
        )
        .await
    }

    /// Polls `get` until its `state` is `want` (10 s).
    async fn wait_for<F, Fut>(want: &str, get: F) -> Value
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Value>,
    {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let st = get().await;
            if st["state"] == want {
                return st;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {want}; last {st}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn rebuild_route_runs_and_reports() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app
            .seed_event("Alpha", "pw", &[photo("a.png"), photo("sub/b.png")])
            .await;
        // A converted photo: its source is a stand-in, not an image, so it is skipped.
        app.seed_photo(&ev, photo("c.heic"), true);
        let id = ev.id;
        let idle = rebuild_status(&app, &cookie, id).await;
        assert_eq!(
            idle,
            json!({"state": "idle", "total": 0, "done": 0, "skipped": 0, "message": null})
        );

        let path = format!("/events/{id}/rebuild");
        let started = expect(post(&app, &cookie, &path, "start").await, StatusCode::OK).await;
        assert!(
            started["state"] == "running" || started["state"] == "done",
            "{started}"
        );
        let done = wait_for("done", || rebuild_status(&app, &cookie, id)).await;
        let photos = app.state.store.event_counts(id).unwrap().photos;
        assert_eq!(photos, 3);
        assert_eq!(done["total"], photos);
        assert_eq!(done["done"], photos);
        assert_eq!(done["skipped"], 1);

        let req = Request::get("/e/alpha/api/event")
            .body(Body::empty())
            .unwrap();
        let event = expect(call(&app.public, req).await, StatusCode::OK).await;
        assert_eq!(event["derivative_rev"], 1);
    }

    #[tokio::test]
    async fn rebuild_requires_admin_and_a_known_event() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app.seed_event("Alpha", "pw", &[photo("a.png")]).await;
        let path = format!("/events/{}/rebuild", ev.id);
        let start = Some(json!({"action": "start"}));

        for (method, body) in [("GET", None), ("POST", start.clone())] {
            let resp = api(&app, method, &path, None, body.clone()).await;
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{method}");
            let resp = api(&app, method, "/events/999/rebuild", Some(&cookie), body).await;
            let err = expect(resp, StatusCode::NOT_FOUND).await;
            assert_eq!(err["error"], "not_found", "{method}");
        }
        let resp = post(&app, &cookie, "/events/999/rebuild", "cancel").await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        // Nothing started without a session.
        assert_eq!(
            app.state.indexer.rebuild_status(ev.id).state,
            RebuildState::Idle
        );
    }

    #[tokio::test]
    async fn start_is_refused_while_the_other_job_runs() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app.seed_event("Alpha", "pw", &[photo("a.png")]).await;
        let id = ev.id;
        let index = format!("/events/{id}/index");
        let rebuild = format!("/events/{id}/rebuild");
        let index_status = || async {
            expect(
                api(&app, "GET", &index, Some(&cookie), None).await,
                StatusCode::OK,
            )
            .await
        };

        // A new photo to index, held behind a selfie search: indexing stays running.
        pf_core::testing::write_color_png(
            app.photo_dir("alpha").join("new.png"),
            120,
            80,
            GREEN,
            RED,
        );
        let selfie = app.state.gate.selfie_guard();
        expect(post(&app, &cookie, &index, "start").await, StatusCode::OK).await;
        let err = expect(
            post(&app, &cookie, &rebuild, "start").await,
            StatusCode::CONFLICT,
        )
        .await;
        assert_eq!(err["error"], "indexing_running");
        assert_eq!(
            err["message"],
            "Wait for indexing to finish, or pause it, before rebuilding thumbnails."
        );
        drop(selfie);
        wait_for("done", index_status).await;

        // A rebuild held behind a selfie search: indexing cannot start.
        let selfie = app.state.gate.selfie_guard();
        let st = expect(post(&app, &cookie, &rebuild, "start").await, StatusCode::OK).await;
        assert_eq!(st["state"], "running");
        let err = expect(
            post(&app, &cookie, &index, "start").await,
            StatusCode::CONFLICT,
        )
        .await;
        assert_eq!(err["error"], "rebuild_running");
        assert_eq!(
            err["message"],
            "Thumbnails are being rebuilt. Wait for that to finish, or cancel it."
        );

        // Cancel ends it before any photo was touched.
        let st = expect(
            post(&app, &cookie, &rebuild, "cancel").await,
            StatusCode::OK,
        )
        .await;
        assert!(
            st["state"] == "running" || st["state"] == "cancelled",
            "{st}"
        );
        let st = wait_for("cancelled", || rebuild_status(&app, &cookie, id)).await;
        assert_eq!(st["done"], 0);
        drop(selfie);
        expect(post(&app, &cookie, &index, "start").await, StatusCode::OK).await;
        wait_for("done", index_status).await;
    }
}
