//! Photos the owner marked as not shared: every guest route treats them as if they did not
//! exist, from the moment they are excluded.

use super::*;

/// Marks (or unmarks) the photos at `rels` of event alpha as not shared.
fn exclude(fx: &Fx, rels: &[&str], on: bool) {
    let ids: Vec<i64> = rels.iter().map(|r| fx.id(&fx.a, r)).collect();
    fx.app
        .state
        .store
        .set_photos_excluded(fx.a.id, &ids, on, 0)
        .unwrap();
}

async fn photo_ids(app: &TestApp, cookie: &str, query: &str) -> Vec<i64> {
    let resp = get(
        &app.local,
        &format!("/e/alpha/api/photo-ids?{query}"),
        Some(cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK, "photo-ids?{query}");
    serde_json::from_value::<PhotoIds>(body_json(resp).await)
        .unwrap()
        .ids
}

#[tokio::test]
async fn excluded_photo_answers_like_an_unknown_id_on_every_route() {
    for allow_all in [true, false] {
        let fx = fixture().await;
        fx.update(
            &fx.a,
            EventUpdate {
                allow_all_photos: Some(allow_all),
                ..Default::default()
            },
        );
        let cookie = fx.cookie(&fx.a, "Ann").await;
        selfie(&fx.app, &cookie, RED, RED).await; // r1, r2, rg enter Ann's allowed set
        let (r1, r2) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "r2.png"));
        exclude(&fx, &["r2.png"], true);
        for route in ["thumb", "preview", "download"] {
            let gone = get(
                &fx.app.public,
                &format!("/e/alpha/api/photos/{r2}/{route}"),
                Some(&cookie),
            )
            .await;
            let never = get(
                &fx.app.public,
                &format!("/e/alpha/api/photos/999999/{route}"),
                Some(&cookie),
            )
            .await;
            assert_eq!(
                (gone.status(), never.status()),
                (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND),
                "{route} (allow_all {allow_all})"
            );
            assert_eq!(
                gone.headers().get(header::CACHE_CONTROL),
                never.headers().get(header::CACHE_CONTROL),
                "{route}"
            );
            assert_eq!(body_json(gone).await, body_json(never).await, "{route}");
        }
        // A browser opening the download link gets the same page for both.
        assert_eq!(
            browser_get_page(&fx.app, &cookie, r2).await,
            browser_get_page(&fx.app, &cookie, 999_999).await
        );

        let zip = post_zip(
            &fx.app.public,
            "alpha",
            Some(&cookie),
            &format!("{r2},{r1}"),
        )
        .await;
        assert_eq!(zip.status(), StatusCode::OK);
        assert_eq!(names(&unzip(&body_bytes(zip).await)), ["r1.png"]); // no entry, no MISSING.txt
        let gone = post_zip(&fx.app.public, "alpha", Some(&cookie), &r2.to_string()).await;
        let never = post_zip(&fx.app.public, "alpha", Some(&cookie), "999999").await;
        assert_eq!(
            (gone.status(), never.status()),
            (StatusCode::OK, StatusCode::OK)
        );
        let (gone, never) = (body_bytes(gone).await, body_bytes(never).await);
        assert!(unzip(&gone).is_empty());
        assert_eq!(gone, never);
        // Nothing logged as viewed or downloaded.
        assert!(fx.log(&fx.a).iter().all(|l| l.detail["photo_id"] != r2));
    }
}

/// `(status, body)` of the download link as a browser sees it.
async fn browser_get_page(app: &TestApp, cookie: &str, id: i64) -> (StatusCode, Vec<u8>) {
    let req = build(
        "GET",
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(cookie),
    )
    .header(header::ACCEPT, "text/html")
    .body(Body::empty())
    .unwrap();
    let resp = call(&app.public, req).await;
    (resp.status(), body_bytes(resp).await.to_vec())
}

