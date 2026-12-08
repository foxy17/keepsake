//! Hidden shots the owner shows to guests after all (`photo_unhide`, by path, so the choice
//! survives re-analysis and re-indexing). A regroup may still mark the photo hidden by the
//! numbers (`AdminPhoto.hidden`); guests see it while it is un-hidden (`AdminPhoto.unhidden`).
//! Not logged: the access log has no admin actions.

use axum::extract::{Json, State};
use pf_core::api::{AdminPhoto, UnhideRequest, UnhideResult};
use pf_core::types::EventId;

use super::{ApiJson, ApiPath, invalid, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiResult, db};
use crate::state::AppState;

/// Most photo ids one request may name.
const MAX_UNHIDE_IDS: usize = 1000;

/// `POST /events/{id}/photos/unhide` (`UnhideRequest`): shows the given hidden photos to guests
/// again (`unhidden: true`) or undoes that. Ids that are not photos of this event are ignored;
/// `changed` counts the photos whose choice changed.
pub(crate) async fn unhide(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<UnhideRequest>,
) -> ApiResult<Json<UnhideResult>> {
    load_event(&state, id).await?;
    if req.photo_ids.len() > MAX_UNHIDE_IDS {
        return Err(invalid(format!(
            "Choose at most {MAX_UNHIDE_IDS} photos at a time."
        )));
    }
    let changed = db(&state, move |s| {
        s.set_unhidden(id, &req.photo_ids, req.unhidden)
    })
    .await?;
    Ok(Json(UnhideResult { changed }))
}

