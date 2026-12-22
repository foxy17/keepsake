//! Guest API tests. Event A "alpha" (password "alpha") holds `r1` RED|RED, `r2` RED|RED,
//! `rg` RED|GREEN, `g1` GREEN|GREEN and `k` BLACK|BLACK; event B "beta" (password "beta")
//! holds `b1` BLUE|BLUE. Each non-black colour is one `FakeAnalyzer` face.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use pf_core::api::{
    DownloadMode, EventPublic, EventStatus, GuestPage, LogKind, PhotoIds, PhotoPage, SelfieFailure,
    SelfieStatus, SelfieTicket,
};
use pf_core::fake::FakeAnalyzer;
use pf_core::traits::FaceAnalyzer;
use pf_core::types::{AnalyzeOpts, AnalyzedFace};
use pf_services::JobQueue;
use pf_store::{EventRow, EventUpdate, LogFilter, NewPhoto};
use serde_json::{Value, json};

use crate::client::ClientInfo;
use crate::testing::{SeedPhoto, TestApp, body_bytes, body_json, call, test_app};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK: [u8; 3] = [0, 0, 0];

const IMMUTABLE: &str = "private, max-age=31536000, immutable";

struct Fx {
    app: TestApp,
    a: EventRow,
    b: EventRow,
}

async fn fixture() -> Fx {
    let app = test_app().await;
    let photo = |rel_path, left, right| SeedPhoto {
        rel_path,
        left,
        right,
    };
    let a = app
        .seed_event(
            "Alpha",
            "alpha",
            &[
                photo("r1.png", RED, RED),
                photo("r2.png", RED, RED),
                photo("rg.png", RED, GREEN),
                photo("g1.png", GREEN, GREEN),
                photo("k.png", BLACK, BLACK),
            ],
        )
        .await;
    let b = app
        .seed_event("Beta", "beta", &[photo("b1.png", BLUE, BLUE)])
        .await;
    Fx { app, a, b }
}

impl Fx {
    /// Photo id of `rel` in event `ev`.
    fn id(&self, ev: &EventRow, rel: &str) -> i64 {
        self.app
            .state
            .store
            .list_photos(ev.id, 0, 1000)
            .unwrap()
            .into_iter()
            .find(|p| p.rel_path == rel)
            .unwrap_or_else(|| panic!("no photo {rel}"))
            .id
    }

    fn ids(&self, ev: &EventRow, rels: &[&str]) -> HashSet<i64> {
        rels.iter().map(|r| self.id(ev, r)).collect()
    }

    fn update(&self, ev: &EventRow, u: EventUpdate) {
        self.app.state.store.update_event(ev.id, u).unwrap();
    }

    async fn cookie(&self, ev: &EventRow, name: &str) -> String {
        self.app.guest_cookie(&ev.slug, name).await
    }

    fn log(&self, ev: &EventRow) -> Vec<pf_store::LogRow> {
        self.app
            .state
            .store
            .query_log(&LogFilter {
                event_id: Some(ev.id),
                ..Default::default()
            })
            .unwrap()
    }
}

fn build(method: &str, uri: &str, cookie: Option<&str>) -> axum::http::request::Builder {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    req
}

async fn get(router: &Router, uri: &str, cookie: Option<&str>) -> Response {
    call(
        router,
        build("GET", uri, cookie).body(Body::empty()).unwrap(),
    )
    .await
}

async fn post_json(router: &Router, uri: &str, cookie: Option<&str>, body: Value) -> Response {
    let req = build("POST", uri, cookie)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    call(router, req).await
}

async fn enter(router: &Router, slug: &str, name: &str, password: &str) -> Response {
    post_json(
        router,
        &format!("/e/{slug}/api/enter"),
        None,
        json!({"name": name, "password": password}),
    )
    .await
}