/// An excluded converted photo answers like an unknown id too: its copy is never reached.
#[tokio::test]
async fn excluded_converted_photo_answers_like_an_unknown_id() {
    let fx = fixture().await;
    let heic = fx.app.seed_photo(
        &fx.a,
        SeedPhoto {
            rel_path: "sub/IMG_0001.HEIC",
            left: RED,
            right: RED,
        },
        true,
    );
    let cookie = fx.cookie(&fx.a, "Ann").await;
    let download = |id: i64| format!("/e/alpha/api/photos/{id}/download");
    let resp = get(&fx.app.public, &download(heic), Some(&cookie)).await;
    assert_eq!(resp.status(), StatusCode::OK, "served before exclusion");
    exclude(&fx, &["sub/IMG_0001.HEIC"], true);

    for route in ["thumb", "preview", "download"] {
        let uri = |id: i64| format!("/e/alpha/api/photos/{id}/{route}");
        let gone = get(&fx.app.public, &uri(heic), Some(&cookie)).await;
        let never = get(&fx.app.public, &uri(999_999), Some(&cookie)).await;
        assert_eq!(gone.status(), StatusCode::NOT_FOUND, "{route}");
        assert_eq!(never.status(), StatusCode::NOT_FOUND, "{route}");
        assert_eq!(
            gone.headers().get(header::CACHE_CONTROL),
            never.headers().get(header::CACHE_CONTROL),
            "{route}"
        );
        assert_eq!(body_json(gone).await, body_json(never).await, "{route}");
    }
    assert_eq!(
        browser_get_page(&fx.app, &cookie, heic).await,
        browser_get_page(&fx.app, &cookie, 999_999).await
    );
    let gone = post_zip(&fx.app.public, "alpha", Some(&cookie), &heic.to_string()).await;
    let never = post_zip(&fx.app.public, "alpha", Some(&cookie), "999999").await;
    let (gone, never) = (body_bytes(gone).await, body_bytes(never).await);
    assert!(unzip(&gone).is_empty());
    assert_eq!(gone, never);
}

#[tokio::test]
async fn all_hidden_needs_a_match_even_when_browsing_is_on() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Ann").await;
    let id = fx.id(&fx.a, "r2.png");
    let store = &fx.app.state.store;
    store.set_all_hidden(fx.a.id, &[id], true).unwrap();
    let query = "scope=all&ungrouped=true&show_hidden=true";
    let ids = photo_ids(&fx.app, &cookie, query).await;
    assert!(!ids.contains(&id));
    let page = page(&fx.app, &cookie, &format!("{query}&limit=2&offset=2")).await;
    assert_eq!((page.total, page.next_offset), (4, None));
    assert_eq!(
        page.items.iter().map(|p| p.id).collect::<Vec<_>>(),
        ids[2..]
    );
    for route in ["thumb", "preview", "download"] {
        let path = format!("/e/alpha/api/photos/{id}/{route}");
        assert_eq!(
            get(&fx.app.public, &path, Some(&cookie)).await.status(),
            StatusCode::NOT_FOUND
        );
    }
    let zip = post_zip(&fx.app.public, "alpha", Some(&cookie), &id.to_string()).await;
    assert!(unzip(&body_bytes(zip).await).is_empty());
    selfie(&fx.app, &cookie, RED, RED).await;
    assert!(
        photo_ids(&fx.app, &cookie, "scope=mine")
            .await
            .contains(&id)
    );
    let zip = post_zip(&fx.app.public, "alpha", Some(&cookie), &id.to_string()).await;
    assert_eq!(names(&unzip(&body_bytes(zip).await)), ["r2.png"]);
    assert!(!photo_ids(&fx.app, &cookie, query).await.contains(&id));
    store.set_all_hidden(fx.a.id, &[id], false).unwrap();
    assert!(photo_ids(&fx.app, &cookie, query).await.contains(&id));
}

#[tokio::test]
async fn excluded_photo_leaves_all_photos() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Ann").await;
    exclude(&fx, &["r2.png"], true);
    let (p1, p2) = (
        page(&fx.app, &cookie, "scope=all&limit=2").await,
        page(&fx.app, &cookie, "scope=all&limit=2&offset=2").await,
    );
    assert_eq!(
        (p1.total, p1.next_offset, p2.total, p2.next_offset),
        (4, Some(2), 4, None)
    );
    let listed: Vec<i64> = p1.items.iter().chain(&p2.items).map(|p| p.id).collect();
    assert_eq!(
        listed.iter().copied().collect::<HashSet<_>>(),
        fx.ids(&fx.a, &["g1.png", "k.png", "r1.png", "rg.png"])
    );
    assert_eq!(listed.len(), 4, "no repeats");
    assert_eq!(photo_ids(&fx.app, &cookie, "scope=all").await, listed);
}

#[tokio::test]
async fn excluded_photo_leaves_search_results_and_counts() {
    let fx = fixture().await;
    exclude(&fx, &["r2.png"], true);
    let cookie = fx.cookie(&fx.a, "Ann").await;
    assert_eq!(
        selfie(&fx.app, &cookie, RED, RED).await,
        SelfieStatus::Done { match_count: 2 }
    );
    let two = fx.ids(&fx.a, &["r1.png", "rg.png"]);
    assert_eq!(mine(&fx.app, &cookie, 2).await, two); // loosest setting too
    assert_eq!(mine(&fx.app, &cookie, 0).await, two);
    let p = page(&fx.app, &cookie, "scope=mine&adjust=2").await;
    assert_eq!((p.total, p.next_offset), (2, None));
    let search: Vec<_> = fx
        .log(&fx.a)
        .into_iter()
        .filter(|l| l.kind == LogKind::Search)
        .collect();
    assert_eq!(search.len(), 1);
    assert_eq!(search[0].detail, json!({"matches": 2}));
    for adjust in [0, 2] {
        let ids = photo_ids(&fx.app, &cookie, &format!("scope=mine&adjust={adjust}")).await;
        assert_eq!(ids.into_iter().collect::<HashSet<_>>(), two, "{adjust}");
    }
}

