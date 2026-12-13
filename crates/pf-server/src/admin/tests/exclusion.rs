//! Photo exclusions: browsing with filters, excluding by id and by folder, cover rules, and the
//! flag surviving a rescan.

use super::*;

/// Alpha with `a.png`, `b.png`, `sub dir/c.png`, `sub dir/deep/d.png`; returns the event and the
/// four photo ids in that order.
async fn seed_alpha(app: &TestApp) -> (pf_store::EventRow, [i64; 4]) {
    let ev = app
        .seed_event(
            "Alpha",
            "pw",
            &[
                photo("a.png", RED, RED),
                photo("b.png", RED, GREEN),
                photo("sub dir/c.png", BLUE, BLUE),
                photo("sub dir/deep/d.png", GREEN, GREEN),
            ],
        )
        .await;
    let ids = [
        items_id(app, ev.id, "a.png"),
        items_id(app, ev.id, "b.png"),
        items_id(app, ev.id, "sub dir/c.png"),
        items_id(app, ev.id, "sub dir/deep/d.png"),
    ];
    (ev, ids)
}

async fn set_exclusion(app: &TestApp, cookie: &str, event: i64, body: Value) -> Response {
    api(
        app,
        "POST",
        &format!("/events/{event}/photos/exclusion"),
        Some(cookie),
        Some(body),
    )
    .await
}

async fn get_json(app: &TestApp, cookie: &str, path: &str) -> Value {
    expect_json(
        api(app, "GET", path, Some(cookie), None).await,
        StatusCode::OK,
    )
    .await
}

/// `(rel_path, excluded)` of every item of a photo page.
fn page_items(page: &Value) -> Vec<(String, bool)> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["rel_path"].as_str().unwrap().to_string(),
                p["excluded"].as_bool().unwrap(),
            )
        })
        .collect()
}

/// Status of a guest GET on the public listener.
async fn guest_get(app: &TestApp, cookie: &str, path: &str) -> Response {
    let req = Request::get(path)
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    call(&app.public, req).await
}

#[tokio::test]
async fn all_hidden_is_independent_of_global_exclusion_and_clears_the_cover() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (ev, [a, ..]) = seed_alpha(&app).await;
    let id = ev.id;
    app.state
        .store
        .update_event(
            id,
            pf_store::EventUpdate {
                cover_photo_id: Some(Some(a)),
                ..Default::default()
            },
        )
        .unwrap();
    let body = json!({"all_only": true, "excluded": true, "photo_ids": [a]});
    let res = expect_json(set_exclusion(&app, &cookie, id, body).await, StatusCode::OK).await;
    assert_eq!(
        res,
        json!({"changed":1,"excluded_count":0,"cover_cleared":true})
    );
    let page = get_json(
        &app,
        &cookie,
        &format!("/events/{id}/photos?filter=all_hidden"),
    )
    .await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["all_hidden"], true);
    assert_eq!(page["items"][0]["excluded"], false);
}