/// `pf_guest=<value>` from the response's Set-Cookie.
fn set_cookie(resp: &Response) -> String {
    resp.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

async fn error_code(resp: Response) -> String {
    body_json(resp).await["error"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn png(left: [u8; 3], right: [u8; 3]) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selfie.png");
    pf_core::testing::write_color_png(&path, 300, 200, left, right);
    std::fs::read(path).unwrap()
}

const BOUNDARY: &str = "pf-test-boundary";

fn multipart(bytes: &[u8]) -> Body {
    let mut body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"selfie\"; filename=\"selfie.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    Body::from(body)
}

async fn upload(router: &Router, slug: &str, cookie: &str, bytes: &[u8]) -> Response {
    let req = build("POST", &format!("/e/{slug}/api/selfie"), Some(cookie))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(multipart(bytes))
        .unwrap();
    call(router, req).await
}

async fn status(router: &Router, slug: &str, cookie: &str, ticket: &str) -> SelfieStatus {
    let resp = get(
        router,
        &format!("/e/{slug}/api/selfie/{ticket}"),
        Some(cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    serde_json::from_value(body_json(resp).await).unwrap()
}

/// Polls until the job reaches `Done` or `Failed`.
async fn wait_final(router: &Router, slug: &str, cookie: &str, ticket: &str) -> SelfieStatus {
    let start = Instant::now();
    loop {
        let s = status(router, slug, cookie, ticket).await;
        if matches!(s, SelfieStatus::Done { .. } | SelfieStatus::Failed { .. }) {
            return s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "selfie stuck: {s:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn upload_bytes(app: &TestApp, cookie: &str, bytes: &[u8]) -> SelfieStatus {
    let resp = upload(&app.local, "alpha", cookie, bytes).await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let ticket: SelfieTicket = serde_json::from_value(body_json(resp).await).unwrap();
    wait_final(&app.local, "alpha", cookie, &ticket.ticket).await
}

/// Uploads a `left|right` selfie to event alpha and waits for the result.
async fn selfie(app: &TestApp, cookie: &str, left: [u8; 3], right: [u8; 3]) -> SelfieStatus {
    upload_bytes(app, cookie, &png(left, right)).await
}

async fn page(app: &TestApp, cookie: &str, query: &str) -> PhotoPage {
    let resp = get(
        &app.local,
        &format!("/e/alpha/api/photos?{query}"),
        Some(cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK, "photos?{query}");
    serde_json::from_value(body_json(resp).await).unwrap()
}

async fn mine(app: &TestApp, cookie: &str, adjust: i32) -> HashSet<i64> {
    page(
        app,
        cookie,
        &format!("scope=mine&adjust={adjust}&limit=200"),
    )
    .await
    .items
    .iter()
    .map(|p| p.id)
    .collect()
}

async fn post_zip(router: &Router, slug: &str, cookie: Option<&str>, ids: &str) -> Response {
    let req = build("POST", &format!("/e/{slug}/api/zip"), cookie)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!("ids={}", ids.replace(',', "%2C"))))
        .unwrap();
    call(router, req).await
}

/// `(name, bytes)` of every entry, in archive order.
fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
    (0..archive.len())
        .map(|i| {
            let mut f = archive.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (name, data)
        })
        .collect()
}

fn names(entries: &[(String, Vec<u8>)]) -> Vec<&str> {
    entries.iter().map(|(n, _)| n.as_str()).collect()
}

fn ids_csv(ids: &[i64]) -> String {
    ids.iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

// ------------------------------------------------------------------ event, cover

#[tokio::test]
async fn event_info_public_and_unknown_slug_404() {
    let fx = fixture().await;
    let resp = get(&fx.app.local, "/e/alpha/api/event", None).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let ev: EventPublic = serde_json::from_value(body_json(resp).await).unwrap();
    assert_eq!(ev.slug, "alpha");
    assert_eq!(ev.name, "Alpha");
    assert_eq!(ev.status, EventStatus::Open);
    assert!(!ev.has_cover);
    assert_eq!(ev.entry_fields, Default::default());
    assert_eq!(ev.theme, pf_core::api::Theme::Ledger);
    fx.update(
        &fx.a,
        EventUpdate {
            theme: Some(pf_core::api::Theme::Limon),
            ..Default::default()
        },
    );
    let updated = body_json(get(&fx.app.public, "/e/alpha/api/event", None).await).await;
    assert_eq!(updated["theme"], "limon");
    assert!(ev.allow_all_photos);
    assert_eq!(ev.download_mode, DownloadMode::Originals);
    assert_eq!(ev.session, None);

    let resp = get(&fx.app.public, "/e/nope/api/event", None).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(resp).await, "not_found");
}

#[tokio::test]
async fn event_info_reports_session_and_has_selfie() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let v = body_json(get(&fx.app.local, "/e/alpha/api/event", Some(&cookie)).await).await;
    assert_eq!(v["session"], json!({"name": "Asha", "has_selfie": false}));

    assert!(matches!(
        selfie(&fx.app, &cookie, RED, RED).await,
        SelfieStatus::Done { .. }
    ));
    let v = body_json(get(&fx.app.local, "/e/alpha/api/event", Some(&cookie)).await).await;
    assert_eq!(v["session"], json!({"name": "Asha", "has_selfie": true}));

    // A's cookie means nothing to B.
    let v = body_json(get(&fx.app.local, "/e/beta/api/event", Some(&cookie)).await).await;
    assert_eq!(v["session"], Value::Null);
}

#[tokio::test]
async fn cover_is_public_only_when_set() {
    let fx = fixture().await;
    let resp = get(&fx.app.public, "/e/alpha/api/cover", None).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let r1 = fx.id(&fx.a, "r1.png");
    fx.update(
        &fx.a,
        EventUpdate {
            cover_photo_id: Some(Some(r1)),
            ..Default::default()
        },
    );
    let resp = get(&fx.app.public, "/e/alpha/api/cover", None).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "public, max-age=300");
    // The full-width landing cover is the 1920 px preview, never the grid thumbnail.
    let (thumb, preview) = pf_indexer::cache_paths(&fx.app.state.cache_dir(), fx.a.id, r1);
    let body = body_bytes(resp).await;
    assert_eq!(body, std::fs::read(preview).unwrap());
    assert_ne!(body, std::fs::read(thumb).unwrap());
    let ev = body_json(get(&fx.app.public, "/e/alpha/api/event", None).await).await;
    assert_eq!(ev["has_cover"], true);

    // A cover id from another event is never served.
    let b1 = fx.id(&fx.b, "b1.png");
    fx.update(
        &fx.a,
        EventUpdate {
            cover_photo_id: Some(Some(b1)),
            ..Default::default()
        },
    );
    let resp = get(&fx.app.public, "/e/alpha/api/cover", None).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

// ------------------------------------------------------------------ enter

#[tokio::test]
async fn enter_sets_scoped_cookie_and_logs() {
    let fx = fixture().await;
    let resp = enter(&fx.app.local, "alpha", "  Asha  ", "alpha").await;
    assert_eq!(resp.status(), StatusCode::OK);
    let raw = resp.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_string();
    for part in ["pf_guest=", "Path=/e/alpha", "HttpOnly", "SameSite=Lax"] {
        assert!(raw.contains(part), "{raw} lacks {part}");
    }
    let cookie = set_cookie(&resp);
    assert_eq!(
        body_json(resp).await,
        json!({"name": "Asha", "has_selfie": false})
    );
    // The cookie is a working session.
    let resp = get(
        &fx.app.local,
        "/e/alpha/api/photos?scope=all",
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);

    let log = fx.log(&fx.a);
    let entry = log
        .iter()
        .find(|l| l.kind == LogKind::Enter)
        .expect("enter");
    assert_eq!(entry.guest_name.as_deref(), Some("Asha"));
    assert_eq!(entry.detail, json!({}));
}

#[tokio::test]
async fn passwordless_entry_keeps_the_slug_and_name_requirement() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            password_hash: Some(crate::auth::PASSWORDLESS.into()),
            ..Default::default()
        },
    );
    let event = body_json(get(&fx.app.public, "/e/alpha/api/event", None).await).await;
    assert_eq!(event["passwordless"], true);
    assert_eq!(
        error_code(enter(&fx.app.public, "alpha", "", "").await).await,
        "name_required"
    );
    assert_eq!(
        enter(&fx.app.public, "alpha", "Mia", "").await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn enter_wrong_password_401_and_logged() {
    let fx = fixture().await;
    let resp = enter(&fx.app.local, "alpha", "Mallory", "nope").await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(resp.headers().get(header::SET_COOKIE).is_none());
    assert_eq!(error_code(resp).await, "wrong_password");
    let log = fx.log(&fx.a);
    let entry = log
        .iter()
        .find(|l| l.kind == LogKind::EnterFailed)
        .expect("enter_failed");
    assert_eq!(entry.detail, json!({"name": "Mallory"}));
    assert_eq!(entry.guest_id, None);
}

#[tokio::test]
async fn enter_asks_for_what_the_event_requires() {
    let fx = fixture().await;
    let resp = enter(&fx.app.local, "alpha", "   ", "alpha").await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(resp).await, "name_required");

    let long = "x".repeat(81);
    let resp = enter(&fx.app.local, "alpha", &long, "alpha").await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    fx.update(
        &fx.a,
        EventUpdate {
            entry_fields: Some(pf_core::api::EntryFields {
                phone: pf_core::api::FieldRule::Required,
                email: pf_core::api::FieldRule::Optional,
            }),
            ..Default::default()
        },
    );
    let resp = enter(&fx.app.local, "alpha", "Asha", "alpha").await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(resp).await, "phone_required");
    let resp = post_json(
        &fx.app.local,
        "/e/alpha/api/enter",
        None,
        json!({"name": "Asha", "phone": "  ", "password": "alpha"}),
    )
    .await;
    assert_eq!(error_code(resp).await, "phone_required");

    let resp = post_json(
        &fx.app.local,
        "/e/alpha/api/enter",
        None,
        json!({"name": "Asha", "phone": "1".repeat(121), "password": "alpha"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let resp = post_json(
        &fx.app.local,
        "/e/alpha/api/enter",
        None,
        json!({"name": "Asha", "phone": " +91 98765 43210 ", "email": "asha@example.com", "password": "alpha"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let guests = fx.app.state.store.list_guests(Some(fx.a.id)).unwrap();
    assert_eq!(guests.len(), 1);
    let contact = &guests[0].guest.contact;
    assert_eq!(contact.phone.as_deref(), Some("+91 98765 43210"));
    assert_eq!(contact.email.as_deref(), Some("asha@example.com"));
}

#[tokio::test]
async fn enter_refused_when_locked_but_old_session_works() {
    let fx = fixture().await;
    let cookie = set_cookie(&enter(&fx.app.local, "alpha", "Asha", "alpha").await);
    fx.update(
        &fx.a,
        EventUpdate {
            status: Some(EventStatus::Locked),
            ..Default::default()
        },
    );
    let resp = enter(&fx.app.local, "alpha", "Ravi", "alpha").await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(resp).await, "event_locked");
    let resp = get(
        &fx.app.local,
        "/e/alpha/api/photos?scope=all",
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn closed_event_refuses_everything() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r1 = fx.id(&fx.a, "r1.png");
    fx.update(
        &fx.a,
        EventUpdate {
            status: Some(EventStatus::Closed),
            cover_photo_id: Some(Some(r1)),
            ..Default::default()
        },
    );
    let resp = enter(&fx.app.local, "alpha", "Ravi", "alpha").await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(resp).await, "event_closed");

    for uri in [
        "/e/alpha/api/photos?scope=all".to_string(),
        "/e/alpha/api/photo-ids?scope=all".to_string(),
        format!("/e/alpha/api/photos/{r1}/thumb"),
        format!("/e/alpha/api/photos/{r1}/preview"),
        format!("/e/alpha/api/photos/{r1}/download"),
    ] {
        let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(error_code(resp).await, "event_closed", "{uri}");
    }
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &r1.to_string()).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let resp = upload(&fx.app.local, "alpha", &cookie, &png(RED, RED)).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // The landing page still learns the event is closed; the cover is not served.
    let v = body_json(get(&fx.app.local, "/e/alpha/api/event", Some(&cookie)).await).await;
    assert_eq!(v["status"], "closed");
    assert_eq!(v["session"], Value::Null);
    assert_eq!(v["has_cover"], false);
    let resp = get(&fx.app.local, "/e/alpha/api/cover", None).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

async fn enter_from(router: &Router, slug: &str, ip: &str, password: &str, n: usize) -> Response {
    let req = Request::post(format!("/e/{slug}/api/enter"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", ip)
        .body(Body::from(
            json!({"name": format!("Guest {n}"), "password": password}).to_string(),
        ))
        .unwrap();
    call(router, req).await
}

#[tokio::test]
async fn sixty_failures_then_rate_limited() {
    let fx = fixture().await;
    for n in 0..60 {
        let resp = enter_from(&fx.app.public, "alpha", "203.0.113.7", "wrong", n).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "attempt {n}");
    }
    let resp = enter_from(&fx.app.public, "alpha", "203.0.113.7", "wrong", 60).await;
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    let v = body_json(resp).await;
    assert_eq!(v["error"], "rate_limited");
    assert!(v["retry_after_secs"].as_u64().unwrap() > 0);
    let message = v["message"].as_str().unwrap();
    assert!(
        message.starts_with("Too many tries from this network — please wait ")
            && message.ends_with(" minutes."),
        "{message}"
    );
    let resp = enter_from(&fx.app.public, "alpha", "203.0.113.7", "alpha", 21).await;
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);

    // The limit is per (IP, event).
    let resp = enter_from(&fx.app.public, "alpha", "203.0.113.8", "alpha", 22).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = enter_from(&fx.app.public, "beta", "203.0.113.7", "beta", 23).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn ipv6_password_limit_covers_the_whole_64() {
    let fx = fixture().await;
    for n in 0..60 {
        // A fresh address in the same /64 for every guess.
        let ip = format!("2001:db8:5:6::{:x}", n + 1);
        let resp = enter_from(&fx.app.public, "alpha", &ip, "wrong", n).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "attempt {n}");
    }
    let resp = enter_from(&fx.app.public, "alpha", "2001:db8:5:6::ffff", "wrong", 60).await;
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    // The neighbouring /64 is someone else.
    let resp = enter_from(&fx.app.public, "alpha", "2001:db8:5:7::1", "alpha", 61).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn fifty_guests_from_one_ip_all_enter() {
    let fx = fixture().await;
    for n in 0..50 {
        let resp = enter_from(&fx.app.public, "alpha", "198.51.100.20", "alpha", n).await;
        assert_eq!(resp.status(), StatusCode::OK, "guest {n}");
    }
    assert_eq!(
        fx.app.state.store.list_guests(Some(fx.a.id)).unwrap().len(),
        50
    );
}

#[tokio::test]
async fn password_and_cookie_of_a_do_not_open_b() {
    let fx = fixture().await;
    let resp = enter(&fx.app.local, "beta", "Asha", "alpha").await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(resp).await, "wrong_password");

    let cookie = set_cookie(&enter(&fx.app.local, "alpha", "Asha", "alpha").await);
    let b1 = fx.id(&fx.b, "b1.png");
    for uri in [
        "/e/beta/api/photos?scope=all".to_string(),
        "/e/beta/api/photo-ids?scope=all".to_string(),
        format!("/e/beta/api/photos/{b1}/thumb"),
        format!("/e/beta/api/photos/{b1}/download"),
    ] {
        let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
    // And B's photo through A's URL is not found.
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{b1}/thumb"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

// ------------------------------------------------------------------ selfie

#[tokio::test]
async fn selfie_finds_matching_photos() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    assert_eq!(
        selfie(&fx.app, &cookie, RED, RED).await,
        SelfieStatus::Done { match_count: 3 }
    );
    let p = page(&fx.app, &cookie, "scope=mine").await;
    let ids: HashSet<i64> = p.items.iter().map(|i| i.id).collect();
    assert_eq!(ids, fx.ids(&fx.a, &["r1.png", "r2.png", "rg.png"]));
    assert_eq!(p.total, 3);
    assert_eq!(p.next_offset, None);
    for item in &p.items {
        assert_eq!(item.score, Some(1.0));
        assert_eq!((item.width, item.height), (300, 200));
    }
    let log = fx.log(&fx.a);
    let search = log.iter().find(|l| l.kind == LogKind::Search).unwrap();
    assert_eq!(search.detail, json!({"matches": 3}));

    let resp = get(
        &fx.app.local,
        "/e/alpha/api/selfie/00000000000000000000000000000000",
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn selfie_with_two_faces_uses_largest() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    assert_eq!(
        selfie(&fx.app, &cookie, GREEN, RED).await,
        SelfieStatus::Done { match_count: 2 }
    );
    assert_eq!(
        mine(&fx.app, &cookie, 0).await,
        fx.ids(&fx.a, &["g1.png", "rg.png"])
    );
}

#[tokio::test]
async fn selfie_no_face_and_bad_image() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    assert_eq!(
        selfie(&fx.app, &cookie, BLACK, BLACK).await,
        SelfieStatus::Failed {
            reason: SelfieFailure::NoFace
        }
    );
    assert_eq!(
        upload_bytes(&fx.app, &cookie, b"not an image").await,
        SelfieStatus::Failed {
            reason: SelfieFailure::BadImage
        }
    );
    let resp = get(
        &fx.app.local,
        "/e/alpha/api/photos?scope=mine",
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn selfie_too_large_is_rejected() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let big = vec![0u8; 11 * 1024 * 1024];
    let resp = upload(&fx.app.local, "alpha", &cookie, &big).await;
    assert!(resp.status().is_client_error(), "{}", resp.status());
    assert_eq!(fx.app.state.selfie_jobs.pending(), 0);
    assert_eq!(fx.app.state.gate.pending(), 0);

    // A request without the `selfie` field is refused too.
    let req = build("POST", "/e/alpha/api/selfie", Some(&cookie))
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(format!("--{BOUNDARY}--\r\n")))
        .unwrap();
    let resp = call(&fx.app.local, req).await;
    assert!(resp.status().is_client_error(), "{}", resp.status());
    assert_eq!(fx.app.state.selfie_jobs.pending(), 0);
}

#[tokio::test]
async fn selfie_before_models_ready_is_503() {
    let mut fx = fixture().await;
    fx.app.state.analyzer = Default::default();
    fx.app.rebuild_routers();
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = upload(&fx.app.local, "alpha", &cookie, &png(RED, RED)).await;
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(error_code(resp).await, "models_not_ready");
    assert_eq!(fx.app.state.gate.pending(), 0);
}

#[tokio::test]
async fn selfie_before_models_ready_does_not_use_up_the_limit() {
    let mut fx = fixture().await;
    fx.app.state.analyzer = Default::default();
    fx.app.rebuild_routers();
    let cookie = fx.cookie(&fx.a, "Asha").await;
    for n in 0..8 {
        let resp = upload(&fx.app.local, "alpha", &cookie, &png(RED, RED)).await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE, "try {n}");
    }
}

/// A revoke while the selfie job waits in the queue: the job must not bring the guest's
/// embedding (or allowed photos) back after the revoke forgot them.
#[tokio::test]
async fn queued_selfie_does_not_outlive_a_revoke() {
    let fx = fixture().await;
    let _cookie = fx.cookie(&fx.a, "Asha").await;
    let store = &fx.app.state.store;
    let guest = store.list_guests(Some(fx.a.id)).unwrap()[0].guest.id;
    store.revoke_guest(guest, crate::error::now()).unwrap();
    fx.app.state.guest_mem.forget(guest);

    let client = ClientInfo {
        ip: "203.0.113.1".into(),
        country: None,
        user_agent: String::new(),
        device: String::new(),
        https: false,
    };
    let status = super::selfie::run_job(&fx.app.state, &fx.a, guest, &client, png(RED, RED));
    assert!(matches!(status, SelfieStatus::Failed { .. }), "{status:?}");
    assert!(fx.app.state.guest_mem.selfie(guest).is_none());
    assert!(
        !fx.app
            .state
            .guest_mem
            .allowed(guest, fx.id(&fx.a, "r1.png"))
    );
}

fn files_under(dir: &std::path::Path, out: &mut HashSet<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, out);
        } else if !path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("photofinder.db")
        {
            out.insert(path);
        }
    }
}

#[tokio::test]
async fn selfie_never_written_to_disk() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let data = fx.app.state.cfg.data_dir.clone();
    let mut before = HashSet::new();
    files_under(&data, &mut before);
    assert!(!before.is_empty(), "the cache holds the seeded thumbnails");
    assert!(matches!(
        selfie(&fx.app, &cookie, RED, RED).await,
        SelfieStatus::Done { .. }
    ));
    let mut after = HashSet::new();
    files_under(&data, &mut after);
    assert_eq!(before, after);
}

/// Blocks every `analyze` call until opened.
struct GatedAnalyzer {
    open: Arc<(Mutex<bool>, Condvar)>,
}

impl FaceAnalyzer for GatedAnalyzer {
    fn analyze(
        &self,
        img: &pf_imaging::RgbImage,
        opts: &AnalyzeOpts,
    ) -> pf_core::Result<Vec<AnalyzedFace>> {
        let (lock, cv) = &*self.open;
        let mut open = lock.lock().unwrap();
        while !*open {
            open = cv.wait(open).unwrap();
        }
        FakeAnalyzer.analyze(img, opts)
    }
}

#[tokio::test]
async fn selfie_queue_reports_position() {
    let mut fx = fixture().await;
    let open = Arc::new((Mutex::new(false), Condvar::new()));
    let slot: pf_core::AnalyzerSlot = Default::default();
    slot.set(Arc::new(GatedAnalyzer { open: open.clone() }));
    fx.app.state.analyzer = slot;
    fx.app.state.selfie_jobs = JobQueue::new(1, 256);
    fx.app.rebuild_routers();
    let cookie = fx.cookie(&fx.a, "Asha").await;

    let mut tickets = Vec::new();
    for _ in 0..3 {
        let resp = upload(&fx.app.local, "alpha", &cookie, &png(RED, RED)).await;
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
        let t: SelfieTicket = serde_json::from_value(body_json(resp).await).unwrap();
        tickets.push(t.ticket);
    }
    assert_eq!(
        fx.app.state.gate.pending(),
        3,
        "queued selfies pre-empt indexing"
    );
    assert_eq!(
        status(&fx.app.local, "alpha", &cookie, &tickets[0]).await,
        SelfieStatus::Processing
    );
    assert_eq!(
        status(&fx.app.local, "alpha", &cookie, &tickets[1]).await,
        SelfieStatus::Queued { position: 1 }
    );
    assert_eq!(
        status(&fx.app.local, "alpha", &cookie, &tickets[2]).await,
        SelfieStatus::Queued { position: 2 }
    );

    *open.0.lock().unwrap() = true;
    open.1.notify_all();
    for t in &tickets {
        assert_eq!(
            wait_final(&fx.app.local, "alpha", &cookie, t).await,
            SelfieStatus::Done { match_count: 3 }
        );
    }
    let start = Instant::now();
    while fx.app.state.gate.pending() != 0 {
        assert!(start.elapsed() < Duration::from_secs(5), "guards released");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn selfie_limited_per_session() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let bytes = png(RED, RED);
    for n in 0..6 {
        let resp = upload(&fx.app.local, "alpha", &cookie, &bytes).await;
        assert_eq!(resp.status(), StatusCode::ACCEPTED, "upload {n}");
    }
    let resp = upload(&fx.app.local, "alpha", &cookie, &bytes).await;
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    let v = body_json(resp).await;
    assert_eq!(v["error"], "rate_limited");
    assert!(v["retry_after_secs"].as_u64().unwrap() > 0);

    // Another guest on the same address is not affected.
    let other = fx.cookie(&fx.a, "Ravi").await;
    let resp = upload(&fx.app.local, "alpha", &other, &bytes).await;
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
}

#[tokio::test]
async fn retake_replaces_previous_selfie() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    selfie(&fx.app, &cookie, RED, RED).await;
    assert_eq!(
        mine(&fx.app, &cookie, 0).await,
        fx.ids(&fx.a, &["r1.png", "r2.png", "rg.png"])
    );
    selfie(&fx.app, &cookie, GREEN, GREEN).await;
    assert_eq!(
        mine(&fx.app, &cookie, 0).await,
        fx.ids(&fx.a, &["g1.png", "rg.png"])
    );
}

// ------------------------------------------------------------------ photos

#[tokio::test]
async fn mine_without_selfie_is_409() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    for uri in [
        "/e/alpha/api/photos?scope=mine",
        "/e/alpha/api/photo-ids?scope=mine",
    ] {
        let resp = get(&fx.app.local, uri, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::CONFLICT, "{uri}");
        assert_eq!(error_code(resp).await, "no_selfie");
    }
}

