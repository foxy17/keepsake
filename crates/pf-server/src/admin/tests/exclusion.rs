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

#[tokio::test]
async fn rejected_highlight_edits_leave_both_events_unchanged() {
    let app = test_app().await;
    let owner = app.admin_cookie().await;
    let (alpha, [first, replacement, ..]) = seed_alpha(&app).await;
    let beta = app
        .seed_event("Beta", "pw", &[photo("a.png", BLUE, BLUE)])
        .await;
    let foreign = items_id(&app, beta.id, "a.png");
    let path = format!("/events/{}/highlights", alpha.id);
    let save = |ids: Vec<i64>| {
        api(
            &app,
            "POST",
            &path,
            Some(&owner),
            Some(json!({"enabled":true,"ids":ids})),
        )
    };
    let original = expect_json(save(vec![first]).await, StatusCode::OK).await;

    for bad in [vec![replacement, foreign], vec![]] {
        assert_eq!(save(bad).await.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(get_json(&app, &owner, &path).await, original);
    }
    let other = format!("/events/{}/highlights", beta.id);
    assert_eq!(
        get_json(&app, &owner, &other).await,
        json!({"enabled":false,"ids":[]})
    );
}

#[tokio::test]
async fn highlights_grant_only_selected_shared_frames_when_browsing_is_off() {
    let app = test_app().await;
    let owner = app.admin_cookie().await;
    let (ev, [a, b, c, d]) = seed_alpha(&app).await;
    let guest = app.guest_cookie("alpha", "Guest").await;
    let path = format!("/events/{}/highlights", ev.id);
    let save = |body| api(&app, "POST", &path, Some(&owner), Some(body));
    let ids = || guest_get(&app, &guest, "/e/alpha/api/photo-ids?scope=highlights");
    let info = || guest_get(&app, &guest, "/e/alpha/api/event");
    assert_eq!(
        get_json(&app, &owner, &path).await,
        json!({"enabled":false,"ids":[]})
    );
    assert_eq!(
        expect_json(ids().await, StatusCode::OK).await["ids"],
        json!([])
    );
    assert!(expect_json(info().await, StatusCode::OK).await["highlights"].is_null());
    let picks = json!({"enabled":true,"ids":[a,b,c]});
    assert_eq!(
        expect_json(save(picks.clone()).await, StatusCode::OK).await,
        picks
    );
    assert_eq!(
        expect_json(info().await, StatusCode::OK).await["highlights"],
        true
    );
    assert_eq!(
        expect_json(ids().await, StatusCode::OK).await["ids"],
        json!([a, b, c])
    );
    let off = json!({"enabled":false,"ids":[]});
    assert_eq!(
        expect_json(save(off).await, StatusCode::OK).await["ids"],
        json!([a, b, c])
    );
    assert_eq!(
        expect_json(ids().await, StatusCode::OK).await["ids"],
        json!([])
    );
    assert_eq!(save(picks.clone()).await.status(), StatusCode::OK);
    for (photo, all_only) in [(a, true), (b, false)] {
        let change = json!({"excluded":true,"all_only":all_only,"photo_ids":[photo]});
        assert_eq!(
            set_exclusion(&app, &owner, ev.id, change).await.status(),
            StatusCode::OK
        );
    }
    assert_eq!(save(picks).await.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        expect_json(ids().await, StatusCode::OK).await["ids"],
        json!([c])
    );
    let page = guest_get(
        &app,
        &guest,
        "/e/alpha/api/photos?scope=highlights&show_hidden=true",
    )
    .await;
    let page = expect_json(page, StatusCode::OK).await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["id"], c);
    app.state
        .store
        .update_event(
            ev.id,
            pf_store::EventUpdate {
                allow_all_photos: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        expect_json(ids().await, StatusCode::OK).await["ids"],
        json!([c])
    );
    assert_eq!(
        expect_json(info().await, StatusCode::OK).await["highlights"],
        true
    );
    assert_eq!(
        guest_get(&app, &guest, "/e/alpha/api/photos?scope=all")
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    for kind in ["thumb", "preview", "download"] {
        for photo in [a, b, c, d] {
            let response =
                guest_get(&app, &guest, &format!("/e/alpha/api/photos/{photo}/{kind}")).await;
            assert_eq!(
                response.status(),
                if photo == c {
                    StatusCode::OK
                } else {
                    StatusCode::NOT_FOUND
                }
            );
        }
    }
    assert_eq!(
        save(json!({"enabled":false,"ids":[]})).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        guest_get(&app, &guest, &format!("/e/alpha/api/photos/{c}/download"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert!(expect_json(info().await, StatusCode::OK).await["highlights"].is_null());
}

#[tokio::test]
async fn share_folder_links_are_isolated_and_rechecked_after_edits() {
    let app = test_app().await;
    let owner = app.admin_cookie().await;
    let (ev, [a, b, c, d]) = seed_alpha(&app).await;
    let admin = format!("/events/{}/share-folders", ev.id);
    let change = |body| api(&app, "POST", &admin, Some(&owner), Some(body));
    let folder = expect_json(
        change(json!({"action":"create","name":"Portraits","ids":[a,b]})).await,
        StatusCode::OK,
    )
    .await[0]
        .clone();
    let id = &folder["id"];
    let other = expect_json(
        change(json!({"action":"create","name":"Friends","ids":[c]})).await,
        StatusCode::OK,
    )
    .await[0]
        .clone();
    assert_ne!(folder["path"], other["path"]);
    let base = format!("{}api", folder["path"].as_str().unwrap());
    let open = || {
        call(
            &app.public,
            Request::post(format!("{base}/open"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    // The link alone shows the form, and makes no guest.
    let before = open().await;
    assert!(before.headers().get(header::SET_COOKIE).is_none());
    let before = expect_json(before, StatusCode::OK).await;
    assert_eq!(before["session"], Value::Null);
    let enter = |body: Value| {
        call(
            &app.public,
            Request::post(format!("{base}/enter"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
    };
    expect_error(
        enter(json!({"name": " ", "password": ""})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "name_required",
    )
    .await;
    let ask_email = pf_store::EventUpdate {
        entry_fields: Some(pf_core::api::EntryFields {
            phone: pf_core::api::FieldRule::Hidden,
            email: pf_core::api::FieldRule::Required,
        }),
        ..Default::default()
    };
    app.state.store.update_event(ev.id, ask_email).unwrap();
    expect_error(
        enter(json!({"name": "Asha", "password": ""})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "email_required",
    )
    .await;
    assert!(app.state.store.list_guests(Some(ev.id)).unwrap().is_empty());
    let entered = enter(json!({"name": "Asha", "email": "a@b.in", "password": ""})).await;
    assert_eq!(entered.status(), StatusCode::OK);
    let row = app
        .state
        .store
        .query_log(&pf_store::LogFilter::default())
        .unwrap()
        .remove(0);
    assert_eq!(row.guest_name.as_deref(), Some("Asha"));
    assert_eq!(row.detail, json!({"folder_id": id, "folder": "Portraits"}));
    let cookie = entered.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let session = body_json(entered).await;
    assert_eq!(
        (&session["name"], &session["link_label"]),
        (&json!("Asha"), &json!("Portraits"))
    );
    let reopen = Request::post(format!("{base}/open"))
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let info = body_json(call(&app.public, reopen).await).await;
    assert_eq!(info["session"]["name"], "Asha", "not asked again");
    assert_eq!(info["session"]["link_label"], "Portraits");
    assert_eq!(info["allow_all_photos"], false);
    let get = |path: &str| {
        let req = Request::get(format!("{base}/{path}"))
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        call(&app.public, req)
    };
    assert_eq!(
        guest_get(&app, &cookie, "/e/alpha/api/photos?scope=all")
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let second = format!("{}api/photos?scope=link", other["path"].as_str().unwrap());
    assert_eq!(
        guest_get(&app, &cookie, &second).await.status(),
        StatusCode::UNAUTHORIZED
    );
    for route in [
        "photos?scope=all",
        "photo-ids?scope=family",
        "photos?scope=together",
        "cover",
    ] {
        assert_eq!(get(route).await.status(), StatusCode::NOT_FOUND, "{route}");
    }
    assert_eq!(
        get("photo-ids?scope=mine").await.status(),
        StatusCode::CONFLICT
    );
    assert_eq!(info["uploads_open"], false);
    assert_eq!(
        get(&format!("photos/{d}/download")).await.status(),
        StatusCode::NOT_FOUND
    );
    let upload = || {
        let mut body = b"--x\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"guest.png\"\r\nContent-Type: image/png\r\n\r\n".to_vec();
        body.extend(std::fs::read(Path::new(&ev.photo_dir).join("a.png")).unwrap());
        body.extend_from_slice(b"\r\n--x--\r\n");
        call(
            &app.public,
            Request::post(format!("{base}/uploads"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
                .body(Body::from(body))
                .unwrap(),
        )
    };
    expect_error(upload().await, StatusCode::FORBIDDEN, "uploads_off").await;
    let allow_uploads = |deadline| {
        app.state
            .store
            .update_event(
                ev.id,
                pf_store::EventUpdate {
                    features: Some(pf_core::api::EventFeaturesPatch {
                        uploads_enabled: Some(true),
                        uploads_until: Some(deadline),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap()
    };
    allow_uploads(None);
    assert_eq!(body_json(open().await).await["uploads_open"], true);
    assert_eq!(upload().await.status(), StatusCode::CREATED);
    assert_eq!(body_json(get("uploads").await).await["used"], 1);
    allow_uploads(Some(now() - 1));
    expect_error(upload().await, StatusCode::FORBIDDEN, "uploads_closed").await;
    let save = api(
        &app,
        "POST",
        &format!("/events/{}/highlights", ev.id),
        Some(&owner),
        Some(json!({"enabled":true,"ids":[a,c]})),
    )
    .await;
    assert_eq!(save.status(), StatusCode::OK);
    assert_eq!(
        body_json(get("photo-ids?scope=highlights").await).await["ids"],
        json!([a, c])
    );
    assert_eq!(
        get(&format!("photos/{c}/preview")).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        get(&format!("photos/{d}/preview")).await.status(),
        StatusCode::NOT_FOUND
    );
    let off = api(
        &app,
        "POST",
        &format!("/events/{}/highlights", ev.id),
        Some(&owner),
        Some(json!({"enabled":false,"ids":[a,c]})),
    )
    .await;
    assert_eq!(off.status(), StatusCode::OK);
    assert_eq!(
        get(&format!("photos/{c}/preview")).await.status(),
        StatusCode::NOT_FOUND
    );

    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("green.png");
    pf_core::testing::write_color_png(&file, 300, 200, GREEN, GREEN);
    let mut body =
        b"--x\r\nContent-Disposition: form-data; name=\"selfie\"; filename=\"green.png\"\r\n\r\n"
            .to_vec();
    body.extend(std::fs::read(file).unwrap());
    body.extend(b"\r\n--x--\r\n");
    let req = Request::post(format!("{base}/selfie"))
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
        .body(Body::from(body))
        .unwrap();
    let ticket = expect_json(call(&app.public, req).await, StatusCode::ACCEPTED).await;
    let poll = format!("selfie/{}", ticket["ticket"].as_str().unwrap());
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let job = expect_json(get(&poll).await, StatusCode::OK).await;
            if job["state"] == "done" {
                assert_eq!(job["match_count"], 2);
                break;
            }
            assert_ne!(job["state"], "failed");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let mine = body_json(get("photo-ids?scope=mine").await).await;
    let ids = mine["ids"].as_array().unwrap();
    assert!(ids.contains(&json!(b)) && ids.contains(&json!(d)));
    assert_eq!(body_json(get("photos?scope=mine").await).await["total"], 2);
    for kind in ["thumb", "preview", "download"] {
        assert_eq!(
            get(&format!("photos/{d}/{kind}")).await.status(),
            StatusCode::OK
        );
        assert_eq!(
            get(&format!("photos/{a}/{kind}")).await.status(),
            StatusCode::OK
        );
        assert_eq!(
            get(&format!("photos/{c}/{kind}")).await.status(),
            StatusCode::NOT_FOUND
        );
    }
    app.state
        .store
        .update_event(
            ev.id,
            pf_store::EventUpdate {
                allow_all_photos: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        body_json(get("photo-ids?scope=link").await).await["ids"],
        json!([a, b])
    );
    let batch = body_bytes(get(&format!("thumbs?ids={a},{c}")).await).await;
    assert_eq!(&batch[..4], b"KST1");
    let first_len = u32::from_be_bytes(batch[14..18].try_into().unwrap()) as usize;
    assert!(first_len > 0);
    assert_eq!(&batch[18 + first_len + 8..], &[0, 0, 0, 0]);
    let zip = Request::post(format!("{base}/zip"))
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!("ids={a},{c}")))
        .unwrap();
    let bytes = body_bytes(call(&app.public, zip).await).await;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(archive.len(), 1);
    assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "a.png");
    assert_eq!(
        change(json!({"action":"remove","id":id,"ids":[a]}))
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        get(&format!("photos/{a}/download")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        change(json!({"action":"add","id":id,"ids":[b,c]}))
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        body_json(get("photo-ids?scope=link").await).await["ids"],
        json!([b, c])
    );
    assert_eq!(
        set_exclusion(
            &app,
            &owner,
            ev.id,
            json!({"excluded":true,"photo_ids":[b]})
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        get(&format!("photos/{b}/thumb")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        body_json(get("photo-ids?scope=link").await).await["ids"],
        json!([c])
    );
    let rejected = change(json!({"action":"add","id":id,"ids":[a,b]})).await;
    assert_eq!(rejected.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body_json(get("photo-ids?scope=link").await).await["ids"],
        json!([c])
    );
    assert_eq!(
        change(json!({"action":"revoke","id":id})).await.status(),
        StatusCode::OK
    );
    assert_eq!(open().await.status(), StatusCode::GONE);
    assert_eq!(
        get(&format!("photos/{d}/preview")).await.status(),
        StatusCode::GONE
    );
    assert_eq!(upload().await.status(), StatusCode::GONE);
    assert_eq!(
        get(&format!("photos/{c}/download")).await.status(),
        StatusCode::GONE
    );
}