#[tokio::test]
async fn exclusion_after_search_revokes_access() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            allow_all_photos: Some(false),
            ..Default::default()
        },
    );
    let cookie = fx.cookie(&fx.a, "Ann").await;
    selfie(&fx.app, &cookie, RED, RED).await;
    let r2 = fx.id(&fx.a, "r2.png");
    let urls = ["thumb", "preview", "download"].map(|r| format!("/e/alpha/api/photos/{r2}/{r}"));
    let before = get(&fx.app.public, &urls[0], Some(&cookie)).await;
    assert_eq!(
        (
            before.status(),
            before.headers()[header::CACHE_CONTROL].to_str().unwrap()
        ),
        (StatusCode::OK, IMMUTABLE)
    );
    exclude(&fx, &["r2.png"], true); // no new selfie, same allowed set
    for url in &urls {
        let resp = get(&fx.app.public, url, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{url}");
    }
    let zip = post_zip(&fx.app.public, "alpha", Some(&cookie), &r2.to_string()).await;
    assert!(unzip(&body_bytes(zip).await).is_empty());
    assert!(!mine(&fx.app, &cookie, 0).await.contains(&r2));
    exclude(&fx, &["r2.png"], false); // re-sharing restores it everywhere
    for url in &urls {
        let resp = get(&fx.app.public, url, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::OK, "{url}");
    }
    assert!(mine(&fx.app, &cookie, 0).await.contains(&r2));
}

#[tokio::test]
async fn excluding_the_cover_takes_it_off_the_landing_page() {
    let fx = fixture().await;
    let r1 = fx.id(&fx.a, "r1.png");
    fx.update(
        &fx.a,
        EventUpdate {
            cover_photo_id: Some(Some(r1)),
            ..Default::default()
        },
    );
    assert_eq!(
        get(&fx.app.public, "/e/alpha/api/cover", None)
            .await
            .status(),
        StatusCode::OK
    );
    exclude(&fx, &["r1.png"], true);
    assert_eq!(
        get(&fx.app.public, "/e/alpha/api/cover", None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let ev = body_json(get(&fx.app.public, "/e/alpha/api/event", None).await).await;
    assert_eq!(ev["has_cover"], false);
}

async fn rev(fx: &Fx, slug: &str, cookie: &str) -> String {
    let resp = post_json(
        &fx.app.public,
        &format!("/e/{slug}/api/heartbeat"),
        Some(cookie),
        json!({"page": "mine"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    resp.headers()["x-exclusion-rev"]
        .to_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn heartbeat_reports_the_exclusion_revision() {
    let fx = fixture().await;
    let (ann, bob) = (fx.cookie(&fx.a, "Ann").await, fx.cookie(&fx.b, "Bob").await);
    assert_eq!(rev(&fx, "alpha", &ann).await, "0");
    exclude(&fx, &["r2.png"], true);
    assert_eq!(rev(&fx, "alpha", &ann).await, "1");
    assert_eq!(rev(&fx, "beta", &bob).await, "0");
    exclude(&fx, &["r2.png"], false);
    assert_eq!(rev(&fx, "alpha", &ann).await, "2");
}

/// `list_shared_cleanup` and `shared_cleanup_by_ids` (the cleanup lists) are shared queries too.
#[test]
fn guest_code_uses_only_shared_photo_queries() {
    for (file, src) in [
        ("mod.rs", include_str!("../mod.rs")),
        ("photos.rs", include_str!("../photos.rs")),
        ("images.rs", include_str!("../images.rs")),
        ("event.rs", include_str!("../event.rs")),
        ("zip.rs", include_str!("../zip.rs")),
        ("selfie.rs", include_str!("../selfie.rs")),
        ("enter.rs", include_str!("../enter.rs")),
        ("heartbeat.rs", include_str!("../heartbeat.rs")),
        ("thumbs.rs", include_str!("../thumbs.rs")),
        ("collapse.rs", include_str!("../collapse.rs")),
        ("uploads.rs", include_str!("../uploads.rs")),
        ("family.rs", include_str!("../family.rs")),
        ("link.rs", include_str!("../link.rs")),
        ("not_me.rs", include_str!("../not_me.rs")),
    ] {
        for banned in [
            ".get_photo(",
            ".get_photos_by_ids(",
            ".list_photos(",
            ".list_photo_ids(",
            ".event_counts(",
            ".search_expanded(",
            ".search(",
        ] {
            assert!(
                !src.contains(banned),
                "{file} calls {banned} which can return photos that are not shared"
            );
        }
    }
}