#[tokio::test]
async fn all_orders_by_rel_path_and_pages() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let p = page(&fx.app, &cookie, "scope=all&offset=0&limit=2").await;
    let ids: Vec<i64> = p.items.iter().map(|i| i.id).collect();
    assert_eq!(ids, vec![fx.id(&fx.a, "g1.png"), fx.id(&fx.a, "k.png")]);
    assert_eq!(p.total, 5);
    assert_eq!(p.next_offset, Some(2));
    assert!(p.items.iter().all(|i| i.score.is_none()));

    let p = page(&fx.app, &cookie, "scope=all&offset=4&limit=2").await;
    let ids: Vec<i64> = p.items.iter().map(|i| i.id).collect();
    assert_eq!(ids, vec![fx.id(&fx.a, "rg.png")]);
    assert_eq!(p.next_offset, None);

    // Default page size, and limit 0 still returns something.
    let p = page(&fx.app, &cookie, "scope=all").await;
    assert_eq!(p.items.len(), 5);
    let p = page(&fx.app, &cookie, "scope=all&limit=0").await;
    assert_eq!(p.items.len(), 1);
}

#[tokio::test]
async fn adjust_is_clamped() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    selfie(&fx.app, &cookie, RED, RED).await;
    let reds = fx.ids(&fx.a, &["r1.png", "r2.png", "rg.png"]);

    // Fake scores are 1.0 for the same colour. At 1.08 even +2 (1.02) finds nothing,
    // while an unclamped +3 (0.99) would.
    fx.update(
        &fx.a,
        EventUpdate {
            match_threshold: Some(1.08),
            ..Default::default()
        },
    );
    assert!(mine(&fx.app, &cookie, 2).await.is_empty());
    assert_eq!(
        mine(&fx.app, &cookie, 9).await,
        mine(&fx.app, &cookie, 2).await
    );

    // At 0.93, -2 (0.99) still finds the reds, while an unclamped -3 (1.02) would not.
    fx.update(
        &fx.a,
        EventUpdate {
            match_threshold: Some(0.93),
            ..Default::default()
        },
    );
    assert_eq!(mine(&fx.app, &cookie, -2).await, reds);
    assert_eq!(mine(&fx.app, &cookie, -9).await, reds);
}