#[tokio::test]
async fn exclude_and_share_again_by_id() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (ev, [a, b, c, d]) = seed_alpha(&app).await;
    let id = ev.id;

    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": true, "photo_ids": [a, b]}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        res,
        json!({"changed": 2, "excluded_count": 2, "cover_cleared": false})
    );

    let page = get_json(&app, &cookie, &format!("/events/{id}/photos")).await;
    assert_eq!(page["total"], 4);
    assert_eq!(
        page_items(&page),
        vec![
            ("a.png".to_string(), true),
            ("b.png".to_string(), true),
            ("sub dir/c.png".to_string(), false),
            ("sub dir/deep/d.png".to_string(), false),
        ]
    );
    let page = get_json(
        &app,
        &cookie,
        &format!("/events/{id}/photos?filter=excluded"),
    )
    .await;
    assert_eq!(page["total"], 2);
    let ids: Vec<i64> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![a, b]);
    let page = get_json(&app, &cookie, &format!("/events/{id}/photos?filter=shared")).await;
    assert_eq!(page["total"], 2);
    let ids: Vec<i64> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![c, d]);
    let page = get_json(&app, &cookie, &format!("/events/{id}/photos?filter=all")).await;
    assert_eq!(page["total"], 4);

    let e = get_json(&app, &cookie, &format!("/events/{id}")).await;
    assert_eq!(
        (e["photo_count"].clone(), e["excluded_count"].clone()),
        (json!(4), json!(2))
    );

    // Guests no longer get it; the owner still does.
    let guest = app.guest_cookie("alpha", "Guest").await;
    let guest_thumb = format!("/e/alpha/api/photos/{a}/thumb");
    let resp = guest_get(&app, &guest, &guest_thumb).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let resp = api(
        &app,
        "GET",
        &format!("/events/{id}/photos/{a}/thumb"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);

    // Sharing again restores it; already-shared ids do not count as changed.
    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": false, "photo_ids": [a, c]}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        res,
        json!({"changed": 1, "excluded_count": 1, "cover_cleared": false})
    );
    let resp = guest_get(&app, &guest, &guest_thumb).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn exclude_by_folder_and_list_folders() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (ev, [a, _, c, d]) = seed_alpha(&app).await;
    let id = ev.id;

    let folders = get_json(&app, &cookie, &format!("/events/{id}/photo-folders")).await;
    assert_eq!(
        folders,
        json!([
            {"path": "sub dir", "photo_count": 2, "excluded_count": 0},
            {"path": "sub dir/deep", "photo_count": 1, "excluded_count": 0},
        ])
    );

    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": true, "folder": "sub dir"}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        res,
        json!({"changed": 2, "excluded_count": 2, "cover_cleared": false})
    );
    let page = get_json(
        &app,
        &cookie,
        &format!("/events/{id}/photos?folder=sub%20dir&filter=excluded"),
    )
    .await;
    assert_eq!(page["total"], 2);
    let ids: Vec<i64> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![c, d]);
    let page = get_json(
        &app,
        &cookie,
        &format!("/events/{id}/photos?folder=sub%20dir%2Fdeep"),
    )
    .await;
    assert_eq!(
        page_items(&page),
        vec![("sub dir/deep/d.png".to_string(), true)]
    );
    let folders = get_json(&app, &cookie, &format!("/events/{id}/photo-folders")).await;
    assert_eq!(
        folders,
        json!([
            {"path": "sub dir", "photo_count": 2, "excluded_count": 2},
            {"path": "sub dir/deep", "photo_count": 1, "excluded_count": 1},
        ])
    );
    assert!(!app.state.store.get_photo(id, a).unwrap().unwrap().excluded);

    // Re-sharing the subfolder only touches what is under it.
    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": false, "folder": "sub dir/deep"}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        res,
        json!({"changed": 1, "excluded_count": 1, "cover_cleared": false})
    );

    expect_error(
        api(
            &app,
            "GET",
            "/events/999/photo-folders",
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
}

#[tokio::test]
async fn exclusion_request_is_validated() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (ev, [a, ..]) = seed_alpha(&app).await;
    let beta = app
        .seed_event("Beta", "pw", &[photo("x.png", BLUE, BLUE)])
        .await;
    let beta_photo = app.state.store.list_photo_ids(beta.id).unwrap()[0];
    let id = ev.id;

    let too_many: Vec<i64> = (1..=1001).collect();
    let bad = [
        json!({"excluded": true, "photo_ids": [a], "folder": "sub dir"}),
        json!({"excluded": true}),
        json!({"excluded": true, "photo_ids": []}),
        json!({"excluded": true, "photo_ids": too_many}),
        json!({"excluded": true, "folder": ""}),
        json!({"excluded": true, "folder": "/sub dir"}),
        json!({"excluded": true, "folder": "sub dir/"}),
        json!({"excluded": true, "folder": "a/../b"}),
        json!({"excluded": true, "folder": "a\\b"}),
        json!({"excluded": true, "folder": "."}),
        json!({"excluded": true, "folder": "a//b"}),
        json!({"photo_ids": [a]}),
    ];
    for body in bad {
        let resp = set_exclusion(&app, &cookie, id, body.clone()).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body_json(resp).await["error"], "invalid", "{body}");
    }
    assert_eq!(app.state.store.event_counts(id).unwrap().excluded, 0);

    // Another event's ids change nothing, here or there.
    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": true, "photo_ids": [beta_photo]}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        res,
        json!({"changed": 0, "excluded_count": 0, "cover_cleared": false})
    );
    assert!(
        app.state
            .store
            .get_shared_photo(beta.id, beta_photo)
            .unwrap()
            .is_some()
    );

    // Exactly 1000 ids is fine.
    let max: Vec<i64> = std::iter::once(a).chain(100_000..100_999).collect();
    assert_eq!(max.len(), 1000);
    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": true, "photo_ids": max}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(res["changed"], 1);

    expect_error(
        set_exclusion(
            &app,
            &cookie,
            999,
            json!({"excluded": true, "photo_ids": [a]}),
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
    for q in [
        "filter=nope",
        "folder=",
        "folder=%2Fsub%20dir",
        "folder=a%2F..%2Fb",
    ] {
        expect_error(
            api(
                &app,
                "GET",
                &format!("/events/{id}/photos?{q}"),
                Some(&cookie),
                None,
            )
            .await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
        )
        .await;
    }
}

#[tokio::test]
async fn cover_rules() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (ev, [a, b, ..]) = seed_alpha(&app).await;
    let id = ev.id;
    let path = format!("/events/{id}");
    let patch = |v: Value| api(&app, "PATCH", &path, Some(&cookie), Some(v));

    let e = expect_json(patch(json!({"cover_photo_id": a})).await, StatusCode::OK).await;
    assert_eq!(e["cover_photo_id"], a);
    // Excluding something else keeps the cover.
    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": true, "photo_ids": [b]}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(res["cover_cleared"], false);
    let res = expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": true, "photo_ids": [a]}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        res,
        json!({"changed": 1, "excluded_count": 2, "cover_cleared": true})
    );
    let e = get_json(&app, &cookie, &path).await;
    assert_eq!(e["cover_photo_id"], Value::Null);

    let body = expect_json(
        patch(json!({"cover_photo_id": a})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert_eq!(body["error"], "invalid");
    assert_eq!(
        body["message"],
        "That photo is not shared with guests. Share it again to use it as the cover."
    );
    // A refused patch writes nothing, even its valid fields.
    let resp = patch(json!({"name": "Renamed", "cover_photo_id": a})).await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "invalid").await;
    let row = app.state.store.get_event(id).unwrap().unwrap();
    assert_eq!((row.name.as_str(), row.cover_photo_id), ("Alpha", None));

    // Re-sharing does not bring the cover back, but the photo can be the cover again.
    expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": false, "photo_ids": [a]}),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let e = get_json(&app, &cookie, &path).await;
    assert_eq!(e["cover_photo_id"], Value::Null);
    let e = expect_json(patch(json!({"cover_photo_id": a})).await, StatusCode::OK).await;
    assert_eq!(e["cover_photo_id"], a);
}