/// Fills `unhidden` on the owner's photo list: `Some(true)` for a photo whose path the owner
/// showed again, `None` otherwise.
pub(crate) async fn fill_unhidden(
    state: &AppState,
    event: EventId,
    items: &mut [AdminPhoto],
) -> ApiResult<()> {
    if items.is_empty() {
        return Ok(());
    }
    let paths = db(state, move |s| s.unhidden_paths(event)).await?;
    for item in items {
        item.unhidden = paths.contains(&item.rel_path).then_some(true);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::FaceGrader;
    use pf_core::api::{CleanupMode, EventFeaturesPatch};
    use pf_core::fake::FakeGrader;
    use pf_core::testing::write_signal_png;
    use pf_store::EventUpdate;
    use serde_json::{Value, json};

    use crate::testing::{TestApp, body_json, call, test_app};

    const RED: [u8; 3] = [255, 0, 0];
    const FILE_TIME_MS: u64 = 1_700_000_023_456;

    async fn send(
        app: &TestApp,
        method: &str,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Response {
        let b = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie);
        let req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string())),
            None => b.body(Body::empty()),
        };
        call(&app.local, req.unwrap()).await
    }

    async fn ok(
        app: &TestApp,
        method: &str,
        uri: &str,
        cookie: &str,
        body: Option<Value>,
    ) -> Value {
        let resp = send(app, method, uri, cookie, body).await;
        assert_eq!(resp.status(), StatusCode::OK, "{method} {uri}");
        body_json(resp).await
    }

    /// One 200x180 face per frame (the same person), with optional `[blur, eyes, smile]`.
    fn frame(dir: &Path, rel: &str, sig: Option<[u8; 3]>, secs_after: u64) {
        let path = dir.join(rel);
        write_signal_png(&path, 300, 180, RED, RED, sig, None);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_millis(FILE_TIME_MS + secs_after * 1000))
            .unwrap();
    }

    /// Indexes the event through the API and waits for it to finish.
    async fn index(app: &TestApp, cookie: &str, id: i64) {
        let uri = format!("/admin/api/events/{id}/index");
        ok(app, "POST", &uri, cookie, Some(json!({"action": "start"}))).await;
        let deadline = Instant::now() + Duration::from_secs(10);
        while ok(app, "GET", &uri, cookie, None).await["state"] != "done" {
            assert!(Instant::now() < deadline, "indexing stuck");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Every id guests browsing "All photos" see, collapsed frames included.
    async fn guest_sees(app: &TestApp, guest: &str) -> Vec<i64> {
        let page = ok(
            app,
            "GET",
            "/e/alpha/api/photos?scope=all&limit=100",
            guest,
            None,
        )
        .await;
        let mut ids = Vec::new();
        for item in page["items"].as_array().unwrap() {
            assert!(item.get("hidden").is_none(), "{item}");
            ids.push(item["id"].as_i64().unwrap());
            for s in item["similar"].as_array().into_iter().flatten() {
                assert!(s.get("hidden").is_none(), "{s}");
                ids.push(s["id"].as_i64().unwrap());
            }
        }
        ids.sort_unstable();
        ids
    }

    /// Ids are assigned in indexing order, not file-name order; compare sorted.
    fn sorted<const N: usize>(mut ids: [i64; N]) -> Vec<i64> {
        ids.sort_unstable();
        ids.to_vec()
    }

    /// `(hidden, unhidden)` of the photo in the owner's list.
    async fn admin_flags(app: &TestApp, cookie: &str, id: i64, pid: i64) -> (Value, Value) {
        let page = ok(
            app,
            "GET",
            &format!("/admin/api/events/{id}/photos"),
            cookie,
            None,
        )
        .await;
        let item = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == pid)
            .unwrap()
            .clone();
        (item["hidden"].clone(), item["unhidden"].clone())
    }

    #[tokio::test]
    async fn the_owner_shows_a_hidden_photo_again() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "alpha", &[]).await.id;
        let other = app.seed_event("Beta", "beta", &[]).await;
        let foreign = app.seed_photo(
            &other,
            crate::testing::SeedPhoto {
                rel_path: "b.png",
                left: RED,
                right: RED,
            },
            false,
        );
        *app.state.grader.write().unwrap() = Some(Arc::new(FakeGrader) as Arc<dyn FaceGrader>);
        let dir = app.photo_dir("alpha");
        frame(&dir, "a.png", None, 0);
        frame(&dir, "b.png", Some([100, 0, 128]), 1); // eyes closed: a bad shot
        frame(&dir, "c.png", Some([255, 255, 255]), 2);
        index(&app, &cookie, id).await;
        let store = &app.state.store;
        store
            .update_event(
                id,
                EventUpdate {
                    features: Some(EventFeaturesPatch {
                        cleanup: Some(CleanupMode::CollapseHide),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let files = store.list_photo_files(id).unwrap();
        let [a, b, c] = ["a.png", "b.png", "c.png"]
            .map(|rel| files.iter().find(|f| f.rel_path == rel).unwrap().id);
        let guest = app.guest_cookie("alpha", "Ann").await;
        assert_eq!(
            guest_sees(&app, &guest).await,
            sorted([a, c]),
            "b is hidden"
        );
        assert_eq!(
            admin_flags(&app, &cookie, id, b).await,
            (json!(true), Value::Null)
        );
        let rev = store.exclusion_rev(id).unwrap();

        let unhide = format!("/admin/api/events/{id}/photos/unhide");
        let got = ok(
            &app,
            "POST",
            &unhide,
            &cookie,
            Some(json!({"photo_ids": [b, foreign, 999_999], "unhidden": true})),
        )
        .await;
        assert_eq!(got, json!({"changed": 1}));
        assert_eq!(store.exclusion_rev(id).unwrap(), rev + 1);
        assert_eq!(guest_sees(&app, &guest).await, sorted([a, b, c]));
        // Still a bad shot by the numbers, shown anyway.
        assert_eq!(
            admin_flags(&app, &cookie, id, b).await,
            (json!(true), json!(true))
        );
        assert_eq!(
            admin_flags(&app, &cookie, id, a).await,
            (Value::Null, Value::Null)
        );

        // A regroup marks it hidden again by the numbers; guests still see it.
        pf_indexer::recompute_cleanup(store, id).unwrap();
        assert!(store.get_photo(id, b).unwrap().unwrap().auto_hidden);
        assert_eq!(guest_sees(&app, &guest).await, sorted([a, b, c]));
        assert_eq!(
            admin_flags(&app, &cookie, id, b).await,
            (json!(true), json!(true))
        );

        // Undone.
        let got = ok(
            &app,
            "POST",
            &unhide,
            &cookie,
            Some(json!({"photo_ids": [b], "unhidden": false})),
        )
        .await;
        assert_eq!(got, json!({"changed": 1}));
        assert_eq!(guest_sees(&app, &guest).await, sorted([a, c]));
        assert_eq!(
            admin_flags(&app, &cookie, id, b).await,
            (json!(true), Value::Null)
        );
    }

    #[tokio::test]
    async fn unhide_checks_the_event_and_the_size() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "alpha", &[]).await.id;
        let resp = send(
            &app,
            "POST",
            "/admin/api/events/999999/photos/unhide",
            &cookie,
            Some(json!({"photo_ids": [1], "unhidden": true})),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let too_many: Vec<i64> = (1..=1001).collect();
        let resp = send(
            &app,
            "POST",
            &format!("/admin/api/events/{id}/photos/unhide"),
            &cookie,
            Some(json!({"photo_ids": too_many, "unhidden": true})),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body_json(resp).await["error"], "invalid");
        let got = ok(
            &app,
            "POST",
            &format!("/admin/api/events/{id}/photos/unhide"),
            &cookie,
            Some(json!({"photo_ids": [], "unhidden": true})),
        )
        .await;
        assert_eq!(got, json!({"changed": 0}));
    }
}