#[tokio::test]
async fn photo_ids_match_photos_order() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    selfie(&fx.app, &cookie, GREEN, RED).await;
    for scope in ["mine", "all"] {
        let p = page(
            &fx.app,
            &cookie,
            &format!("scope={scope}&adjust=1&limit=200"),
        )
        .await;
        let resp = get(
            &fx.app.local,
            &format!("/e/alpha/api/photo-ids?scope={scope}&adjust=1"),
            Some(&cookie),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let ids: PhotoIds = serde_json::from_value(body_json(resp).await).unwrap();
        let expected: Vec<i64> = p.items.iter().map(|i| i.id).collect();
        assert_eq!(ids.ids, expected, "{scope}");
        assert!(!expected.is_empty());
    }
}

#[tokio::test]
async fn all_photos_off_returns_403_for_scope_all() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            allow_all_photos: Some(false),
            ..Default::default()
        },
    );
    let cookie = fx.cookie(&fx.a, "Asha").await;
    for uri in [
        "/e/alpha/api/photos?scope=all",
        "/e/alpha/api/photo-ids?scope=all",
    ] {
        let resp = get(&fx.app.local, uri, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(error_code(resp).await, "all_photos_disabled");
    }
}

#[tokio::test]
async fn all_photos_off_blocks_non_matching_ids() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            allow_all_photos: Some(false),
            ..Default::default()
        },
    );
    let (r1, g1) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "g1.png"));

    // Without a selfie nothing opens.
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{r1}/thumb"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    selfie(&fx.app, &cookie, RED, RED).await;
    for kind in ["thumb", "preview", "download"] {
        let resp = get(
            &fx.app.local,
            &format!("/e/alpha/api/photos/{r1}/{kind}"),
            Some(&cookie),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK, "{kind} r1");
        let resp = get(
            &fx.app.local,
            &format!("/e/alpha/api/photos/{g1}/{kind}"),
            Some(&cookie),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{kind} g1");
        assert_eq!(error_code(resp).await, "not_found");
    }
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&[r1, g1])).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(names(&unzip(&body_bytes(resp).await)), vec!["r1.png"]);

    // The set follows the loosest reachable threshold, recomputed on /photos.
    fx.update(
        &fx.a,
        EventUpdate {
            match_threshold: Some(1.08),
            ..Default::default()
        },
    );
    assert!(mine(&fx.app, &cookie, 0).await.is_empty());
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{r1}/thumb"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

// ------------------------------------------------------------------ images, downloads

#[tokio::test]
async fn images_require_session() {
    let fx = fixture().await;
    let r1 = fx.id(&fx.a, "r1.png");
    for kind in ["thumb", "preview", "download"] {
        let resp = get(
            &fx.app.public,
            &format!("/e/alpha/api/photos/{r1}/{kind}"),
            None,
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{kind}");
        assert_eq!(error_code(resp).await, "unauthorized");
    }
    let resp = post_zip(&fx.app.public, "alpha", None, &r1.to_string()).await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    for uri in [
        "/e/alpha/api/photos?scope=all",
        "/e/alpha/api/photo-ids?scope=all",
        "/e/alpha/api/selfie/abc",
    ] {
        let resp = get(&fx.app.public, uri, None).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
    let resp = post_json(
        &fx.app.public,
        "/e/alpha/api/heartbeat",
        None,
        json!({"page": "mine"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn images_have_immutable_private_cache_headers() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r1 = fx.id(&fx.a, "r1.png");
    let (thumb, preview) = pf_indexer::cache_paths(&fx.app.state.cache_dir(), fx.a.id, r1);
    for (kind, file) in [("thumb", thumb), ("preview", preview)] {
        let resp = get(
            &fx.app.local,
            &format!("/e/alpha/api/photos/{r1}/{kind}"),
            Some(&cookie),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK, "{kind}");
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(resp.headers()[header::CACHE_CONTROL], IMMUTABLE);
        assert_eq!(body_bytes(resp).await, std::fs::read(file).unwrap());
    }
    let resp = get(
        &fx.app.local,
        "/e/alpha/api/photos/999999/thumb",
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn download_modes() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r1 = fx.id(&fx.a, "r1.png");
    let uri = format!("/e/alpha/api/photos/{r1}/download");

    let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/png");
    let cd = resp.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap();
    assert_eq!(cd, "attachment; filename=\"r1.png\"");
    let original = std::fs::read(fx.app.photo_dir("alpha").join("r1.png")).unwrap();
    assert_eq!(body_bytes(resp).await, original);

    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::Previews),
            ..Default::default()
        },
    );
    let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
    let cd = resp.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap();
    assert_eq!(cd, "attachment; filename=\"r1.jpg\"");
    let bytes = body_bytes(resp).await;
    let img = pf_imaging::decode_oriented(&bytes, u64::MAX).unwrap();
    assert!(img.width().max(img.height()) <= pf_core::config::PREVIEW_LONG_EDGE);

    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::None),
            ..Default::default()
        },
    );
    let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(resp).await, "downloads_disabled");
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &r1.to_string()).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(resp).await, "downloads_disabled");
}

#[tokio::test]
async fn download_of_a_missing_original_is_file_missing() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r2 = fx.id(&fx.a, "r2.png");
    std::fs::remove_file(fx.app.photo_dir("alpha").join("r2.png")).unwrap();
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{r2}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(resp).await, "file_missing");
}

#[tokio::test]
async fn download_refuses_paths_outside_the_folder() {
    let fx = fixture().await;
    // A file next to the photo folder, reachable only through `..`.
    let outside = fx
        .app
        .photo_dir("alpha")
        .parent()
        .unwrap()
        .join("secret.png");
    pf_core::testing::write_color_png(&outside, 30, 20, RED, RED);
    let (id, _) = fx
        .app
        .state
        .store
        .insert_photo(
            NewPhoto {
                event_id: fx.a.id,
                rel_path: "../secret.png".into(),
                file_size: 1,
                mtime_ms: 1,
                width: 30,
                height: 20,
                indexed_at: 1,
                converted: false,
                analysis: None,
            },
            &[],
        )
        .unwrap();
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &id.to_string()).await;
    let entries = unzip(&body_bytes(resp).await);
    assert!(
        entries.iter().all(|(n, _)| n != "../secret.png"),
        "{:?}",
        names(&entries)
    );
}

/// A photo row for a file already reachable at `<alpha folder>/<rel_path>`.
fn add_photo(fx: &Fx, rel_path: &str) -> i64 {
    let (id, _) = fx
        .app
        .state
        .store
        .insert_photo(
            NewPhoto {
                event_id: fx.a.id,
                rel_path: rel_path.into(),
                file_size: 1,
                mtime_ms: 1,
                width: 30,
                height: 20,
                indexed_at: 1,
                converted: false,
                analysis: None,
            },
            &[],
        )
        .unwrap();
    id
}