#[tokio::test]
async fn exclusion_survives_rescan_of_a_changed_file() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let dir = new_folder(&app, "rescan");
    pf_core::testing::write_color_png(dir.join("a.png"), 120, 80, RED, GREEN);
    pf_core::testing::write_color_png(dir.join("b.png"), 120, 80, BLUE, GREEN);
    let ev = create_event(&app, &cookie, "Rescan", &dir).await;
    let id = ev["id"].as_i64().unwrap();
    let slug = ev["slug"].as_str().unwrap().to_string();
    let index_path = format!("/events/{id}/index");
    let start = || {
        api(
            &app,
            "POST",
            &index_path,
            Some(&cookie),
            Some(json!({"action": "start"})),
        )
    };
    expect_json(start().await, StatusCode::OK).await;
    wait_index(&app, &cookie, id, "done").await;
    let old_a = items_id(&app, id, "a.png");
    expect_json(
        set_exclusion(
            &app,
            &cookie,
            id,
            json!({"excluded": true, "photo_ids": [old_a]}),
        )
        .await,
        StatusCode::OK,
    )
    .await;

    // Re-exported: different pixels and size, so the rescan replaces the row.
    pf_core::testing::write_color_png(dir.join("a.png"), 320, 200, GREEN, BLUE);
    expect_json(start().await, StatusCode::OK).await;
    wait_index(&app, &cookie, id, "done").await;

    let new_a = items_id(&app, id, "a.png");
    assert_ne!(new_a, old_a, "a changed file gets a new id");
    let page = get_json(&app, &cookie, &format!("/events/{id}/photos")).await;
    assert_eq!(
        page_items(&page),
        vec![("a.png".to_string(), true), ("b.png".to_string(), false)]
    );
    let e = get_json(&app, &cookie, &format!("/events/{id}")).await;
    assert_eq!(
        (e["photo_count"].clone(), e["excluded_count"].clone()),
        (json!(2), json!(1))
    );

    let guest = app.guest_cookie(&slug, "Guest").await;
    let resp = guest_get(&app, &guest, &format!("/e/{slug}/api/photos?scope=all")).await;
    let page = expect_json(resp, StatusCode::OK).await;
    let ids: Vec<i64> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![items_id(&app, id, "b.png")], "{page}");
    assert_eq!(page["total"], 1, "{page}");
}