/// A link inside the event folder (a directory symlink, or a junction on Windows) that points
/// outside it does not make the files there downloadable, alone or in a zip.
#[tokio::test]
async fn originals_reached_through_a_link_out_of_the_folder_are_refused() {
    let fx = fixture().await;
    let folder = fx.app.photo_dir("alpha");
    let outside = folder.parent().unwrap().parent().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    pf_core::testing::write_color_png(outside.join("secret.png"), 30, 20, BLUE, BLUE);
    super::original::tests::link_dir(&outside, &folder.join("linked"));
    assert!(folder.join("linked").join("secret.png").is_file());
    #[allow(unused_mut)]
    let mut escaped = vec![("linked/secret.png", add_photo(&fx, "linked/secret.png"))];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.join("secret.png"), folder.join("evil.png")).unwrap();
        escaped.push(("evil.png", add_photo(&fx, "evil.png")));
    }
    let secret = std::fs::read(outside.join("secret.png")).unwrap();
    let cookie = fx.cookie(&fx.a, "Asha").await;

    for &(rel, id) in &escaped {
        let uri = format!("/e/alpha/api/photos/{id}/download");
        let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{rel}");
        assert_eq!(error_code(resp).await, "file_missing", "{rel}");
        let (status, ct, body) = browser_get(&fx.app.local, &uri, Some(&cookie)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{rel}");
        assert!(ct.starts_with("text/html"), "{ct}");
        assert!(body.contains("moved or deleted"), "{body}");
    }

    let r1 = fx.id(&fx.a, "r1.png");
    let mut ids = vec![r1];
    ids.extend(escaped.iter().map(|&(_, id)| id));
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&ids)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), vec!["r1.png", "MISSING.txt"]);
    assert!(entries.iter().all(|(_, bytes)| bytes != &secret));
    let missing = String::from_utf8(entries[1].1.clone()).unwrap();
    for &(rel, _) in &escaped {
        assert!(missing.contains(rel), "{missing}");
    }
}

/// Nested originals, and links that stay inside the event folder, download as before.
#[tokio::test]
async fn nested_originals_and_links_inside_the_folder_still_download() {
    let fx = fixture().await;
    let folder = fx.app.photo_dir("alpha");
    let nested = folder.join("sub dir").join("deeper").join("n.png");
    std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
    pf_core::testing::write_color_png(&nested, 30, 20, GREEN, BLUE);
    super::original::tests::link_dir(&folder.join("sub dir"), &folder.join("alias"));
    let bytes = std::fs::read(&nested).unwrap();
    let rels = ["sub dir/deeper/n.png", "alias/deeper/n.png"];
    let ids: Vec<i64> = rels.iter().map(|rel| add_photo(&fx, rel)).collect();
    let cookie = fx.cookie(&fx.a, "Asha").await;

    for id in &ids {
        let uri = format!("/e/alpha/api/photos/{id}/download");
        let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(
            resp.headers()[header::CONTENT_LENGTH],
            bytes.len().to_string().as_str()
        );
        assert_eq!(
            resp.headers()[header::CONTENT_DISPOSITION],
            "attachment; filename=\"n.png\""
        );
        assert_eq!(body_bytes(resp).await, bytes);
    }

    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&ids)).await;
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), rels);
    assert!(entries.iter().all(|(_, b)| b == &bytes));
}

// ------------------------------------------------------------------ converted (HEIC) photos

/// Seeds a converted photo at `rel` in event alpha; returns its id and its JPEG copy.
fn converted(fx: &Fx, rel: &'static str) -> (i64, Vec<u8>) {
    let id = fx.app.seed_photo(&fx.a, red_photo(rel), true);
    let copy = std::fs::read(pf_indexer::full_copy_path(
        &fx.app.state.cache_dir(),
        fx.a.id,
        id,
    ))
    .unwrap();
    (id, copy)
}

fn red_photo(rel_path: &'static str) -> SeedPhoto {
    SeedPhoto {
        rel_path,
        left: RED,
        right: RED,
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[tokio::test]
async fn converted_photo_downloads_as_jpeg() {
    let fx = fixture().await;
    let (id, copy) = converted(&fx, "sub/IMG_0001.HEIC");
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let uri = format!("/e/alpha/api/photos/{id}/download");
    let resp = get(&fx.app.local, &uri, Some(&cookie)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(
        resp.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"IMG_0001.jpg\""
    );
    assert_eq!(
        resp.headers()[header::CONTENT_LENGTH],
        copy.len().to_string().as_str()
    );
    assert_eq!(body_bytes(resp).await, copy);
    let log = fx.log(&fx.a);
    assert!(
        log.iter()
            .any(|l| l.kind == LogKind::Download && l.detail["photo_id"] == id)
    );
    // The log names the delivered JPEG, not the HEIC source.
    assert!(
        log.iter()
            .any(|l| l.kind == LogKind::Download && l.detail["name"] == "IMG_0001.jpg")
    );
    // A view names the source file.
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/preview"),
        Some(&cookie),
    )
    .await;
    body_bytes(resp).await;
    assert!(
        fx.log(&fx.a)
            .iter()
            .any(|l| l.kind == LogKind::View && l.detail["name"] == "IMG_0001.HEIC")
    );
}

#[tokio::test]
async fn misnamed_heic_never_serves_heic_bytes() {
    let fx = fixture().await;
    let (id, copy) = converted(&fx, "x.jpg");
    let source = std::fs::read(fx.app.photo_dir("alpha").join("x.jpg")).unwrap();
    assert_eq!(source, crate::testing::HEIC_SOURCE);
    let cookie = fx.cookie(&fx.a, "Asha").await;

    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(
        resp.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"x.jpg\""
    );
    let body = body_bytes(resp).await;
    assert!(!contains(&body, crate::testing::HEIC_SOURCE));
    assert_eq!(body, copy);

    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &id.to_string()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = body_bytes(resp).await;
    assert!(!contains(&bytes, crate::testing::HEIC_SOURCE));
    let entries = unzip(&bytes);
    assert_eq!(names(&entries), ["x.jpg"]);
    assert_eq!(entries[0].1, copy);

    // Thumbnails and previews come from the cache, never from the source.
    for route in ["thumb", "preview"] {
        let resp = get(
            &fx.app.local,
            &format!("/e/alpha/api/photos/{id}/{route}"),
            Some(&cookie),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK, "{route}");
        assert!(!contains(
            &body_bytes(resp).await,
            crate::testing::HEIC_SOURCE
        ));
    }
}

#[tokio::test]
async fn zip_names_converted_photos_jpg() {
    let fx = fixture().await;
    let (heic, copy) = converted(&fx, "sub/IMG_0001.HEIC");
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &heic.to_string()).await;
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), ["sub/IMG_0001.jpg"]);
    assert_eq!(entries[0].1, copy);

    // A real `sub/IMG_0001.jpg` next to it gets a unique name.
    let jpg = fx
        .app
        .seed_photo(&fx.a, red_photo("sub/IMG_0001.jpg"), false);
    let resp = post_zip(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &ids_csv(&[heic, jpg]),
    )
    .await;
    let entries = unzip(&body_bytes(resp).await);
    let unique = format!("sub/IMG_0001-{jpg}.jpg");
    assert_eq!(names(&entries), ["sub/IMG_0001.jpg", unique.as_str()]);
    assert_eq!(entries[0].1, copy);
    assert_eq!(
        entries[1].1,
        std::fs::read(fx.app.photo_dir("alpha").join("sub/IMG_0001.jpg")).unwrap()
    );
}

#[tokio::test]
async fn missing_copy_is_file_missing() {
    let fx = fixture().await;
    let (id, _) = converted(&fx, "sub/IMG_0001.HEIC");
    std::fs::remove_file(pf_indexer::full_copy_path(
        &fx.app.state.cache_dir(),
        fx.a.id,
        id,
    ))
    .unwrap();
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(resp).await, "file_missing");

    let r1 = fx.id(&fx.a, "r1.png");
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&[r1, id])).await;
    let bytes = body_bytes(resp).await;
    assert!(!contains(&bytes, crate::testing::HEIC_SOURCE));
    let entries = unzip(&bytes);
    assert_eq!(names(&entries), ["r1.png", "MISSING.txt"]);
    let missing = String::from_utf8(entries[1].1.clone()).unwrap();
    assert!(missing.contains("sub/IMG_0001.HEIC"), "{missing}");
}

#[tokio::test]
async fn previews_mode_is_unchanged_for_converted_photos() {
    let fx = fixture().await;
    let (id, _) = converted(&fx, "sub/IMG_0001.HEIC");
    // Make the copy differ from the preview, so the test sees which one is served.
    let full = pf_indexer::full_copy_path(&fx.app.state.cache_dir(), fx.a.id, id);
    std::fs::write(&full, b"not the preview").unwrap();
    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::Previews),
            ..Default::default()
        },
    );
    let (_, preview) = pf_indexer::cache_paths(&fx.app.state.cache_dir(), fx.a.id, id);
    let preview = std::fs::read(preview).unwrap();
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(
        resp.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"IMG_0001.jpg\""
    );
    assert_eq!(body_bytes(resp).await, preview);
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &id.to_string()).await;
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), ["sub/IMG_0001.jpg"]);
    assert_eq!(entries[0].1, preview);

    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::None),
            ..Default::default()
        },
    );
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

/// A photo indexed as a plain image whose file now holds HEIC (swapped in after indexing, and
/// not yet rescanned) is never served: `file_missing` alone, listed in `MISSING.txt` in a zip.
#[tokio::test]
async fn unconverted_photo_whose_file_is_heic_is_not_served() {
    const HEIC: &[u8] = include_bytes!("../../../pf-imaging/tests/fixtures/plain.heic");
    assert!(pf_imaging::sniff_heic(HEIC));
    let fx = fixture().await;
    let id = fx
        .app
        .seed_photo(&fx.a, red_photo("sub/IMG_0002.jpg"), false);
    std::fs::write(fx.app.photo_dir("alpha").join("sub/IMG_0002.jpg"), HEIC).unwrap();
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(resp).await, "file_missing");

    let r1 = fx.id(&fx.a, "r1.png");
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&[r1, id])).await;
    let bytes = body_bytes(resp).await;
    assert!(!contains(&bytes, &HEIC[..64]));
    let entries = unzip(&bytes);
    assert_eq!(names(&entries), ["r1.png", "MISSING.txt"]);
    let missing = String::from_utf8(entries[1].1.clone()).unwrap();
    assert!(missing.contains("sub/IMG_0002.jpg"), "{missing}");
}

/// The copy is reached only through its numeric path, checked like an original: a `full`
/// folder (or, on Unix, a copy) that links out of the cache is refused.
#[tokio::test]
async fn converted_copy_reached_through_a_link_is_refused() {
    let fx = fixture().await;
    let (id, copy) = converted(&fx, "sub/IMG_0001.HEIC");
    let full = pf_indexer::full_copy_path(&fx.app.state.cache_dir(), fx.a.id, id);
    let full_dir = full.parent().unwrap().to_path_buf();
    let outside = fx.app.dir.path().join("outside-cache");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join(full.file_name().unwrap()), b"secret").unwrap();
    std::fs::remove_dir_all(&full_dir).unwrap();
    super::original::tests::link_dir(&outside, &full_dir);
    assert!(full.is_file());
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = get(
        &fx.app.local,
        &format!("/e/alpha/api/photos/{id}/download"),
        Some(&cookie),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(resp).await, "file_missing");
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &id.to_string()).await;
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), ["MISSING.txt"]);
    assert!(entries.iter().all(|(_, b)| b != b"secret" && b != &copy));
}

// ------------------------------------------------------------------ zip

#[tokio::test]
async fn zip_contains_selected_originals() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let ids = [fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "rg.png")];
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&ids)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "application/zip");
    assert_eq!(
        resp.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"alpha-photos.zip\""
    );
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), vec!["r1.png", "rg.png"]);
    for (name, bytes) in &entries {
        assert_eq!(
            bytes,
            &std::fs::read(fx.app.photo_dir("alpha").join(name)).unwrap()
        );
    }
}

#[tokio::test]
async fn zip_in_previews_mode_holds_jpegs() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::Previews),
            ..Default::default()
        },
    );
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r1 = fx.id(&fx.a, "r1.png");
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &r1.to_string()).await;
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), vec!["r1.jpg"]);
    let (_, preview) = pf_indexer::cache_paths(&fx.app.state.cache_dir(), fx.a.id, r1);
    assert_eq!(entries[0].1, std::fs::read(preview).unwrap());
}

#[tokio::test]
async fn zip_ignores_foreign_and_unknown_ids() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r1 = fx.id(&fx.a, "r1.png");
    let b1 = fx.id(&fx.b, "b1.png");
    let resp = post_zip(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &format!("{r1},{b1},999999,abc,,{r1}"),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(names(&unzip(&body_bytes(resp).await)), vec!["r1.png"]);
}

#[tokio::test]
async fn zip_lists_missing_files() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let ids = [fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "r2.png")];
    std::fs::remove_file(fx.app.photo_dir("alpha").join("r2.png")).unwrap();
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&ids)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let entries = unzip(&body_bytes(resp).await);
    assert_eq!(names(&entries), vec!["r1.png", "MISSING.txt"]);
    let missing = String::from_utf8(entries[1].1.clone()).unwrap();
    assert!(missing.contains("r2.png"), "{missing}");
}

#[tokio::test]
async fn zip_errors_are_html_for_browser_forms() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::None),
            ..Default::default()
        },
    );
    let cookie = fx.cookie(&fx.a, "Asha").await;
    for cookie in [Some(cookie.as_str()), None] {
        let req = build("POST", "/e/alpha/api/zip", cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8")
            .body(Body::from("ids=1"))
            .unwrap();
        let resp = call(&fx.app.local, req).await;
        let expected = if cookie.is_some() {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::UNAUTHORIZED
        };
        assert_eq!(resp.status(), expected);
        let ct = resp.headers()[header::CONTENT_TYPE].to_str().unwrap();
        assert!(ct.starts_with("text/html"), "{ct}");
        let body = String::from_utf8(body_bytes(resp).await.to_vec()).unwrap();
        assert!(body.contains("/e/alpha/"), "{body}");
    }
}

#[tokio::test]
async fn zip_stops_when_client_disconnects() {
    const N: usize = 40;
    const SIZE: u64 = 5 * 1024 * 1024;
    let app = test_app().await;
    let rels: Vec<&'static str> = (0..N)
        .map(|i| &*Box::leak(format!("p{i:02}.png").into_boxed_str()))
        .collect();
    let seeds: Vec<SeedPhoto> = rels
        .iter()
        .map(|&rel_path| SeedPhoto {
            rel_path,
            left: RED,
            right: RED,
        })
        .collect();
    let ev = app.seed_event("Big", "big", &seeds).await;
    for rel in &rels {
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(app.photo_dir("big").join(rel))
            .unwrap();
        f.set_len(SIZE).unwrap();
    }
    let ids = app.state.store.list_photo_ids(ev.id).unwrap();
    let cookie = app.guest_cookie("big", "Asha").await;

    let read_before = super::zip::FILE_BYTES_READ.load(Ordering::SeqCst);
    let resp = post_zip(&app.local, "big", Some(&cookie), &ids_csv(&ids)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let mut body = resp.into_body();
    let first = body.frame().await.unwrap().unwrap();
    assert!(first.data_ref().is_some_and(|d| !d.is_empty()));
    drop(body);

    tokio::time::sleep(Duration::from_millis(200)).await;
    let total = app.state.meter.total();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(app.state.meter.total(), total, "nothing more is sent");
    assert!(total < N as u64 * SIZE / 4, "sent {total} bytes");

    // The producer task notices the closed pipe and ends.
    let start = Instant::now();
    while super::zip::ACTIVE_PRODUCERS.load(Ordering::SeqCst) != 0 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "zip producer still running"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // ... after reading little more than what fits in the pipe (other tests read a few KB).
    let read = super::zip::FILE_BYTES_READ.load(Ordering::SeqCst) - read_before;
    assert!(read < N as u64 * SIZE / 4, "read {read} bytes");
}

/// Streams a zip of `sizes.len()` sparse files of those sizes; returns the byte count, the
/// first 4 KB and the last 4+ KB of the archive.
async fn huge_zip(sizes: &[u64]) -> (u64, Vec<u8>, Vec<u8>) {
    let app = test_app().await;
    let seeds: Vec<SeedPhoto> = (0..sizes.len())
        .map(|i| SeedPhoto {
            rel_path: Box::leak(format!("f{i}.png").into_boxed_str()),
            left: RED,
            right: RED,
        })
        .collect();
    let ev = app.seed_event("Huge", "huge", &seeds).await;
    for (s, &size) in seeds.iter().zip(sizes) {
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(app.photo_dir("huge").join(s.rel_path))
            .unwrap();
        f.set_len(size).unwrap();
    }
    let ids = app.state.store.list_photo_ids(ev.id).unwrap();
    let cookie = app.guest_cookie("huge", "Asha").await;
    let resp = post_zip(&app.local, "huge", Some(&cookie), &ids_csv(&ids)).await;
    assert_eq!(resp.status(), StatusCode::OK);

    let mut body = resp.into_body();
    let mut count: u64 = 0;
    let mut head: Vec<u8> = Vec::new();
    let mut tail: Vec<u8> = Vec::new();
    while let Some(frame) = body.frame().await {
        if let Ok(data) = frame.unwrap().into_data() {
            count += data.len() as u64;
            if head.len() < 4096 {
                head.extend_from_slice(&data[..data.len().min(4096 - head.len())]);
            }
            tail.extend_from_slice(&data);
            if tail.len() > 64 * 1024 {
                tail.drain(..tail.len() - 4096);
            }
        }
    }
    (count, head, tail)
}

/// One central directory entry: name, size, local header offset, zip64 extra present.
type CdEntry = (String, u64, u64, bool);

/// Checks the zip64 end records at the end of `tail` (the last bytes of a `total`-byte
/// archive) and returns the central directory entries.
fn zip64_central_directory(tail: &[u8], total: u64) -> Vec<CdEntry> {
    let n = tail.len();
    let at = |i: usize| total - (n - i) as u64;
    let eocd = n - 22;
    assert_eq!(u32_at(tail, eocd), 0x0605_4b50, "end of central directory");
    assert_eq!(
        u32_at(tail, eocd + 16),
        u32::MAX,
        "offset deferred to zip64"
    );
    let locator = eocd - 20;
    assert_eq!(u32_at(tail, locator), 0x0706_4b50, "zip64 locator");
    let record = locator - 56;
    assert_eq!(u32_at(tail, record), 0x0606_4b50, "zip64 end record");
    assert_eq!(u64_at(tail, locator + 8), at(record));
    let (count, cd_size, cd_offset) = (
        u64_at(tail, record + 32),
        u64_at(tail, record + 40),
        u64_at(tail, record + 48),
    );
    assert_eq!(cd_offset + cd_size, at(record));
    let mut p = n - (total - cd_offset) as usize;
    let mut out = Vec::new();
    for _ in 0..count {
        assert_eq!(u32_at(tail, p), 0x0201_4b50);
        let (nlen, xlen) = (u16_at(tail, p + 28) as usize, u16_at(tail, p + 30) as usize);
        let name = String::from_utf8(tail[p + 46..p + 46 + nlen].to_vec()).unwrap();
        let mut size = u64::from(u32_at(tail, p + 24));
        let mut offset = u64::from(u32_at(tail, p + 42));
        let mut x = p + 46 + nlen;
        if xlen > 0 {
            assert_eq!(u16_at(tail, x), 1, "only zip64 extras");
            x += 4;
            if size == u64::from(u32::MAX) {
                assert_eq!(u64_at(tail, x), u64_at(tail, x + 8));
                size = u64_at(tail, x);
                x += 16;
            }
            if offset == u64::from(u32::MAX) {
                offset = u64_at(tail, x);
            }
        }
        out.push((name, size, offset, xlen > 0));
        p += 46 + nlen + xlen;
    }
    out
}

#[tokio::test]
#[ignore = "writes ~4.5 GB"]
async fn zip64_over_4gb() {
    const SIZE: u64 = 1_100_000_000;
    let (count, head, tail) = huge_zip(&[SIZE; 4]).await;
    assert!(count > 4_400_000_000, "streamed {count} bytes");
    assert!(
        tail.windows(4).any(|w| w == b"PK\x06\x07"),
        "zip64 end-of-central-directory locator"
    );
    // Entries under 4 GiB stay plain; only the archive end needs zip64.
    assert_eq!((u16_at(&head, 4), u16_at(&head, 28)), (20, 0));
    let entries = zip64_central_directory(&tail, count);
    assert_eq!(entries.len(), 4);
    assert!(entries.iter().all(|(_, size, _, _)| *size == SIZE));
}

#[tokio::test]
#[ignore = "writes ~4.4 GB"]
async fn zip64_entry_over_4gb() {
    const SIZE: u64 = 4_400_000_000;
    let (count, head, tail) = huge_zip(&[SIZE]).await;
    // Local header: version 4.5, no data descriptor, sizes 0xFFFFFFFF and a zip64 extra field
    // holding the real sizes.
    assert_eq!(u32_at(&head, 0), 0x0403_4b50);
    assert_eq!((u16_at(&head, 4), u16_at(&head, 28)), (45, 20));
    assert_eq!(u16_at(&head, 6) & 0x0008, 0);
    assert_eq!((u32_at(&head, 18), u32_at(&head, 22)), (u32::MAX, u32::MAX));
    let extra = 30 + "f0.png".len();
    assert_eq!((u16_at(&head, extra), u16_at(&head, extra + 2)), (1, 16));
    assert_eq!(
        (u64_at(&head, extra + 4), u64_at(&head, extra + 12)),
        (SIZE, SIZE)
    );
    let entries = zip64_central_directory(&tail, count);
    assert_eq!(entries, vec![("f0.png".to_string(), SIZE, 0, true)]);
    // The data ends where the central directory starts, and both headers carry the same CRC.
    let cd_len = 46 + "f0.png".len() + 20;
    let cd_start = tail.len() - 22 - 20 - 56 - cd_len;
    assert_eq!(
        count - (tail.len() - cd_start) as u64,
        (extra + 20) as u64 + SIZE
    );
    assert_eq!(u32_at(&tail, cd_start + 16), u32_at(&head, 14));
}

// ------------------------------------------------------------------ heartbeat, log

#[tokio::test]
async fn heartbeat_reports_expired_selfie_without_changing_exclusion_revision() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let guest = fx.app.state.store.list_guests(Some(fx.a.id)).unwrap()[0]
        .guest
        .id;
    let beat = || {
        let req = build("POST", "/e/alpha/api/heartbeat", Some(&cookie))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"page": "viewer"}).to_string()))
            .unwrap();
        call(&fx.app.public, req)
    };
    selfie(&fx.app, &cookie, RED, RED).await;
    let before = beat().await;
    assert_eq!(before.headers()["x-has-selfie"], "true");
    fx.app
        .state
        .guest_mem
        .expire(Instant::now() + std::time::Duration::from_secs(3601));
    assert!(fx.app.state.guest_mem.selfie(guest).is_none());
    let after = beat().await;
    assert_eq!(after.headers()["x-has-selfie"], "false");
    assert_eq!(
        before.headers()["x-exclusion-rev"],
        after.headers()["x-exclusion-rev"]
    );
}

#[tokio::test]
async fn heartbeat_updates_presence_and_last_seen() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let guest = fx.app.state.store.list_guests(Some(fx.a.id)).unwrap()[0]
        .guest
        .clone();
    fx.app.state.store.touch_guest(guest.id, 1_000).unwrap();

    let req = build("POST", "/e/alpha/api/heartbeat", Some(&cookie))
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", "203.0.113.50")
        .header("cf-ipcountry", "IN")
        .header(
            header::USER_AGENT,
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1",
        )
        .body(Body::from(json!({"page": "viewer"}).to_string()))
        .unwrap();
    let resp = call(&fx.app.public, req).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let live = fx.app.state.presence.active(Instant::now());
    assert_eq!(live.len(), 1);
    let g = &live[0];
    assert_eq!((g.guest_id, g.event_id), (guest.id, fx.a.id));
    assert_eq!(g.event_name, "Alpha");
    assert_eq!(g.name, "Asha");
    assert_eq!(g.page, GuestPage::Viewer);
    assert_eq!(g.country.as_deref(), Some("IN"));
    assert!(g.device.contains("iPhone"), "{}", g.device);
    assert!(g.last_seen > 1_000);
    let last_seen = fx
        .app
        .state
        .store
        .get_guest(guest.id)
        .unwrap()
        .unwrap()
        .last_seen;
    assert!(last_seen > 1_000);
}

#[tokio::test]
async fn views_downloads_and_zips_are_logged() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r1 = fx.id(&fx.a, "r1.png");
    let rg = fx.id(&fx.a, "rg.png");
    for kind in ["thumb", "preview", "download"] {
        let resp = get(
            &fx.app.local,
            &format!("/e/alpha/api/photos/{r1}/{kind}"),
            Some(&cookie),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        body_bytes(resp).await;
    }
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&[r1, rg])).await;
    body_bytes(resp).await;

    let log = fx.log(&fx.a);
    let mut by_kind: HashMap<LogKind, Vec<Value>> = HashMap::new();
    for l in &log {
        assert_eq!(l.guest_name.as_deref(), Some("Asha"));
        by_kind.entry(l.kind).or_default().push(l.detail.clone());
    }
    assert_eq!(
        by_kind[&LogKind::View],
        vec![json!({"photo_id": r1, "name": "r1.png"})]
    );
    assert_eq!(
        by_kind[&LogKind::Download],
        vec![json!({"photo_id": r1, "mode": "originals", "name": "r1.png"})]
    );
    assert_eq!(
        by_kind[&LogKind::Zip],
        vec![json!({"count": 2, "mode": "originals"})]
    );
    assert_eq!(by_kind.len(), 3, "thumbnails are not logged: {by_kind:?}");
}

/// Writes a sample zip (subfolder, Unicode and spaces in names, a missing file) to the path in
/// `PF_ZIP_DUMP`, for checking with other extractors (`Expand-Archive`, `tar -xf`, phones).
#[tokio::test]
#[ignore = "writes a sample zip to $PF_ZIP_DUMP for manual extractor checks"]
async fn zip_sample_for_extractors() {
    // Without the variable this is a no-op, so `cargo test -- --ignored` (the release gate) passes.
    let Some(out) = std::env::var_os("PF_ZIP_DUMP") else {
        eprintln!("PF_ZIP_DUMP not set; no sample zip written");
        return;
    };
    let app = test_app().await;
    let seeds = [
        ("a.png", RED),
        ("sub dir/Ünï café.png", GREEN),
        ("sub dir/deeper/b.png", BLUE),
        ("gone.png", RED),
    ]
    .map(|(rel_path, c)| SeedPhoto {
        rel_path,
        left: c,
        right: c,
    });
    let ev = app.seed_event("Sample", "sample", &seeds).await;
    std::fs::remove_file(app.photo_dir("sample").join("gone.png")).unwrap();
    let ids = app.state.store.list_photo_ids(ev.id).unwrap();
    let cookie = app.guest_cookie("sample", "Asha").await;
    let resp = post_zip(&app.local, "sample", Some(&cookie), &ids_csv(&ids)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = body_bytes(resp).await;
    std::fs::write(out, &bytes).unwrap();
}

// ------------------------------------------------------------------ fix round 1

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

/// Reads a small (non-zip64) archive strictly: every local header and data block back to back
/// as a streaming reader (e.g. Java's `ZipInputStream`) sees them, with no data descriptors,
/// and a central directory and end
/// record that agree with them byte for byte. Returns `(name, data)` per entry.
fn strict_entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    use super::zip::writer::crc32_update;
    assert!(
        !bytes
            .windows(4)
            .any(|w| w == b"PK\x06\x06" || w == b"PK\x06\x07"),
        "no zip64 records in a small archive"
    );
    let eocd = bytes.len() - 22;
    assert_eq!(u32_at(bytes, eocd), 0x0605_4b50);
    assert_eq!((u16_at(bytes, eocd + 4), u16_at(bytes, eocd + 6)), (0, 0));
    let count = usize::from(u16_at(bytes, eocd + 8));
    assert_eq!(u16_at(bytes, eocd + 10) as usize, count);
    let cd_size = u32_at(bytes, eocd + 12) as usize;
    let cd_offset = u32_at(bytes, eocd + 16) as usize;
    assert_eq!(u16_at(bytes, eocd + 20), 0, "no comment");
    assert_eq!(cd_offset + cd_size, eocd);

    let mut out = Vec::new();
    let mut local = 0; // where the next local header must start
    let mut cd = cd_offset;
    for _ in 0..count {
        // Central directory entry.
        assert_eq!(u32_at(bytes, cd), 0x0201_4b50);
        assert_eq!((u16_at(bytes, cd + 4), u16_at(bytes, cd + 6)), (20, 20));
        assert_eq!(
            u16_at(bytes, cd + 8),
            0x0800,
            "UTF-8 names, no data descriptor (bit 3)"
        );
        assert_eq!(u16_at(bytes, cd + 10), 0, "stored");
        let crc = u32_at(bytes, cd + 16);
        let size = u32_at(bytes, cd + 20) as usize;
        assert_eq!(u32_at(bytes, cd + 24) as usize, size);
        let nlen = usize::from(u16_at(bytes, cd + 28));
        assert_eq!((u16_at(bytes, cd + 30), u16_at(bytes, cd + 32)), (0, 0));
        assert_eq!(
            u32_at(bytes, cd + 42) as usize,
            local,
            "entries are back to back"
        );
        let name = &bytes[cd + 46..cd + 46 + nlen];

        // Local header: same version, flags, method, time, CRC, sizes and name as the central
        // directory, so a streaming reader knows the entry length before the data.
        assert_eq!(u32_at(bytes, local), 0x0403_4b50);
        assert_eq!(&bytes[local + 4..local + 26], &bytes[cd + 6..cd + 28]);
        assert_eq!(usize::from(u16_at(bytes, local + 26)), nlen);
        assert_eq!(u16_at(bytes, local + 28), 0, "no extra field");
        assert_eq!(&bytes[local + 30..local + 30 + nlen], name);
        let data_start = local + 30 + nlen;
        let data = &bytes[data_start..data_start + size];
        assert_eq!(crc32_update(0, data), crc);

        out.push((String::from_utf8(name.to_vec()).unwrap(), data.to_vec()));
        local = data_start + size; // the next header follows the data directly
        cd += 46 + nlen;
    }
    assert_eq!(local, cd_offset, "central directory follows the last entry");
    assert_eq!(cd, eocd);
    out
}

#[tokio::test]
async fn zip_layout_is_standard() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let ids = [
        fx.id(&fx.a, "r1.png"),
        fx.id(&fx.a, "r2.png"),
        fx.id(&fx.a, "rg.png"),
    ];
    std::fs::remove_file(fx.app.photo_dir("alpha").join("r2.png")).unwrap();
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&ids)).await;
    let bytes = body_bytes(resp).await;
    let strict = strict_entries(&bytes);
    assert_eq!(names(&strict), vec!["r1.png", "rg.png", "MISSING.txt"]);
    assert_eq!(
        strict,
        unzip(&bytes),
        "the zip crate reads the same entries"
    );
    assert_eq!(
        strict[0].1,
        std::fs::read(fx.app.photo_dir("alpha").join("r1.png")).unwrap()
    );
}

#[tokio::test]
async fn zip_in_previews_mode_refuses_unsafe_names() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::Previews),
            ..Default::default()
        },
    );
    let (id, _) = fx
        .app
        .state
        .store
        .insert_photo(
            NewPhoto {
                event_id: fx.a.id,
                rel_path: "../secret.png".into(),
                file_size: 1,
                mtime_ms: 1,
                width: 30,
                height: 20,
                indexed_at: 1,
                converted: false,
                analysis: None,
            },
            &[],
        )
        .unwrap();
    // Its preview exists, so only the name check keeps it out.
    let (_, preview) = pf_indexer::cache_paths(&fx.app.state.cache_dir(), fx.a.id, id);
    let r1 = fx.id(&fx.a, "r1.png");
    let (_, r1_preview) = pf_indexer::cache_paths(&fx.app.state.cache_dir(), fx.a.id, r1);
    std::fs::copy(r1_preview, preview).unwrap();

    let cookie = fx.cookie(&fx.a, "Asha").await;
    let resp = post_zip(&fx.app.local, "alpha", Some(&cookie), &ids_csv(&[r1, id])).await;
    let entries = strict_entries(&body_bytes(resp).await);
    assert_eq!(names(&entries), vec!["r1.jpg", "MISSING.txt"]);
}

#[tokio::test]
async fn concurrent_wrong_passwords_respect_the_limit() {
    let fx = fixture().await;
    let attempts = (0..80).map(|n| enter_from(&fx.app.public, "alpha", "203.0.113.9", "wrong", n));
    let statuses: Vec<StatusCode> = futures_util::future::join_all(attempts)
        .await
        .into_iter()
        .map(|r| r.status())
        .collect();
    let refused = statuses
        .iter()
        .filter(|s| **s == StatusCode::UNAUTHORIZED)
        .count();
    let limited = statuses
        .iter()
        .filter(|s| **s == StatusCode::TOO_MANY_REQUESTS)
        .count();
    assert_eq!((refused, limited), (60, 20), "{statuses:?}");
    // Other addresses still get in.
    let resp = enter_from(&fx.app.public, "alpha", "203.0.113.10", "alpha", 99).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn bad_json_bodies_get_the_error_body() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    for (uri, cookie, body) in [
        ("/e/alpha/api/enter", None, "{\"name\": \"Asha\"}"),
        ("/e/alpha/api/enter", None, "not json"),
        (
            "/e/alpha/api/heartbeat",
            Some(cookie.as_str()),
            "{\"page\": \"nowhere\"}",
        ),
    ] {
        let req = build("POST", uri, cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap();
        let resp = call(&fx.app.local, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{uri} {body}"
        );
        assert_eq!(error_code(resp).await, "invalid", "{uri} {body}");
    }
    // Missing content type too.
    let req = build("POST", "/e/alpha/api/heartbeat", Some(&cookie))
        .body(Body::from("{\"page\": \"mine\"}"))
        .unwrap();
    let resp = call(&fx.app.local, req).await;
    assert_eq!(error_code(resp).await, "invalid");
}

/// A browser navigation (`Accept: text/html`) to a refused download gets a page, not JSON.
async fn browser_get(
    router: &Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, String, String) {
    let req = build("GET", uri, cookie)
        .header(header::ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8")
        .body(Body::empty())
        .unwrap();
    let resp = call(router, req).await;
    let status = resp.status();
    let ct = resp.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .to_string();
    let body = String::from_utf8_lossy(&body_bytes(resp).await).into_owned();
    (status, ct, body)
}

#[tokio::test]
async fn download_errors_are_html_for_browsers() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let (r1, r2) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "r2.png"));
    let uri = |id: i64| format!("/e/alpha/api/photos/{id}/download");
    let expect_page = |(status, ct, body): (StatusCode, String, String), want: StatusCode| {
        assert_eq!(status, want, "{body}");
        assert!(ct.starts_with("text/html"), "{ct}");
        assert!(body.contains("href=\"/e/alpha/\""), "{body}");
        body
    };

    // File missing.
    std::fs::remove_file(fx.app.photo_dir("alpha").join("r2.png")).unwrap();
    let body = expect_page(
        browser_get(&fx.app.local, &uri(r2), Some(&cookie)).await,
        StatusCode::NOT_FOUND,
    );
    assert!(body.contains("moved or deleted"), "{body}");
    // No session.
    expect_page(
        browser_get(&fx.app.local, &uri(r1), None).await,
        StatusCode::UNAUTHORIZED,
    );
    // The success path is untouched for browsers.
    let (status, ct, _) = browser_get(&fx.app.local, &uri(r1), Some(&cookie)).await;
    assert_eq!((status, ct.as_str()), (StatusCode::OK, "image/png"));
    // Downloads disabled.
    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::None),
            ..Default::default()
        },
    );
    let body = expect_page(
        browser_get(&fx.app.local, &uri(r1), Some(&cookie)).await,
        StatusCode::FORBIDDEN,
    );
    assert!(body.contains("turned off"), "{body}");
    // Revoked guest.
    let guest = fx.app.state.store.list_guests(Some(fx.a.id)).unwrap()[0]
        .guest
        .id;
    fx.app.state.store.revoke_guest(guest, 1).unwrap();
    expect_page(
        browser_get(&fx.app.local, &uri(r1), Some(&cookie)).await,
        StatusCode::UNAUTHORIZED,
    );
    // Closed event.
    let other = fx.cookie(&fx.a, "Ravi").await;
    fx.update(
        &fx.a,
        EventUpdate {
            status: Some(EventStatus::Closed),
            ..Default::default()
        },
    );
    let body = expect_page(
        browser_get(&fx.app.local, &uri(r1), Some(&other)).await,
        StatusCode::FORBIDDEN,
    );
    assert!(body.contains("closed"), "{body}");
    // API clients still get the JSON body.
    let resp = get(&fx.app.local, &uri(r1), Some(&other)).await;
    assert_eq!(error_code(resp).await, "event_closed");
}

// ------------------------------------------------------------------ fix round 2

/// The checksum pass reads a whole file before anything is sent; a client that leaves during
/// it must stop it too.
#[tokio::test]
async fn zip_stops_during_checksum_pass_when_client_disconnects() {
    const SIZE: u64 = 1 << 30;
    let app = test_app().await;
    let ev = app
        .seed_event(
            "Slow",
            "slow",
            &[SeedPhoto {
                rel_path: "big.png",
                left: RED,
                right: RED,
            }],
        )
        .await;
    std::fs::OpenOptions::new()
        .write(true)
        .open(app.photo_dir("slow").join("big.png"))
        .unwrap()
        .set_len(SIZE)
        .unwrap();
    let ids = app.state.store.list_photo_ids(ev.id).unwrap();
    let cookie = app.guest_cookie("slow", "Asha").await;

    let read_before = super::zip::FILE_BYTES_READ.load(Ordering::SeqCst);
    let resp = post_zip(&app.local, "slow", Some(&cookie), &ids_csv(&ids)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        super::zip::FILE_BYTES_READ.load(Ordering::SeqCst) > read_before,
        "the checksum pass has started"
    );
    drop(body);

    let start = Instant::now();
    while super::zip::ACTIVE_PRODUCERS.load(Ordering::SeqCst) != 0 {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "zip producer still running"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let read = super::zip::FILE_BYTES_READ.load(Ordering::SeqCst) - read_before;
    assert!(read < SIZE / 2, "read {read} bytes");
}

mod exclusion;
mod thumbs;
