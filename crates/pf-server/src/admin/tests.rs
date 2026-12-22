//! Admin API tests. Requests go through the real routers (`TestApp::local` / `public`).
//!
//! Guest-side effects are checked through the real guest API on the public listener
//! (`guest_status`, `heartbeat`, `guest_enter`) and through the store.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use axum_extra::extract::cookie::{Cookie, Key};
use pf_core::api::{DetectorModel, GuestPage, LiveGuest, LogKind};
use pf_core::fake::FakeAnalyzer;
use pf_core::types::{AnalyzeOpts, AnalyzedFace};
use pf_core::{AnalyzerSlot, FaceAnalyzer};
use pf_indexer::{IndexManager, IndexerDeps};
use pf_store::{NewGuest, NewLogEntry, Store};
use pf_tunnel::TunnelManager;
use serde_json::{Value, json};

use crate::auth::{ADMIN_COOKIE, new_token};
use crate::config::{ServerConfig, keys};
use crate::error::now;
use crate::models_task::{ModelsJob, load_models};
use crate::state::AppState;
use crate::testing::{ADMIN_PASSWORD, SeedPhoto, TestApp, body_bytes, body_json, call, test_app};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const FAKE_URL: &str = "https://fake-demo.trycloudflare.com";

fn photo(rel_path: &'static str, left: [u8; 3], right: [u8; 3]) -> SeedPhoto {
    SeedPhoto {
        rel_path,
        left,
        right,
    }
}

fn request(method: &str, path: &str, cookie: Option<&str>, body: Option<Value>) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(format!("/admin/api{path}"));
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    }
}

/// One admin API call on the local listener.
async fn api(
    app: &TestApp,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> Response {
    call(&app.local, request(method, path, cookie, body)).await
}

async fn expect_json(resp: Response, status: StatusCode) -> Value {
    let got = resp.status();
    let body = body_bytes(resp).await;
    let text = String::from_utf8_lossy(&body).into_owned();
    assert_eq!(got, status, "body: {text}");
    serde_json::from_slice(&body).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn expect_error(resp: Response, status: StatusCode, code: &str) {
    let body = expect_json(resp, status).await;
    assert_eq!(body["error"], code, "{body}");
}

/// `name=value` of the `name` cookie in the response's Set-Cookie headers.
fn set_cookie(resp: &Response, name: &str) -> Option<String> {
    resp.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with(&format!("{name}=")))
        .map(str::to_string)
}

fn cookie_pair(set_cookie: &str) -> String {
    set_cookie.split(';').next().unwrap().to_string()
}

/// Like `test_app()` but with no admin password (first run).
async fn app_without_password() -> TestApp {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let cfg = ServerConfig {
        models_dir: data_dir.join("models"),
        data_dir,
        bind: [127, 0, 0, 1].into(),
        port: 8470,
        public_port: 8471,
        open_browser: false,
        start_in_tray: false,
        gallery_only: false,
        fake_analyzer: true,
        trust_private_proxy: false,
    };
    let state = AppState::new(
        cfg,
        Store::open_in_memory().unwrap(),
        Key::generate(),
        TunnelManager::fake(FAKE_URL),
        2,
    );
    load_models(ModelsJob {
        slot: state.analyzer.clone(),
        tracker: state.models.clone(),
        models_dir: state.cfg.models_dir.clone(),
        fake: true,
        detector: DetectorModel::Scrfd10g,
        use_directml: false,
        threads: 1,
    })
    .await;
    let mut app = TestApp {
        state,
        local: Router::new(),
        public: Router::new(),
        dir,
    };
    app.rebuild_routers();
    app
}

/// Status of a real guest call that needs a session (`GET /photo-ids?scope=all`): 200 while the
/// cookie still opens its event, 401 once the session is gone, 403 when the event is closed.
async fn guest_status(app: &TestApp, slug: &str, cookie: &str) -> StatusCode {
    let req = Request::get(format!("/e/{slug}/api/photo-ids?scope=all"))
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    call(&app.public, req).await.status()
}

/// `POST /e/{slug}/api/heartbeat` on the public listener, from an iPhone in India.
async fn heartbeat(app: &TestApp, slug: &str, cookie: &str, page: &str) -> StatusCode {
    let req = Request::post(format!("/e/{slug}/api/heartbeat"))
        .header(header::COOKIE, cookie)
        .header(header::USER_AGENT, IPHONE_UA)
        .header("cf-ipcountry", "IN")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "page": page }).to_string()))
        .unwrap();
    call(&app.public, req).await.status()
}

/// `POST /e/{slug}/api/enter` on the public listener.
async fn guest_enter(app: &TestApp, slug: &str, name: &str, password: &str) -> Response {
    let req = Request::post(format!("/e/{slug}/api/enter"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"name": name, "password": password}).to_string(),
        ))
        .unwrap();
    call(&app.public, req).await
}

#[tokio::test]
async fn gallery_only_serves_existing_photos_without_starting_processing() {
    let mut app = test_app().await;
    let ev = app
        .seed_event("Album", "pw", &[photo("a.png", RED, RED)])
        .await;
    Arc::make_mut(&mut app.state.cfg).gallery_only = true;
    app.rebuild_routers();
    let cookie = app.admin_cookie().await;
    let models = api(&app, "GET", "/models", Some(&cookie), None).await;
    assert_eq!(body_json(models).await["state"], "gallery_only");
    for command in ["index", "analysis", "rebuild", "people/regroup"] {
        let path = format!("/events/{}/{command}", ev.id);
        let resp = api(
            &app,
            "POST",
            &path,
            Some(&cookie),
            Some(json!({"action":"start"})),
        )
        .await;
        let err = expect_json(resp, StatusCode::CONFLICT).await;
        assert_eq!(err["error"], "gallery_only");
    }
    let resp = api(
        &app,
        "PATCH",
        "/settings",
        Some(&cookie),
        Some(json!({"extra_models":true})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let guest = app.guest_cookie(&ev.slug, "Visitor").await;
    assert_eq!(guest_status(&app, &ev.slug, &guest).await, StatusCode::OK);
    let req = Request::post(format!("/e/{}/api/selfie", ev.slug))
        .header(header::COOKIE, guest)
        .body(Body::empty())
        .unwrap();
    let resp = call(&app.public, req).await;
    assert_eq!(body_json(resp).await["error"], "gallery_only");
    let path = format!("/events/{}", ev.id);
    let resp = api(
        &app,
        "PATCH",
        &path,
        Some(&cookie),
        Some(json!({"allow_all_photos":false})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let denied = guest_enter(&app, &ev.slug, "Guest", "pw").await;
    assert_eq!(body_json(denied).await["error"], "link_required");
    let picked = items_id(&app, ev.id, "a.png");
    assert!(
        app.state
            .store
            .save_highlights(
                ev.id,
                &pf_core::api::Highlights {
                    enabled: true,
                    ids: vec![picked]
                }
            )
            .unwrap()
    );
    assert_eq!(
        guest_enter(&app, &ev.slug, "Guest", "pw").await.status(),
        StatusCode::OK
    );
    assert_eq!(
        guest_enter(&app, &ev.slug, "Guest", "wrong").await.status(),
        StatusCode::UNAUTHORIZED
    );
}

fn live_guest(guest_id: i64, event_id: i64, name: &str) -> LiveGuest {
    LiveGuest {
        guest_id,
        event_id,
        event_name: "Alpha".into(),
        name: name.into(),
        device: "iPhone · Safari".into(),
        country: Some("IN".into()),
        page: GuestPage::Mine,
        last_seen: now(),
    }
}

fn guest_id_of(app: &TestApp, event_id: i64, name: &str) -> i64 {
    app.state
        .store
        .list_guests(Some(event_id))
        .unwrap()
        .into_iter()
        .find(|g| g.guest.name == name)
        .unwrap()
        .guest
        .id
}

fn new_folder(app: &TestApp, name: &str) -> PathBuf {
    let p = app.dir.path().join("folders").join(name);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Polls `GET /events/{id}/index` until `state` is reached (10 s).
async fn wait_index(app: &TestApp, cookie: &str, id: i64, state: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let st = expect_json(
            api(
                app,
                "GET",
                &format!("/events/{id}/index"),
                Some(cookie),
                None,
            )
            .await,
            StatusCode::OK,
        )
        .await;
        if st["state"] == state {
            return st;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {state}; last {st}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

struct SlowAnalyzer(u64, Arc<AtomicUsize>);

impl FaceAnalyzer for SlowAnalyzer {
    fn analyze(
        &self,
        img: &pf_imaging::RgbImage,
        opts: &AnalyzeOpts,
    ) -> pf_core::Result<Vec<AnalyzedFace>> {
        std::thread::sleep(Duration::from_millis(self.0));
        self.1.fetch_add(1, Ordering::SeqCst);
        FakeAnalyzer.analyze(img, opts)
    }
}

/// Swaps in an indexer (one worker) whose analyzer slot holds `analyzer` (or nothing).
fn swap_indexer(app: &mut TestApp, analyzer: Option<Arc<dyn FaceAnalyzer>>) {
    let slot = AnalyzerSlot::default();
    if let Some(a) = analyzer {
        slot.set(a);
    }
    app.state.analyzer = slot.clone();
    app.state.indexer = IndexManager::new(IndexerDeps {
        store: app.state.store.clone(),
        analyzer: slot,
        registry: app.state.registry.clone(),
        gate: app.state.gate.clone(),
        cache_dir: app.state.cache_dir(),
        threads: 1.into(),
        uploads_dir: app.state.uploads_dir(),
        grader: app.state.grader.clone(),
    });
    app.rebuild_routers();
}

fn write_pngs(dir: &Path, n: usize) {
    for i in 0..n {
        pf_core::testing::write_color_png(dir.join(format!("p{i:02}.png")), 120, 80, RED, GREEN);
    }
}

async fn create_event(app: &TestApp, cookie: &str, name: &str, dir: &Path) -> Value {
    expect_json(
        api(
            app,
            "POST",
            "/events",
            Some(cookie),
            Some(json!({"name": name, "photo_dir": path_str(dir), "password": "guest-pw"})),
        )
        .await,
        StatusCode::OK,
    )
    .await
}

fn log(store: &Store, ts: i64, event_id: i64, guest_id: Option<i64>, kind: LogKind, detail: Value) {
    store
        .log_access(NewLogEntry {
            ts,
            event_id,
            guest_id,
            kind,
            detail,
            ip: Some("203.0.113.9".into()),
            country: Some("IN".into()),
            user_agent: Some(IPHONE_UA.into()),
        })
        .unwrap();
}

const IPHONE_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";

fn add_guest(store: &Store, event_id: i64, name: &str, email: Option<&str>) -> i64 {
    let (_, hash) = new_token();
    store
        .create_guest(NewGuest {
            event_id,
            name: name.into(),
            contact: pf_store::Contact {
                phone: None,
                email: email.map(Into::into),
            },
            token_hash: hash,
            password_version: 1,
            ip: Some("203.0.113.9".into()),
            country: Some("IN".into()),
            user_agent: Some(IPHONE_UA.into()),
            now: now(),
            link_id: None,
        })
        .unwrap()
        .id
}

// ---------------------------------------------------------------------------------------------
// state, setup, login, logout
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn state_reports_needs_setup_then_authenticated() {
    let app = app_without_password().await;
    let st = expect_json(api(&app, "GET", "/state", None, None).await, StatusCode::OK).await;
    assert_eq!(st["needs_setup"], true);
    assert_eq!(st["can_browse_folders"], true);
    assert_eq!(st["can_pick_folder"], cfg!(windows));
    assert_eq!(st["authenticated"], false);
    assert!(!st["version"].as_str().unwrap().is_empty());

    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "first-password"})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let set = set_cookie(&resp, ADMIN_COOKIE).expect("admin cookie");
    assert!(
        set.contains("HttpOnly") && set.contains("SameSite=Strict") && set.contains("Path=/admin")
    );
    let cookie = cookie_pair(&set);

    let st = expect_json(
        api(&app, "GET", "/state", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (st["needs_setup"].clone(), st["authenticated"].clone()),
        (json!(false), json!(true))
    );
    let st = expect_json(api(&app, "GET", "/state", None, None).await, StatusCode::OK).await;
    assert_eq!(
        (st["needs_setup"].clone(), st["authenticated"].clone()),
        (json!(false), json!(false))
    );
    // The stored password is an Argon2 hash, never the password itself.
    let hash = app
        .state
        .store
        .get_setting(keys::ADMIN_PASSWORD_HASH)
        .unwrap()
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));
}

#[tokio::test]
async fn setup_once_then_409() {
    let app = app_without_password().await;
    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "first-password"})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "second-password"})),
    )
    .await;
    expect_error(resp, StatusCode::CONFLICT, "setup_done").await;
    // The first password still stands.
    let resp = api(
        &app,
        "POST",
        "/login",
        None,
        Some(json!({"password": "second-password"})),
    )
    .await;
    expect_error(resp, StatusCode::UNAUTHORIZED, "wrong_password").await;
    let resp = api(
        &app,
        "POST",
        "/login",
        None,
        Some(json!({"password": "first-password"})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    // An app that already has a password refuses setup too.
    let app = test_app().await;
    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "taken-over!"})),
    )
    .await;
    expect_error(resp, StatusCode::CONFLICT, "setup_done").await;
}

#[tokio::test]
async fn reset_password_requires_local_proof_and_revokes_sessions() {
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    let app = test_app().await;
    app.state
        .store
        .set_setting(keys::EXPOSE_ADMIN, "true")
        .unwrap();
    let old = app.admin_cookie().await;
    let file = app.state.cfg.data_dir.join("admin-reset.code");
    let code = "0123456789abcdef0123456789abcdef";
    let reset = |ip: &str, password: &str| {
        let mut r = request(
            "POST",
            "/reset-password",
            None,
            Some(json!({"password": password})),
        );
        r.extensions_mut()
            .insert(ConnectInfo(ip.parse::<SocketAddr>().unwrap()));
        r.headers_mut()
            .insert("x-keepsake-reset", code.parse().unwrap());
        r
    };
    let local = || reset("127.0.0.1:1234", "new-password");
    assert_eq!(
        call(&app.local, local()).await.status(),
        StatusCode::NOT_FOUND
    );
    std::fs::write(&file, code).unwrap();
    assert_eq!(
        call(&app.public, local()).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app.local, reset("192.0.2.1:1234", "new-password"))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    for (key, value) in [
        ("origin", "https://example.org"),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-keepsake-reset", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
    ] {
        let mut r = local();
        r.headers_mut().insert(key, value.parse().unwrap());
        assert_eq!(call(&app.local, r).await.status(), StatusCode::NOT_FOUND);
    }
    assert_eq!(
        call(&app.local, reset("127.0.0.1:1234", "short"))
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        call(&app.local, local()).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app.local, local()).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api(&app, "GET", "/events", Some(&old), None).await.status(),
        StatusCode::UNAUTHORIZED
    );
    for (pw, status) in [
        (ADMIN_PASSWORD, StatusCode::UNAUTHORIZED),
        ("new-password", StatusCode::NO_CONTENT),
    ] {
        assert_eq!(
            api(&app, "POST", "/login", None, Some(json!({"password":pw})))
                .await
                .status(),
            status
        );
    }
}

#[tokio::test]
async fn setup_refused_on_public_even_when_exposed() {
    let app = app_without_password().await;
    let setup = || {
        request(
            "POST",
            "/setup",
            None,
            Some(json!({"password": "attacker-pw"})),
        )
    };
    // Not exposed: the whole admin API is hidden.
    assert_eq!(
        call(&app.public, setup()).await.status(),
        StatusCode::NOT_FOUND
    );

    app.state
        .store
        .set_setting(keys::EXPOSE_ADMIN, "true")
        .unwrap();
    let st = expect_json(
        call(&app.public, request("GET", "/state", None, None)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["needs_setup"], true);
    assert_eq!(st["can_browse_folders"], false);
    assert_eq!(st["can_pick_folder"], false);
    let resp = call(&app.public, setup()).await;
    expect_error(resp, StatusCode::NOT_FOUND, "not_found").await;
    // Even a malformed body gets the same 404 (the route does not reveal itself).
    let bad = Request::post("/admin/api/setup")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{"))
        .unwrap();
    assert_eq!(call(&app.public, bad).await.status(), StatusCode::NOT_FOUND);
    assert!(
        app.state
            .store
            .get_setting(keys::ADMIN_PASSWORD_HASH)
            .unwrap()
            .is_none()
    );

    // The local listener can still do it.
    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "owner-password"})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn setup_rejects_short_password() {
    let app = app_without_password().await;
    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "1234567"})),
    )
    .await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "invalid").await;
    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "ééééééé"})),
    )
    .await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "invalid").await;
    let resp = api(&app, "POST", "/setup", None, Some(json!({"nope": 1}))).await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "invalid").await;
    let st = expect_json(api(&app, "GET", "/state", None, None).await, StatusCode::OK).await;
    assert_eq!(st["needs_setup"], true);
    let resp = api(
        &app,
        "POST",
        "/setup",
        None,
        Some(json!({"password": "12345678"})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn login_logout_cycle() {
    let app = test_app().await;
    let resp = api(
        &app,
        "POST",
        "/login",
        None,
        Some(json!({"password": "nope"})),
    )
    .await;
    expect_error(resp, StatusCode::UNAUTHORIZED, "wrong_password").await;

    let resp = api(
        &app,
        "POST",
        "/login",
        None,
        Some(json!({"password": ADMIN_PASSWORD})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let set = set_cookie(&resp, ADMIN_COOKIE).expect("cookie");
    assert!(set.contains("Max-Age=2592000"), "{set}");
    let cookie = cookie_pair(&set);
    assert_eq!(
        api(&app, "GET", "/events", Some(&cookie), None)
            .await
            .status(),
        StatusCode::OK
    );
    let st = expect_json(
        api(&app, "GET", "/state", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["authenticated"], true);

    let resp = api(&app, "POST", "/logout", Some(&cookie), None).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let cleared = set_cookie(&resp, ADMIN_COOKIE).expect("removal cookie");
    assert!(
        cleared.contains("Max-Age=0") && cleared.contains("Path=/admin"),
        "{cleared}"
    );
    // The old cookie is dead on the server too, not just in the browser.
    expect_error(
        api(&app, "GET", "/events", Some(&cookie), None).await,
        StatusCode::UNAUTHORIZED,
        "unauthorized",
    )
    .await;
    let st = expect_json(
        api(&app, "GET", "/state", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["authenticated"], false);
}

#[tokio::test]
async fn ten_bad_logins_then_rate_limited() {
    let app = test_app().await;
    for _ in 0..10 {
        let resp = api(
            &app,
            "POST",
            "/login",
            None,
            Some(json!({"password": "guess"})),
        )
        .await;
        expect_error(resp, StatusCode::UNAUTHORIZED, "wrong_password").await;
    }
    // Blocked now, even with the right password.
    let resp = api(
        &app,
        "POST",
        "/login",
        None,
        Some(json!({"password": ADMIN_PASSWORD})),
    )
    .await;
    assert!(resp.headers().contains_key(header::RETRY_AFTER));
    let body = expect_json(resp, StatusCode::TOO_MANY_REQUESTS).await;
    assert_eq!(body["error"], "rate_limited");
    assert!(body["retry_after_secs"].as_u64().unwrap() > 0);
    // Another client address is not affected (public listener, address from Cloudflare).
    app.state
        .store
        .set_setting(keys::EXPOSE_ADMIN, "true")
        .unwrap();
    let mut req = request(
        "POST",
        "/login",
        None,
        Some(json!({"password": ADMIN_PASSWORD})),
    );
    req.headers_mut()
        .insert("cf-connecting-ip", "198.51.100.7".parse().unwrap());
    assert_eq!(
        call(&app.public, req).await.status(),
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn diagnostics_separate_missing_originals_from_upload_space() {
    let app = test_app().await;
    let event = app
        .seed_event("Alpha", "pw", &[photo("a.png", RED, RED)])
        .await;
    let cookie = app.admin_cookie().await;
    let path = format!("/events/{}/diagnostics", event.id);
    let check = || async {
        expect_json(
            api(&app, "POST", &path, Some(&cookie), None).await,
            StatusCode::OK,
        )
        .await
    };
    app.state.upload_gate.set_free_space(|_| Some(0));
    let result = check().await;
    assert_eq!(result["unavailable"], 0);
    assert_eq!(result["checked"], 1);
    assert_eq!(result["low_space"], true);
    assert_eq!(result["writable"], true);
    assert!(result["resolves"].is_null());
    std::fs::remove_file(Path::new(&event.photo_dir).join("a.png")).unwrap();
    app.state
        .upload_gate
        .set_free_space(|_| Some(pf_core::config::UPLOAD_FREE_SPACE_MIN));
    let result = check().await;
    assert_eq!(result["unavailable"], 1);
    assert_eq!(result["readable"], true);
    assert_eq!(result["low_space"], false);
}

#[tokio::test]
async fn every_route_requires_admin_session() {
    let app = test_app().await;
    let ev = app
        .seed_event("Alpha", "pw", &[photo("a.png", RED, RED)])
        .await;
    let pid = app.state.store.list_photo_ids(ev.id).unwrap()[0];
    let gid = add_guest(&app.state.store, ev.id, "Guest", None);
    let id = ev.id;
    let routes: Vec<(&str, String, Option<Value>)> = vec![
        ("POST", "/logout".into(), None),
        ("POST", "/pick-folder".into(), None),
        ("POST", "/folders".into(), Some(json!({}))),
        ("GET", "/drive".into(), None),
        ("POST", "/drive/start".into(), None),
        ("POST", "/drive/finish".into(), None),
        ("POST", "/drive/disconnect".into(), None),
        ("POST", "/drive/import".into(), None),
        ("GET", "/events".into(), None),
        (
            "POST",
            "/events".into(),
            Some(json!({"name": "X", "photo_dir": ev.photo_dir, "password": "p"})),
        ),
        ("POST", format!("/events/{id}/diagnostics"), None),
        ("POST", format!("/events/{id}/families"), None),
        ("GET", format!("/events/{id}"), None),
        (
            "PATCH",
            format!("/events/{id}"),
            Some(json!({"name": "Hacked"})),
        ),
        ("DELETE", format!("/events/{id}"), None),
        ("GET", format!("/events/{id}/index"), None),
        (
            "POST",
            format!("/events/{id}/index"),
            Some(json!({"action": "start"})),
        ),
        ("GET", format!("/events/{id}/index/errors"), None),
        ("GET", format!("/events/{id}/rebuild"), None),
        (
            "POST",
            format!("/events/{id}/rebuild"),
            Some(json!({"action": "start"})),
        ),
        ("GET", format!("/events/{id}/photos"), None),
        ("GET", format!("/events/{id}/photos/{pid}/thumb"), None),
        ("GET", format!("/events/{id}/photo-folders"), None),
        (
            "POST",
            format!("/events/{id}/photos/exclusion"),
            Some(json!({"excluded": true, "photo_ids": [pid]})),
        ),
        ("GET", "/tunnel".into(), None),
        ("POST", "/tunnel".into(), Some(json!({"action": "start"}))),
        ("POST", "/tunnel/ack".into(), None),
        ("GET", "/live".into(), None),
        ("GET", "/guests".into(), None),
        ("GET", format!("/guests?event_id={id}"), None),
        ("POST", format!("/guests/{gid}/revoke"), None),
        ("GET", "/log".into(), None),
        ("GET", "/log.csv".into(), None),
        ("GET", "/settings".into(), None),
        (
            "PATCH",
            "/settings".into(),
            Some(json!({"expose_admin": true})),
        ),
        (
            "POST",
            "/settings/password".into(),
            Some(json!({"current": ADMIN_PASSWORD, "new": "owned-you!"})),
        ),
        ("GET", "/models".into(), None),
        ("GET", format!("/events/{id}/photos/{pid}/analysis"), None),
        ("GET", format!("/events/{id}/photos/{pid}/preview"), None),
        ("GET", format!("/events/{id}/analysis"), None),
        (
            "POST",
            format!("/events/{id}/analysis"),
            Some(json!({"action": "start"})),
        ),
        ("GET", format!("/events/{id}/uploads"), None),
        ("GET", format!("/events/{id}/uploads?status=approved"), None),
        ("GET", format!("/events/{id}/uploads/1/thumb"), None),
        (
            "POST",
            format!("/events/{id}/uploads/decide"),
            Some(json!({"ids": [1], "approve": true})),
        ),
        (
            "POST",
            format!("/events/{id}/uploads/export"),
            Some(json!({"dest": ev.photo_dir})),
        ),
        ("GET", format!("/events/{id}/people"), None),
        ("POST", format!("/events/{id}/people/regroup"), None),
        (
            "PATCH",
            format!("/events/{id}/people/1"),
            Some(json!({"name": "Hacked"})),
        ),
        ("GET", format!("/events/{id}/people/1/photos"), None),
        (
            "GET",
            format!("/events/{id}/people/1/photos?group=alone&with=2,3&main_only=true"),
            None,
        ),
        ("GET", format!("/events/{id}/people/1/faces"), None),
        (
            "POST",
            format!("/events/{id}/people/merge"),
            Some(json!({"into": 1, "from": [2]})),
        ),
        (
            "POST",
            format!("/events/{id}/people/split"),
            Some(json!({"face_ids": [1], "to": "new"})),
        ),
        (
            "POST",
            format!("/events/{id}/people/distinct"),
            Some(json!({"a": 1, "b": 2})),
        ),
        (
            "PATCH",
            format!("/events/{id}/families/1"),
            Some(json!({"status": "accepted"})),
        ),
        ("GET", format!("/events/{id}/faces/1/crop"), None),
        ("GET", format!("/events/{id}/links"), None),
        (
            "POST",
            format!("/events/{id}/links"),
            Some(json!({"kind": "person", "target_id": 1})),
        ),
        ("POST", format!("/events/{id}/links/1/revoke"), None),
        (
            "POST",
            format!("/events/{id}/photos/unhide"),
            Some(json!({"photo_ids": [pid], "unhidden": true})),
        ),
    ];

    // A guest token signed under the admin cookie name, an expired session, a tampered cookie.
    let guest_as_admin = {
        let (token, hash) = new_token();
        app.state
            .store
            .create_guest(NewGuest {
                event_id: id,
                name: "Sneaky".into(),
                contact: Default::default(),
                token_hash: hash,
                password_version: 1,
                ip: None,
                country: None,
                user_agent: None,
                now: now(),
                link_id: None,
            })
            .unwrap();
        app.sign_cookie(Cookie::build((ADMIN_COOKIE, token)).path("/admin").build())
    };
    let expired = {
        let (token, hash) = new_token();
        app.state
            .store
            .create_admin_session(&hash, now() - 100, now() - 1)
            .unwrap();
        app.sign_cookie(Cookie::build((ADMIN_COOKIE, token)).path("/admin").build())
    };
    let tampered = {
        let mut c = app.admin_cookie().await;
        let last = c.pop().unwrap();
        c.push(if last == 'A' { 'B' } else { 'A' });
        c
    };
    let cookies: Vec<Option<&str>> = vec![
        None,
        Some(&guest_as_admin),
        Some(&expired),
        Some(&tampered),
        Some("pf_admin=not-signed"),
    ];
    app.state
        .store
        .set_setting(keys::EXPOSE_ADMIN, "true")
        .unwrap();
    for (method, path, body) in &routes {
        for cookie in &cookies {
            for router in [&app.local, &app.public] {
                let resp = call(router, request(method, path, *cookie, body.clone())).await;
                let what = format!("{method} {path} cookie={cookie:?}");
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{what}");
                assert_eq!(body_json(resp).await["error"], "unauthorized", "{what}");
            }
        }
    }
    // Nothing happened.
    let ev2 = app
        .state
        .store
        .get_event(id)
        .unwrap()
        .expect("event still there");
    assert_eq!(ev2.name, "Alpha");
    assert_eq!(app.state.store.list_events().unwrap().len(), 1);
    assert_eq!(app.state.store.event_counts(id).unwrap().excluded, 0);
    assert_eq!(
        app.state.indexer.rebuild_status(id).state,
        pf_core::api::RebuildState::Idle
    );
    assert!(
        app.state
            .store
            .get_guest(gid)
            .unwrap()
            .unwrap()
            .revoked_at
            .is_none()
    );
    assert!(matches!(
        app.state.tunnel.state(),
        pf_tunnel::TunnelState::Stopped
    ));
    let hash = app
        .state
        .store
        .get_setting(keys::ADMIN_PASSWORD_HASH)
        .unwrap()
        .unwrap();
    assert!(crate::auth::verify_password(ADMIN_PASSWORD.into(), hash).await);

    // And a valid session opens them (spot check on the public listener while exposed).
    let cookie = app.admin_cookie().await;
    let resp = call(
        &app.public,
        request("POST", "/folders", Some(&cookie), Some(json!({}))),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Party")).unwrap();
    std::fs::write(dir.path().join("photo.jpg"), []).unwrap();
    let resp = api(
        &app,
        "POST",
        "/folders",
        Some(&cookie),
        Some(json!({"path": dir.path()})),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let listing = body_json(resp).await;
    assert_eq!(listing["folders"], json!([dir.path().join("Party")]));
    assert_eq!(listing["parent"], json!(dir.path().parent()));
    let resp = call(&app.public, request("GET", "/events", Some(&cookie), None)).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

// ---------------------------------------------------------------------------------------------
// events
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn create_event_slugifies_and_dedupes() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let dir = new_folder(&app, "wedding");
    let a = create_event(&app, &cookie, "Asha & Rohan", &dir).await;
    assert_eq!(a["slug"], "asha-rohan");
    assert_eq!(a["name"], "Asha & Rohan");
    assert_eq!(a["status"], "open");
    assert_eq!(a["photo_count"], 0);
    let want = f64::from(pf_core::config::DEFAULT_MATCH_THRESHOLD);
    assert!((a["match_threshold"].as_f64().unwrap() - want).abs() < 1e-6);
    let b = create_event(&app, &cookie, "Asha & Rohan", &dir).await;
    assert_eq!(b["slug"], "asha-rohan-2");
    let c = create_event(&app, &cookie, "  asha rohan ", &dir).await;
    assert_eq!(c["slug"], "asha-rohan-3");
    assert_eq!(c["name"], "asha rohan");
    let ev = app
        .state
        .store
        .get_event(a["id"].as_i64().unwrap())
        .unwrap()
        .unwrap();
    assert!(crate::auth::verify_password("guest-pw".into(), ev.password_hash).await);

    // Renaming keeps the slug.
    let id = a["id"].as_i64().unwrap();
    let renamed = expect_json(
        api(
            &app,
            "PATCH",
            &format!("/events/{id}"),
            Some(&cookie),
            Some(json!({"name": "Something Else"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (renamed["name"].as_str(), renamed["slug"].as_str()),
        (Some("Something Else"), Some("asha-rohan"))
    );

    // Validation.
    let body = |name: &str, pw: &str| {
        Some(json!({"name": name, "photo_dir": path_str(&dir), "password": pw}))
    };
    expect_error(
        api(&app, "POST", "/events", Some(&cookie), body("   ", "pw")).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "name_required",
    )
    .await;
    expect_error(
        api(
            &app,
            "POST",
            "/events",
            Some(&cookie),
            body(&"x".repeat(121), "pw"),
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    let ok = expect_json(
        api(
            &app,
            "POST",
            "/events",
            Some(&cookie),
            body(&"é".repeat(120), "pw"),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(ok["slug"], "event");
    let open = expect_json(
        api(&app, "POST", "/events", Some(&cookie), body("Party", "")).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(open["passwordless"], true);
    assert_eq!(
        guest_enter(&app, "party", "Sam", "").await.status(),
        StatusCode::OK
    );
    let resp = api(
        &app,
        "PATCH",
        &format!("/events/{id}"),
        Some(&cookie),
        Some(json!({"name": ""})),
    )
    .await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "name_required").await;
    let resp = api(
        &app,
        "PATCH",
        &format!("/events/{id}"),
        Some(&cookie),
        Some(json!({"password": ""})),
    )
    .await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "invalid").await;
    // A malformed body is a JSON error, not a plain-text one.
    let bad = Request::post("/admin/api/events")
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{\"name\": 1"))
        .unwrap();
    expect_error(
        call(&app.local, bad).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    // Listed newest first.
    let list = expect_json(
        api(&app, "GET", "/events", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(list.as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn create_event_folder_not_found() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let missing = app.dir.path().join("no such folder");
    let file = app.dir.path().join("a-file.txt");
    std::fs::write(&file, b"x").unwrap();
    for dir in [
        path_str(&missing),
        path_str(&file),
        String::new(),
        "   ".into(),
    ] {
        let resp = api(
            &app,
            "POST",
            "/events",
            Some(&cookie),
            Some(json!({"name": "Party", "photo_dir": dir, "password": "pw"})),
        )
        .await;
        expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "folder_not_found").await;
    }
    assert!(app.state.store.list_events().unwrap().is_empty());
    // Surrounding spaces (a pasted path) are trimmed.
    let padded = format!("  {}  ", path_str(app.dir.path()));
    let ok = expect_json(
        api(
            &app,
            "POST",
            "/events",
            Some(&cookie),
            Some(json!({"name": "Party", "photo_dir": padded, "password": "pw"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(ok["photo_dir"], path_str(app.dir.path()));
}

#[tokio::test]
async fn event_counts_are_reported() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let ev = app
        .seed_event(
            "Alpha",
            "pw",
            &[
                photo("1.png", RED, RED),
                photo("2.png", RED, GREEN),
                photo("3.png", GREEN, GREEN),
                photo("4.png", BLUE, BLUE),
                photo("5.png", BLUE, BLUE),
            ],
        )
        .await;
    app.guest_cookie("alpha", "Ann").await;
    let one = expect_json(
        api(
            &app,
            "GET",
            &format!("/events/{}", ev.id),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (
            one["photo_count"].clone(),
            one["face_count"].clone(),
            one["guest_count"].clone()
        ),
        (json!(5), json!(6), json!(1))
    );
    assert_eq!(one["photo_dir"], ev.photo_dir);
    assert_eq!(one["created_at"], ev.created_at);
    let list = expect_json(
        api(&app, "GET", "/events", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(list[0]["photo_count"], 5);
    assert_eq!(list[0]["face_count"], 6);
    expect_error(
        api(&app, "GET", "/events/999", Some(&cookie), None).await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
    expect_error(
        api(&app, "GET", "/events/abc", Some(&cookie), None).await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
}

#[tokio::test]
async fn patch_clamps_threshold_and_validates_cover() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let a = app
        .seed_event("Alpha", "pw", &[photo("a.png", RED, RED)])
        .await;
    let b = app
        .seed_event("Beta", "pw", &[photo("b.png", BLUE, BLUE)])
        .await;
    let a_photo = app.state.store.list_photo_ids(a.id).unwrap()[0];
    let b_photo = app.state.store.list_photo_ids(b.id).unwrap()[0];
    let path = format!("/events/{}", a.id);
    let patch = |v: Value| api(&app, "PATCH", &path, Some(&cookie), Some(v));

    let e = expect_json(patch(json!({"match_threshold": 0.9})).await, StatusCode::OK).await;
    assert!(
        (e["match_threshold"].as_f64().unwrap() - 0.60).abs() < 1e-6,
        "{e}"
    );
    let e = expect_json(
        patch(json!({"match_threshold": 0.01})).await,
        StatusCode::OK,
    )
    .await;
    assert!(
        (e["match_threshold"].as_f64().unwrap() - 0.25).abs() < 1e-6,
        "{e}"
    );
    let e = expect_json(
        patch(json!({"match_threshold": 0.33})).await,
        StatusCode::OK,
    )
    .await;
    assert!(
        (e["match_threshold"].as_f64().unwrap() - 0.33).abs() < 1e-6,
        "{e}"
    );

    expect_error(
        patch(json!({"cover_photo_id": b_photo})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    expect_error(
        patch(json!({"cover_photo_id": 987_654})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    assert_eq!(
        app.state
            .store
            .get_event(a.id)
            .unwrap()
            .unwrap()
            .cover_photo_id,
        None
    );
    let e = expect_json(
        patch(json!({"cover_photo_id": a_photo})).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(e["cover_photo_id"], a_photo);
    let cleared = expect_json(patch(json!({"clear_password": true})).await, StatusCode::OK).await;
    assert_eq!(cleared["passwordless"], true);
    let protected = expect_json(patch(json!({"password": "new"})).await, StatusCode::OK).await;
    assert_eq!(protected["slug"], cleared["slug"]);
    assert!(protected.get("passwordless").is_none());
    let e = expect_json(patch(json!({"theme": "blush"})).await, StatusCode::OK).await;
    assert_eq!(e["theme"], "blush");
    expect_error(
        patch(json!({"theme": "unknown"})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    // Absent = unchanged; null = cleared.
    let e = expect_json(patch(json!({"allow_all_photos": false, "download_mode": "previews", "entry_fields": {"phone": "required", "email": "hidden"}})).await, StatusCode::OK).await;
    assert_eq!(e["cover_photo_id"], a_photo);
    assert_eq!(e["theme"], "blush");
    assert_eq!(
        (
            e["allow_all_photos"].clone(),
            e["download_mode"].clone(),
            e["entry_fields"].clone()
        ),
        (
            json!(false),
            json!("previews"),
            json!({"phone": "required", "email": "hidden"})
        )
    );
    let e = expect_json(patch(json!({"cover_photo_id": null})).await, StatusCode::OK).await;
    assert_eq!(e["cover_photo_id"], Value::Null);

    // photo_dir is validated like on create.
    let missing = path_str(&app.dir.path().join("gone"));
    expect_error(
        patch(json!({"photo_dir": missing})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "folder_not_found",
    )
    .await;
    let moved = new_folder(&app, "moved");
    let e = expect_json(
        patch(json!({"photo_dir": path_str(&moved)})).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(e["photo_dir"], path_str(&moved));
    // A failed patch changes nothing, even fields that were valid.
    let resp = patch(json!({"name": "Renamed", "cover_photo_id": b_photo})).await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "invalid").await;
    assert_eq!(
        app.state.store.get_event(a.id).unwrap().unwrap().name,
        "Alpha"
    );
    expect_error(
        api(
            &app,
            "PATCH",
            "/events/999",
            Some(&cookie),
            Some(json!({"name": "x"})),
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
}

#[tokio::test]
async fn changing_password_kicks_guests() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let ev = app
        .seed_event("Alpha", "old-pw", &[photo("a.png", RED, RED)])
        .await;
    let beta = app.seed_event("Beta", "beta-pw", &[]).await;
    let guest = app.guest_cookie("alpha", "Ann").await;
    let other = app.guest_cookie("beta", "Bob").await;
    let gid = guest_id_of(&app, ev.id, "Ann");
    let bob = guest_id_of(&app, beta.id, "Bob");
    assert_eq!(
        heartbeat(&app, "alpha", &guest, "mine").await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        heartbeat(&app, "beta", &other, "mine").await,
        StatusCode::NO_CONTENT
    );
    app.state.guest_mem.set_selfie(gid, vec![1.0; 4]);
    app.state
        .guest_mem
        .set_allowed(gid, [1].into_iter().collect());
    app.state.guest_mem.set_selfie(bob, vec![0.5; 4]);
    assert_eq!(guest_status(&app, "alpha", &guest).await, StatusCode::OK);

    let e = expect_json(
        api(
            &app,
            "PATCH",
            &format!("/events/{}", ev.id),
            Some(&cookie),
            Some(json!({"password": "new-pw"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(e["slug"], "alpha");
    assert_eq!(
        guest_status(&app, "alpha", &guest).await,
        StatusCode::UNAUTHORIZED
    );
    let row = app.state.store.get_event(ev.id).unwrap().unwrap();
    assert_eq!(row.password_version, 2);
    assert!(!crate::auth::verify_password("old-pw".into(), row.password_hash.clone()).await);
    assert!(crate::auth::verify_password("new-pw".into(), row.password_hash).await);
    // Live viewers of this event are dropped; other events are untouched.
    let live: Vec<i64> = app
        .state
        .presence
        .active(Instant::now())
        .iter()
        .map(|g| g.guest_id)
        .collect();
    assert_eq!(live, vec![bob]);
    // Kicked guests' selfie embeddings leave memory too; other events keep theirs.
    assert!(app.state.guest_mem.selfie(gid).is_none());
    assert!(!app.state.guest_mem.allowed(gid, 1));
    assert!(app.state.guest_mem.selfie(bob).is_some());
    assert_eq!(guest_status(&app, "beta", &other).await, StatusCode::OK);
    // The old password no longer enters; the new one does, and that session works.
    expect_error(
        guest_enter(&app, "alpha", "Cat", "old-pw").await,
        StatusCode::UNAUTHORIZED,
        "wrong_password",
    )
    .await;
    let resp = guest_enter(&app, "alpha", "Cat", "new-pw").await;
    assert_eq!(resp.status(), StatusCode::OK);
    let fresh = cookie_pair(&set_cookie(&resp, "pf_guest").expect("guest cookie"));
    assert_eq!(guest_status(&app, "alpha", &fresh).await, StatusCode::OK);
}

#[tokio::test]
async fn locking_and_closing() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let ev = app
        .seed_event("Alpha", "pw", &[photo("a.png", RED, RED)])
        .await;
    let guest = app.guest_cookie("alpha", "Ann").await;
    let path = format!("/events/{}", ev.id);

    let e = expect_json(
        api(
            &app,
            "PATCH",
            &path,
            Some(&cookie),
            Some(json!({"status": "locked"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(e["status"], "locked");
    assert_eq!(
        app.state.store.get_event(ev.id).unwrap().unwrap().status,
        pf_core::api::EventStatus::Locked
    );
    // Locked: existing sessions keep working; new entries are refused.
    assert_eq!(guest_status(&app, "alpha", &guest).await, StatusCode::OK);
    expect_error(
        guest_enter(&app, "alpha", "Zed", "pw").await,
        StatusCode::FORBIDDEN,
        "event_locked",
    )
    .await;

    let e = expect_json(
        api(
            &app,
            "PATCH",
            &path,
            Some(&cookie),
            Some(json!({"status": "closed"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(e["status"], "closed");
    assert_eq!(
        guest_status(&app, "alpha", &guest).await,
        StatusCode::FORBIDDEN
    );

    let e = expect_json(
        api(
            &app,
            "PATCH",
            &path,
            Some(&cookie),
            Some(json!({"status": "open"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(e["status"], "open");
    assert_eq!(guest_status(&app, "alpha", &guest).await, StatusCode::OK);
    assert_eq!(
        guest_enter(&app, "alpha", "Zed", "pw").await.status(),
        StatusCode::OK
    );
    expect_error(
        api(
            &app,
            "PATCH",
            &path,
            Some(&cookie),
            Some(json!({"status": "deleted"})),
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
}

#[tokio::test]
async fn delete_event_removes_index_keeps_originals() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let ev = app
        .seed_event(
            "Alpha",
            "pw",
            &[photo("a.png", RED, RED), photo("sub/b.png", GREEN, GREEN)],
        )
        .await;
    let keep = app
        .seed_event("Beta", "pw", &[photo("c.png", BLUE, BLUE)])
        .await;
    let guest = app.guest_cookie("alpha", "Ann").await;
    let gid = guest_id_of(&app, ev.id, "Ann");
    app.state.guest_mem.set_selfie(gid, vec![1.0; 4]);
    assert_eq!(
        heartbeat(&app, "alpha", &guest, "mine").await,
        StatusCode::NO_CONTENT
    );
    let event_status = |app: &TestApp| {
        let req = Request::get("/e/alpha/api/event")
            .body(Body::empty())
            .unwrap();
        let router = app.public.clone();
        async move { call(&router, req).await.status() }
    };
    assert_eq!(event_status(&app).await, StatusCode::OK);
    pf_indexer::ensure_index_loaded(&app.state.store, &app.state.registry, ev.id).unwrap();
    pf_indexer::ensure_index_loaded(&app.state.store, &app.state.registry, keep.id).unwrap();
    log(
        &app.state.store,
        now(),
        ev.id,
        Some(gid),
        LogKind::Enter,
        json!({}),
    );
    let cache = app.state.cache_dir().join(ev.id.to_string());
    let other_cache = app.state.cache_dir().join(keep.id.to_string());
    assert!(cache.is_dir() && other_cache.is_dir());
    let originals: Vec<PathBuf> = ["a.png", "sub/b.png"]
        .iter()
        .map(|p| Path::new(&ev.photo_dir).join(p))
        .collect();
    let before: Vec<Vec<u8>> = originals
        .iter()
        .map(|p| std::fs::read(p).unwrap())
        .collect();

    let resp = api(
        &app,
        "DELETE",
        &format!("/events/{}", ev.id),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    assert!(!cache.exists(), "cache dir removed");
    assert!(other_cache.is_dir(), "other event's cache kept");
    assert!(app.state.store.get_event(ev.id).unwrap().is_none());
    assert_eq!(
        event_status(&app).await,
        StatusCode::NOT_FOUND,
        "guest /event"
    );
    assert!(app.state.store.list_guests(Some(ev.id)).unwrap().is_empty());
    assert!(app.state.store.list_photo_ids(ev.id).unwrap().is_empty());
    assert!(app.state.registry.get(ev.id).is_none());
    assert!(app.state.registry.get(keep.id).is_some());
    assert!(app.state.presence.active(Instant::now()).is_empty());
    assert!(app.state.guest_mem.selfie(gid).is_none());
    assert_eq!(
        guest_status(&app, "alpha", &guest).await,
        StatusCode::UNAUTHORIZED
    );
    // Originals untouched, byte for byte.
    for (p, bytes) in originals.iter().zip(&before) {
        assert_eq!(&std::fs::read(p).unwrap(), bytes, "{}", p.display());
    }
    expect_error(
        api(
            &app,
            "GET",
            &format!("/events/{}", ev.id),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
    expect_error(
        api(
            &app,
            "DELETE",
            &format!("/events/{}", ev.id),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
    expect_error(
        api(
            &app,
            "POST",
            &format!("/events/{}/index", ev.id),
            Some(&cookie),
            Some(json!({"action": "start"})),
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
}

#[tokio::test]
async fn delete_during_indexing_stops_the_job() {
    let mut app = test_app().await;
    let calls = Arc::new(AtomicUsize::new(0));
    swap_indexer(&mut app, Some(Arc::new(SlowAnalyzer(40, calls.clone()))));
    let cookie = app.admin_cookie().await;
    let dir = new_folder(&app, "big");
    write_pngs(&dir, 30);
    let ev = create_event(&app, &cookie, "Big", &dir).await;
    let id = ev["id"].as_i64().unwrap();
    let path = format!("/events/{id}/index");
    expect_json(
        api(
            &app,
            "POST",
            &path,
            Some(&cookie),
            Some(json!({"action": "start"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    wait_until(|| calls.load(Ordering::SeqCst) >= 1).await;

    // Start requests racing the delete must not bring the job back.
    let racers: Vec<_> = (0..5)
        .map(|_| {
            let local = app.local.clone();
            let cookie = cookie.clone();
            let path = path.clone();
            tokio::spawn(async move {
                call(
                    &local,
                    request(
                        "POST",
                        &path,
                        Some(&cookie),
                        Some(json!({"action": "start"})),
                    ),
                )
                .await
                .status()
            })
        })
        .collect();
    let resp = api(
        &app,
        "DELETE",
        &format!("/events/{id}"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    for r in racers {
        let status = r.await.unwrap();
        assert!(
            status == StatusCode::OK || status == StatusCode::NOT_FOUND,
            "{status}"
        );
    }
    let after = calls.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        calls.load(Ordering::SeqCst),
        after,
        "no worker runs after delete"
    );
    assert!(!app.state.cache_dir().join(id.to_string()).exists());
    assert_eq!(
        app.state.indexer.status(id).state,
        pf_core::api::IndexState::Idle
    );
    assert!(app.state.registry.get(id).is_none());
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        30,
        "originals kept"
    );
}

async fn wait_until(cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// ---------------------------------------------------------------------------------------------
// indexing and photos
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn index_start_runs_to_done_and_reports_errors() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let dir = new_folder(&app, "party");
    write_pngs(&dir, 3);
    std::fs::write(
        dir.join("broken.jpg"),
        b"\xFF\xD8\xFF\xE0\x00\x10JFIF\x00 truncated",
    )
    .unwrap();
    let ev = create_event(&app, &cookie, "Party", &dir).await;
    let id = ev["id"].as_i64().unwrap();
    let idle = expect_json(
        api(
            &app,
            "GET",
            &format!("/events/{id}/index"),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(idle["state"], "idle");

    let st = expect_json(
        api(
            &app,
            "POST",
            &format!("/events/{id}/index"),
            Some(&cookie),
            Some(json!({"action": "start"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(
        ["scanning", "running", "done"].contains(&st["state"].as_str().unwrap()),
        "{st}"
    );
    let done = wait_index(&app, &cookie, id, "done").await;
    assert_eq!(
        (
            done["total"].clone(),
            done["done"].clone(),
            done["errors"].clone()
        ),
        (json!(4), json!(4), json!(1)),
        "{done}"
    );
    assert_eq!(done["faces"], 6);

    let errors = expect_json(
        api(
            &app,
            "GET",
            &format!("/events/{id}/index/errors"),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let errors = errors.as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["rel_path"], "broken.jpg");
    assert!(!errors[0]["message"].as_str().unwrap().is_empty());
    assert!(errors[0]["ts"].as_i64().unwrap() > 0);
    let e = expect_json(
        api(&app, "GET", &format!("/events/{id}"), Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(e["photo_count"], 3);

    // Unknown event / bad action.
    expect_error(
        api(&app, "GET", "/events/999/index", Some(&cookie), None).await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
    expect_error(
        api(&app, "GET", "/events/999/index/errors", Some(&cookie), None).await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
    expect_error(
        api(
            &app,
            "POST",
            &format!("/events/{id}/index"),
            Some(&cookie),
            Some(json!({"action": "explode"})),
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
}

#[tokio::test]
async fn index_start_with_missing_folder_is_422() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let dir = new_folder(&app, "unplugged");
    let ev = create_event(&app, &cookie, "Party", &dir).await;
    let id = ev["id"].as_i64().unwrap();
    std::fs::remove_dir(&dir).unwrap();
    let resp = api(
        &app,
        "POST",
        &format!("/events/{id}/index"),
        Some(&cookie),
        Some(json!({"action": "start"})),
    )
    .await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "folder_not_found").await;
}

#[tokio::test]
async fn index_pause_and_resume() {
    let mut app = test_app().await;
    let calls = Arc::new(AtomicUsize::new(0));
    swap_indexer(&mut app, Some(Arc::new(SlowAnalyzer(30, calls.clone()))));
    let cookie = app.admin_cookie().await;
    let dir = new_folder(&app, "slow");
    write_pngs(&dir, 20);
    let ev = create_event(&app, &cookie, "Slow", &dir).await;
    let id = ev["id"].as_i64().unwrap();
    let path = format!("/events/{id}/index");

    expect_json(
        api(
            &app,
            "POST",
            &path,
            Some(&cookie),
            Some(json!({"action": "start"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    wait_until(|| calls.load(Ordering::SeqCst) >= 2).await;
    let st = expect_json(
        api(
            &app,
            "POST",
            &path,
            Some(&cookie),
            Some(json!({"action": "pause"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(
        ["running", "paused"].contains(&st["state"].as_str().unwrap()),
        "{st}"
    );
    let paused = wait_index(&app, &cookie, id, "paused").await;
    assert!(paused["done"].as_u64().unwrap() < 20, "{paused}");
    assert_eq!(paused["total"], 20);
    let after_pause = calls.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        calls.load(Ordering::SeqCst),
        after_pause,
        "paused means no work"
    );

    expect_json(
        api(
            &app,
            "POST",
            &path,
            Some(&cookie),
            Some(json!({"action": "start"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let done = wait_index(&app, &cookie, id, "done").await;
    assert_eq!(
        (
            done["total"].clone(),
            done["done"].clone(),
            done["errors"].clone()
        ),
        (json!(20), json!(20), json!(0))
    );
    assert_eq!(app.state.store.event_counts(id).unwrap().photos, 20);
    // Pausing an idle event is harmless.
    let st = expect_json(
        api(
            &app,
            "POST",
            &path,
            Some(&cookie),
            Some(json!({"action": "pause"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["state"], "done");
}

#[tokio::test]
async fn index_start_without_models_is_503() {
    let mut app = test_app().await;
    swap_indexer(&mut app, None);
    let cookie = app.admin_cookie().await;
    let dir = new_folder(&app, "party");
    write_pngs(&dir, 1);
    let ev = create_event(&app, &cookie, "Party", &dir).await;
    let resp = api(
        &app,
        "POST",
        &format!("/events/{}/index", ev["id"]),
        Some(&cookie),
        Some(json!({"action": "start"})),
    )
    .await;
    expect_error(resp, StatusCode::SERVICE_UNAVAILABLE, "models_not_ready").await;
}

#[tokio::test]
async fn admin_photo_list_and_thumb() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let ev = app
        .seed_event(
            "Alpha",
            "pw",
            &[
                photo("b.png", RED, GREEN),
                photo("a.png", RED, RED),
                photo("c.png", BLUE, BLUE),
            ],
        )
        .await;
    let other = app
        .seed_event("Beta", "pw", &[photo("x.png", BLUE, BLUE)])
        .await;
    let base = format!("/events/{}/photos", ev.id);

    let page = expect_json(
        api(&app, "GET", &format!("{base}?limit=2"), Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        (items[0]["rel_path"].as_str(), items[1]["rel_path"].as_str()),
        (Some("a.png"), Some("b.png"))
    );
    assert_eq!(
        (
            items[0]["face_count"].clone(),
            items[1]["face_count"].clone()
        ),
        (json!(1), json!(2))
    );
    assert_eq!(
        (page["total"].clone(), page["next_offset"].clone()),
        (json!(3), json!(2))
    );
    let page = expect_json(
        api(
            &app,
            "GET",
            &format!("{base}?offset=2&limit=2"),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["next_offset"], Value::Null);
    let page = expect_json(
        api(&app, "GET", &base, Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 3);
    let page = expect_json(
        api(&app, "GET", &format!("{base}?limit=0"), Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        page["items"].as_array().unwrap().len(),
        1,
        "limit clamps to at least 1"
    );
    expect_error(
        api(
            &app,
            "GET",
            &format!("{base}?limit=-1"),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    expect_error(
        api(&app, "GET", "/events/999/photos", Some(&cookie), None).await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;

    let pid = items_id(&app, ev.id, "a.png");
    let resp = api(
        &app,
        "GET",
        &format!("{base}/{pid}/thumb"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
    let (thumb, _) = pf_indexer::cache_paths(&app.state.cache_dir(), ev.id, pid);
    assert_eq!(body_bytes(resp).await, std::fs::read(&thumb).unwrap());
    // Another event's photo is not reachable through this event.
    let foreign = app.state.store.list_photo_ids(other.id).unwrap()[0];
    expect_error(
        api(
            &app,
            "GET",
            &format!("{base}/{foreign}/thumb"),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
    // A thumbnail missing from the cache.
    std::fs::remove_file(&thumb).unwrap();
    expect_error(
        api(
            &app,
            "GET",
            &format!("{base}/{pid}/thumb"),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
        "file_missing",
    )
    .await;
}

fn items_id(app: &TestApp, event: i64, rel_path: &str) -> i64 {
    app.state
        .store
        .list_photos(event, 0, 100)
        .unwrap()
        .into_iter()
        .find(|p| p.rel_path == rel_path)
        .unwrap()
        .id
}

// ---------------------------------------------------------------------------------------------
// tunnel, live
// ---------------------------------------------------------------------------------------------

async fn wait_tunnel(app: &TestApp, cookie: &str, state: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let st = expect_json(
            api(app, "GET", "/tunnel", Some(cookie), None).await,
            StatusCode::OK,
        )
        .await;
        if st["state"] == state {
            return st;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {state}; last {st}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[test]
fn public_proxy_domain_seeds_only_an_unconfigured_dashboard() {
    let store = Store::open_in_memory().unwrap();
    assert!(super::tunnel::seed_origin(&store, "http://bad.example").is_err());
    super::tunnel::seed_origin(&store, "https://Photos.Example/").unwrap();
    assert_eq!(
        store.get_setting(keys::PERMANENT_URL).unwrap().as_deref(),
        Some("https://photos.example")
    );
    store.set_setting(keys::PERMANENT_URL, "").unwrap();
    super::tunnel::seed_origin(&store, "https://photos.example").unwrap();
    assert_eq!(
        store.get_setting(keys::PERMANENT_URL).unwrap().as_deref(),
        Some("")
    );
}

#[tokio::test]
async fn permanent_origin_survives_status_reads_without_a_quick_tunnel() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    for bad in [
        "http://photos.example.org",
        "https://host.example/path",
        "https://user@host.example",
        "https://quick.trycloudflare.com",
        "https://a.test:65536",
    ] {
        assert_eq!(
            api(
                &app,
                "POST",
                "/tunnel/origin",
                Some(&cookie),
                Some(json!({"origin":bad}))
            )
            .await
            .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    for origin in ["https://Photos.Example.org/", ""] {
        let saved = expect_json(
            api(
                &app,
                "POST",
                "/tunnel/origin",
                Some(&cookie),
                Some(json!({"origin":origin})),
            )
            .await,
            StatusCode::OK,
        )
        .await;
        let read = expect_json(
            api(&app, "GET", "/tunnel", Some(&cookie), None).await,
            StatusCode::OK,
        )
        .await;
        assert_eq!(read, saved);
        assert_eq!(read["state"], "stopped");
        if origin.is_empty() {
            assert!(read.get("permanent_url").is_none());
        } else {
            assert_eq!(read["permanent_url"], "https://photos.example.org");
            api(&app, "POST", "/tunnel/ack", Some(&cookie), None).await;
            assert_eq!(
                app.state
                    .store
                    .get_setting(keys::LAST_SHARED_URL)
                    .unwrap()
                    .as_deref(),
                Some("https://photos.example.org")
            );
        }
    }
}

#[tokio::test]
async fn tunnel_start_status_stop() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let st = expect_json(
        api(&app, "GET", "/tunnel", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        st,
        json!({"state": "stopped", "url": null, "url_changed": false, "error": null, "public_port": app.state.cfg.public_port})
    );

    let st = expect_json(
        api(
            &app,
            "POST",
            "/tunnel",
            Some(&cookie),
            Some(json!({"action": "start"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(
        ["starting", "downloading", "running"].contains(&st["state"].as_str().unwrap()),
        "{st}"
    );
    let st = wait_tunnel(&app, &cookie, "running").await;
    assert_eq!(st["url"], FAKE_URL);
    assert_eq!(st["url_changed"], false);

    let st = expect_json(
        api(
            &app,
            "POST",
            "/tunnel",
            Some(&cookie),
            Some(json!({"action": "stop"})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        st,
        json!({"state": "stopped", "url": null, "url_changed": false, "error": null, "public_port": app.state.cfg.public_port})
    );
}

#[tokio::test]
async fn link_changed_notice_logic() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    // Ack while stopped stores nothing.
    assert_eq!(
        api(&app, "POST", "/tunnel/ack", Some(&cookie), None)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert!(
        app.state
            .store
            .get_setting(keys::LAST_SHARED_URL)
            .unwrap()
            .is_none()
    );

    api(
        &app,
        "POST",
        "/tunnel",
        Some(&cookie),
        Some(json!({"action": "start"})),
    )
    .await;
    let st = wait_tunnel(&app, &cookie, "running").await;
    assert_eq!(st["url_changed"], false, "first URL is not a change");
    assert_eq!(
        api(&app, "POST", "/tunnel/ack", Some(&cookie), None)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.state
            .store
            .get_setting(keys::LAST_SHARED_URL)
            .unwrap()
            .as_deref(),
        Some(FAKE_URL)
    );
    let st = expect_json(
        api(&app, "GET", "/tunnel", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["url_changed"], false);

    app.state
        .store
        .set_setting(keys::LAST_SHARED_URL, "https://old-link.trycloudflare.com")
        .unwrap();
    let st = expect_json(
        api(&app, "GET", "/tunnel", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["url_changed"], true);
    assert_eq!(
        api(&app, "POST", "/tunnel/ack", Some(&cookie), None)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    let st = expect_json(
        api(&app, "GET", "/tunnel", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["url_changed"], false);

    // Stopped: never "changed".
    app.state
        .store
        .set_setting(keys::LAST_SHARED_URL, "https://old-link.trycloudflare.com")
        .unwrap();
    api(
        &app,
        "POST",
        "/tunnel",
        Some(&cookie),
        Some(json!({"action": "stop"})),
    )
    .await;
    let st = expect_json(
        api(&app, "GET", "/tunnel", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(st["url_changed"], false);
}

#[tokio::test]
async fn live_lists_heartbeating_guests_with_bandwidth() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let ev = app.seed_event("Alpha", "pw", &[]).await;
    let st = expect_json(
        api(&app, "GET", "/live", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        st,
        json!({"guests": [], "bandwidth_bps": 0, "selfie_queue": 0})
    );

    // Ann is live through the real heartbeat endpoint; "Gone" beat two minutes ago.
    let ann = app.guest_cookie("alpha", "Ann").await;
    assert_eq!(
        heartbeat(&app, "alpha", &ann, "mine").await,
        StatusCode::NO_CONTENT
    );
    let t = Instant::now();
    if let Some(old) = t.checked_sub(Duration::from_secs(120)) {
        app.state.presence.beat(live_guest(2, ev.id, "Gone"), old);
    }
    app.state.meter.add(50_000, t);
    let st = expect_json(
        api(&app, "GET", "/live", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    let guests = st["guests"].as_array().unwrap();
    assert_eq!(guests.len(), 1, "{st}");
    assert_eq!(guests[0]["name"], "Ann");
    assert_eq!(guests[0]["page"], "mine");
    assert_eq!(guests[0]["country"], "IN");
    assert_eq!(guests[0]["event_name"], "Alpha");
    assert_eq!(guests[0]["device"], pf_services::device_label(IPHONE_UA));
    assert_eq!(guests[0]["guest_id"], guest_id_of(&app, ev.id, "Ann"));
    assert_eq!(st["bandwidth_bps"], 10_000);
    assert_eq!(st["selfie_queue"], 0);
}

// ---------------------------------------------------------------------------------------------
// guests and log
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn guests_list_has_counts_and_device() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let a = app.seed_event("Alpha", "pw", &[]).await;
    let b = app.seed_event("Beta", "pw", &[]).await;
    let ann = add_guest(&app.state.store, a.id, "Ann", Some("ann@example.com"));
    let bob = add_guest(&app.state.store, b.id, "Bob", None);
    let s = &app.state.store;
    let t = now();
    log(
        s,
        t,
        a.id,
        Some(ann),
        LogKind::Search,
        json!({"matches": 3}),
    );
    log(
        s,
        t,
        a.id,
        Some(ann),
        LogKind::Search,
        json!({"matches": 4}),
    );
    log(s, t, a.id, Some(ann), LogKind::View, json!({"photo_id": 1}));
    log(
        s,
        t,
        a.id,
        Some(ann),
        LogKind::Download,
        json!({"photo_id": 1, "mode": "originals"}),
    );
    log(
        s,
        t,
        a.id,
        Some(ann),
        LogKind::Zip,
        json!({"count": 2, "mode": "originals"}),
    );
    log(s, t, b.id, Some(bob), LogKind::View, json!({"photo_id": 9}));

    let list = expect_json(
        api(
            &app,
            "GET",
            &format!("/guests?event_id={}", a.id),
            Some(&cookie),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1);
    let g = &list[0];
    assert_eq!(g["id"], ann);
    assert_eq!(g["event_id"], a.id);
    assert_eq!(g["name"], "Ann");
    assert_eq!(g["email"], "ann@example.com");
    assert_eq!(g["device"], pf_services::device_label(IPHONE_UA));
    assert_ne!(g["device"], "");
    assert_eq!(g["ip"], "203.0.113.9");
    assert_eq!(g["country"], "IN");
    assert_eq!(g["revoked"], false);
    assert_eq!(
        (
            g["searches"].clone(),
            g["views"].clone(),
            g["downloads"].clone()
        ),
        (json!(2), json!(1), json!(2))
    );
    assert!(g["first_seen"].as_i64().unwrap() > 0 && g["last_seen"].as_i64().unwrap() > 0);

    // No event_id: every event ("All events" in the dashboard).
    let all = expect_json(
        api(&app, "GET", "/guests", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    let mut names: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Ann", "Bob"]);
    expect_error(
        api(&app, "GET", "/guests?event_id=abc", Some(&cookie), None).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
}

#[tokio::test]
async fn revoke_guest_ends_session_and_presence() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let ev = app.seed_event("Alpha", "pw", &[]).await;
    let guest = app.guest_cookie("alpha", "Ann").await;
    let other = app.guest_cookie("alpha", "Bob").await;
    let gid = guest_id_of(&app, ev.id, "Ann");
    let bob = guest_id_of(&app, ev.id, "Bob");
    assert_eq!(
        heartbeat(&app, "alpha", &guest, "mine").await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        heartbeat(&app, "alpha", &other, "all").await,
        StatusCode::NO_CONTENT
    );
    app.state.guest_mem.set_selfie(gid, vec![0.5; 4]);
    app.state
        .guest_mem
        .set_allowed(gid, [1].into_iter().collect());
    assert_eq!(guest_status(&app, "alpha", &guest).await, StatusCode::OK);

    assert_eq!(
        api(
            &app,
            "POST",
            &format!("/guests/{gid}/revoke"),
            Some(&cookie),
            None
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        guest_status(&app, "alpha", &guest).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(guest_status(&app, "alpha", &other).await, StatusCode::OK);
    let live: Vec<i64> = app
        .state
        .presence
        .active(Instant::now())
        .iter()
        .map(|g| g.guest_id)
        .collect();
    assert_eq!(live, vec![bob]);
    assert!(app.state.guest_mem.selfie(gid).is_none());
    assert!(!app.state.guest_mem.allowed(gid, 1));
    let list = expect_json(
        api(&app, "GET", "/guests", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    let ann = list
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"] == gid)
        .unwrap()
        .clone();
    assert_eq!(ann["revoked"], true);
    expect_error(
        api(&app, "POST", "/guests/999/revoke", Some(&cookie), None).await,
        StatusCode::NOT_FOUND,
        "not_found",
    )
    .await;
}

/// Event A: 5 rows for Ann, 2 for Bob; event B: 3 rows for Cat. Timestamps 1000..1010.
async fn seed_log(app: &TestApp) -> (i64, i64, i64, i64) {
    let a = app.seed_event("Alpha", "pw", &[]).await;
    let b = app.seed_event("Beta", "pw", &[]).await;
    let s = &app.state.store;
    let ann = add_guest(
        s,
        a.id,
        "=HYPERLINK(\"http://evil\")",
        Some("ann@example.com"),
    );
    let bob = add_guest(s, a.id, "Bob, \"Jr\"", None);
    let cat = add_guest(s, b.id, "Cat", None);
    let mut ts = 1_000;
    for _ in 0..5 {
        ts += 1;
        log(
            s,
            ts,
            a.id,
            Some(ann),
            LogKind::View,
            json!({"photo_id": 7}),
        );
    }
    for _ in 0..2 {
        ts += 1;
        log(
            s,
            ts,
            a.id,
            Some(bob),
            LogKind::Search,
            json!({"matches": 2}),
        );
    }
    for _ in 0..3 {
        ts += 1;
        log(s, ts, b.id, Some(cat), LogKind::Enter, json!({}));
    }
    (a.id, b.id, ann, bob)
}

#[tokio::test]
async fn log_filters_and_pages() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (a, _b, ann, _bob) = seed_log(&app).await;
    let get = |q: String| {
        let app = &app;
        let cookie = cookie.clone();
        async move {
            expect_json(
                api(app, "GET", &format!("/log{q}"), Some(&cookie), None).await,
                StatusCode::OK,
            )
            .await
        }
    };
    let all = get(String::new()).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 10);
    assert_eq!(all["next_offset"], Value::Null);
    let first = &all["items"][0];
    assert_eq!(first["ts"], 1_010, "newest first");
    assert_eq!(first["event_name"], "Beta");
    assert_eq!(first["guest_name"], "Cat");
    assert_eq!(first["kind"], "enter");
    assert_eq!(first["detail"], json!({}));
    assert_eq!(first["device"], pf_services::device_label(IPHONE_UA));
    assert_eq!(first["ip"], "203.0.113.9");

    assert_eq!(
        get(format!("?event_id={a}")).await["items"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
    let annq = get(format!("?event_id={a}&guest_id={ann}")).await;
    assert_eq!(annq["items"].as_array().unwrap().len(), 5);
    assert_eq!(annq["items"][0]["email"], "ann@example.com");
    assert_eq!(annq["items"][0]["detail"], json!({"photo_id": 7}));
    assert_eq!(
        get(format!("?guest_id={ann}")).await["items"]
            .as_array()
            .unwrap()
            .len(),
        5
    );

    let p1 = get("?limit=3".into()).await;
    assert_eq!(p1["items"].as_array().unwrap().len(), 3);
    assert_eq!(p1["next_offset"], 3);
    let p4 = get("?offset=9&limit=3".into()).await;
    assert_eq!(p4["items"].as_array().unwrap().len(), 1);
    assert_eq!(p4["next_offset"], Value::Null);
    let exact = get("?offset=7&limit=3".into()).await;
    assert_eq!(exact["items"].as_array().unwrap().len(), 3);
    assert_eq!(exact["next_offset"], Value::Null, "no empty last page");
    assert_eq!(
        get("?limit=100000".into()).await["items"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
    assert_eq!(
        get("?limit=0".into()).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // The 500 cap.
    for i in 0..600 {
        log(
            &app.state.store,
            2_000 + i,
            a,
            None,
            LogKind::EnterFailed,
            json!({"name": "x"}),
        );
    }
    let big = get("?limit=100000".into()).await;
    assert_eq!(big["items"].as_array().unwrap().len(), 500);
    assert_eq!(big["next_offset"], 500);
    assert_eq!(
        get(String::new()).await["items"].as_array().unwrap().len(),
        100,
        "default 100"
    );
    let no_guest = &big["items"][0];
    assert_eq!(
        (no_guest["guest_id"].clone(), no_guest["guest_name"].clone()),
        (Value::Null, Value::Null)
    );
}

#[tokio::test]
async fn log_people_page_expand_and_export_with_the_same_filters() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (a, b, ann, _) = seed_log(&app).await;
    log(
        &app.state.store,
        2_000,
        a,
        None,
        LogKind::EnterFailed,
        json!({"name": "Mallory"}),
    );
    let get = |path: &'static str, q: String| {
        let (app, cookie) = (&app, cookie.clone());
        async move {
            let resp = api(app, "GET", &format!("{path}{q}"), Some(&cookie), None).await;
            expect_json(resp, StatusCode::OK).await
        }
    };
    let people = get("/log/people", String::new()).await;
    let names: Vec<_> = people["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].clone())
        .collect();
    assert_eq!(
        names,
        [
            Value::Null,
            json!("Cat"),
            json!("Bob, \"Jr\""),
            json!("=HYPERLINK(\"http://evil\")")
        ]
    );
    assert_eq!(people["items"][3]["entries"], 5);
    assert_eq!(people["items"][3]["email"], "ann@example.com");

    let first = get("/log/people", "?limit=3".into()).await;
    assert_eq!(first["next_offset"], 3);
    let last = get("/log/people", "?limit=3&offset=3".into()).await;
    assert_eq!(
        (
            last["items"].as_array().unwrap().len(),
            &last["next_offset"]
        ),
        (1, &Value::Null)
    );

    let mine = get("/log", format!("?person={ann}")).await;
    assert_eq!(mine["items"].as_array().unwrap().len(), 5);
    let shown = get(
        "/log/people",
        format!("?hide_failed=true&kind=enter&event_id={b}"),
    )
    .await;
    assert_eq!(shown["items"].as_array().unwrap().len(), 1);
    expect_error(
        api(&app, "GET", "/log/people?kind=nope", Some(&cookie), None).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    assert_eq!(
        api(&app, "GET", "/log/people", None, None).await.status(),
        StatusCode::UNAUTHORIZED
    );

    let csv = api(&app, "GET", "/log.csv?q=mallory", Some(&cookie), None).await;
    let text = String::from_utf8(body_bytes(csv).await.to_vec()).unwrap();
    assert_eq!(
        text.lines().count(),
        2,
        "the header and the matching row: {text}"
    );
}

#[tokio::test]
async fn log_csv_has_header_and_rows() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let (a, _b, _ann, _bob) = seed_log(&app).await;
    let resp = api(
        &app,
        "GET",
        &format!("/log.csv?event_id={a}"),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    assert_eq!(
        resp.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"photofinder-log.csv\""
    );
    let body = body_bytes(resp).await;
    let text = String::from_utf8(body.to_vec()).unwrap();
    // A UTF-8 BOM first, so Excel on Windows reads non-ASCII names correctly.
    let text = text
        .strip_prefix('\u{feff}')
        .expect("CSV starts with a UTF-8 BOM")
        .to_string();
    assert_eq!(
        text.lines().next().unwrap(),
        "time,event,guest,phone,email,kind,detail,ip,country,device"
    );

    let mut rdr = csv::Reader::from_reader(text.as_bytes());
    let rows: Vec<csv::StringRecord> = rdr.records().map(Result::unwrap).collect();
    assert_eq!(rows.len(), 7, "all rows matching the filter");
    // Newest first: Bob's searches (ts 1007, 1006), then Ann's views.
    assert_eq!(&rows[0][0], "1970-01-01T00:16:47Z");
    assert_eq!(&rows[0][1], "Alpha");
    assert_eq!(&rows[0][2], "Bob, \"Jr\"");
    assert_eq!(&rows[0][3], "");
    assert_eq!(&rows[0][5], "search");
    assert_eq!(
        serde_json::from_str::<Value>(&rows[0][6]).unwrap(),
        json!({"matches": 2})
    );
    assert_eq!(&rows[0][7], "203.0.113.9");
    assert_eq!(&rows[0][8], "IN");
    assert_eq!(&rows[0][9], pf_services::device_label(IPHONE_UA));
    // A guest-chosen name cannot become a spreadsheet formula.
    let ann_row = &rows[2];
    assert_eq!(&ann_row[2], "'=HYPERLINK(\"http://evil\")");
    assert_eq!(&ann_row[4], "ann@example.com");
    assert_eq!(&ann_row[5], "view");

    // No filter: every row.
    let resp = api(&app, "GET", "/log.csv", Some(&cookie), None).await;
    let text = String::from_utf8(body_bytes(resp).await.to_vec()).unwrap();
    let text = text.strip_prefix('\u{feff}').expect("BOM").to_string();
    assert_eq!(
        csv::Reader::from_reader(text.as_bytes()).records().count(),
        10
    );
}

/// Photo names in view/download detail survive CSV export, commas and quotes included.
#[tokio::test]
async fn log_csv_keeps_photo_names_with_commas_and_quotes() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let a = app.seed_event("Alpha", "pw", &[]).await;
    let s = &app.state.store;
    let ann = add_guest(s, a.id, "Ann", None);
    let view = json!({"photo_id": 7, "name": "Smith, \"Jr\" =1.HEIC"});
    let download = json!({"photo_id": 7, "mode": "originals", "name": "Smith, \"Jr\" =1.jpg"});
    log(s, 1_000, a.id, Some(ann), LogKind::View, view.clone());
    log(
        s,
        1_001,
        a.id,
        Some(ann),
        LogKind::Download,
        download.clone(),
    );
    let resp = api(
        &app,
        "GET",
        &format!("/log.csv?event_id={}", a.id),
        Some(&cookie),
        None,
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let text = String::from_utf8(body_bytes(resp).await.to_vec()).unwrap();
    let text = text.strip_prefix('\u{feff}').expect("BOM").to_string();
    let rows: Vec<csv::StringRecord> = csv::Reader::from_reader(text.as_bytes())
        .records()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].len(), 10, "the comma stays inside the detail cell");
    assert_eq!(&rows[0][5], "download");
    assert_eq!(
        serde_json::from_str::<Value>(&rows[0][6]).unwrap(),
        download
    );
    assert_eq!(&rows[1][5], "view");
    assert_eq!(serde_json::from_str::<Value>(&rows[1][6]).unwrap(), view);
}

// ---------------------------------------------------------------------------------------------
// settings, password, models
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn failed_model_switch_keeps_working_analyzer_and_saved_settings() {
    let mut app = test_app().await;
    let blocker = app.dir.path().join("blocked-models");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let cfg = Arc::make_mut(&mut app.state.cfg);
    cfg.fake_analyzer = false;
    cfg.models_dir = blocker;
    app.rebuild_routers();
    let cookie = app.admin_cookie().await;
    let original = app.state.analyzer.get().unwrap();
    let before = crate::config::StoredSettings::load(&app.state.store).unwrap();
    let resp = api(
        &app,
        "PATCH",
        "/settings",
        Some(&cookie),
        Some(json!({"detector_model":"scrfd_2_5g","index_threads":3,"expose_admin":true})),
    )
    .await;
    expect_error(resp, StatusCode::UNPROCESSABLE_ENTITY, "invalid").await;
    assert_eq!(
        crate::config::StoredSettings::load(&app.state.store).unwrap(),
        before
    );
    assert!(Arc::ptr_eq(&original, &app.state.analyzer.get().unwrap()));
}

#[tokio::test]
async fn settings_get_patch_validate() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let s = expect_json(
        api(&app, "GET", "/settings", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(s["port"], 8470);
    assert_eq!(s["data_dir"], path_str(&app.state.cfg.data_dir));
    assert!(Path::new(s["data_dir"].as_str().unwrap()).is_absolute());
    assert_eq!(s["detector_model"], "scrfd_10g");
    assert_eq!(s["index_threads"], crate::config::default_index_threads());
    assert_eq!(s["use_directml"], cfg!(windows));
    assert_eq!(s["expose_admin"], false);

    let patch = |v: Value| api(&app, "PATCH", "/settings", Some(&cookie), Some(v));
    for bad in [
        json!({"port": 80}),
        json!({"port": 1023}),
        json!({"port": 65535}),
        json!({"port": 6000}),
        json!({"port": 5999}),
        json!({"index_threads": 0}),
        json!({"index_threads": 65}),
        json!({"port": 9000, "index_threads": 0}),
    ] {
        expect_error(
            patch(bad.clone()).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
        )
        .await;
    }
    expect_error(
        patch(json!({"detector_model": "huge"})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    assert!(
        app.state.store.get_setting(keys::PORT).unwrap().is_none(),
        "a rejected patch writes nothing"
    );

    let s = expect_json(
        patch(json!({"port": 9000, "index_threads": 64, "detector_model": "scrfd_2_5g", "use_directml": false, "expose_admin": true})).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        s,
        json!({"port": 9000, "data_dir": path_str(&app.state.cfg.data_dir), "detector_model": "scrfd_2_5g",
               "index_threads": 64, "use_directml": false, "expose_admin": true,
               "extra_models": false})
    );
    let again = expect_json(
        api(&app, "GET", "/settings", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(again, s);
    let stored = crate::config::StoredSettings::load(&app.state.store).unwrap();
    assert_eq!(
        (
            stored.port,
            stored.index_threads,
            stored.use_directml,
            stored.expose_admin
        ),
        (9000, 64, false, true)
    );
    assert_eq!(stored.detector_model, DetectorModel::Scrfd2_5g);
    // expose_admin applies at once.
    let resp = call(&app.public, request("GET", "/state", None, None)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let s = expect_json(
        patch(json!({"expose_admin": false, "port": 1024})).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (
            s["expose_admin"].clone(),
            s["port"].clone(),
            s["index_threads"].clone()
        ),
        (json!(false), json!(1024), json!(64))
    );
    assert_eq!(
        call(&app.public, request("GET", "/state", None, None))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    let s = expect_json(
        patch(json!({"port": 65534, "index_threads": 1})).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        (s["port"].clone(), s["index_threads"].clone()),
        (json!(65534), json!(1))
    );
}

/// (401 count, 429 count) of `statuses`; panics on anything else.
fn refused_and_limited(statuses: &[StatusCode]) -> (usize, usize) {
    for s in statuses {
        assert!(
            *s == StatusCode::UNAUTHORIZED || *s == StatusCode::TOO_MANY_REQUESTS,
            "{statuses:?}"
        );
    }
    let refused = statuses
        .iter()
        .filter(|s| **s == StatusCode::UNAUTHORIZED)
        .count();
    (refused, statuses.len() - refused)
}

#[tokio::test]
async fn concurrent_wrong_admin_logins_respect_the_limit() {
    let app = test_app().await;
    app.state
        .store
        .set_setting(keys::EXPOSE_ADMIN, "true")
        .unwrap();
    let attempt = |ip: &'static str, password: &'static str| {
        let mut req = request("POST", "/login", None, Some(json!({"password": password})));
        req.headers_mut()
            .insert("cf-connecting-ip", ip.parse().unwrap());
        call(&app.public, req)
    };
    let statuses: Vec<StatusCode> =
        futures_util::future::join_all((0..30).map(|_| attempt("198.51.100.40", "guess")))
            .await
            .iter()
            .map(|r| r.status())
            .collect();
    assert_eq!(refused_and_limited(&statuses), (10, 20), "{statuses:?}");
    // The right password from another address still works.
    assert_eq!(
        attempt("198.51.100.41", ADMIN_PASSWORD).await.status(),
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn concurrent_wrong_current_passwords_respect_the_limit() {
    let app = test_app().await;
    let mine = app.admin_cookie().await;
    let attempts = (0..25).map(|_| {
        api(
            &app,
            "POST",
            "/settings/password",
            Some(&mine),
            Some(json!({"current": "wrong", "new": "brand-new-pw"})),
        )
    });
    let statuses: Vec<StatusCode> = futures_util::future::join_all(attempts)
        .await
        .iter()
        .map(|r| r.status())
        .collect();
    assert_eq!(refused_and_limited(&statuses), (10, 15), "{statuses:?}");
}

#[tokio::test]
async fn change_admin_password_invalidates_other_sessions() {
    let app = test_app().await;
    let mine = app.admin_cookie().await;
    let other = app.admin_cookie().await;
    let change = |body: Value| api(&app, "POST", "/settings/password", Some(&mine), Some(body));

    expect_error(
        change(json!({"current": "wrong", "new": "brand-new-pw"})).await,
        StatusCode::UNAUTHORIZED,
        "wrong_password",
    )
    .await;
    expect_error(
        change(json!({"current": ADMIN_PASSWORD, "new": "short"})).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid",
    )
    .await;
    // Neither attempt changed anything.
    assert_eq!(
        api(&app, "GET", "/settings", Some(&other), None)
            .await
            .status(),
        StatusCode::OK
    );

    assert_eq!(
        change(json!({"current": ADMIN_PASSWORD, "new": "brand-new-pw"}))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        api(&app, "GET", "/settings", Some(&mine), None)
            .await
            .status(),
        StatusCode::OK,
        "this session stays"
    );
    expect_error(
        api(&app, "GET", "/settings", Some(&other), None).await,
        StatusCode::UNAUTHORIZED,
        "unauthorized",
    )
    .await;
    expect_error(
        api(
            &app,
            "POST",
            "/login",
            None,
            Some(json!({"password": ADMIN_PASSWORD})),
        )
        .await,
        StatusCode::UNAUTHORIZED,
        "wrong_password",
    )
    .await;
    assert_eq!(
        api(
            &app,
            "POST",
            "/login",
            None,
            Some(json!({"password": "brand-new-pw"}))
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    let hash = app
        .state
        .store
        .get_setting(keys::ADMIN_PASSWORD_HASH)
        .unwrap()
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));
}

#[tokio::test]
async fn models_status_is_ready_in_tests() {
    let app = test_app().await;
    let cookie = app.admin_cookie().await;
    let m = expect_json(
        api(&app, "GET", "/models", Some(&cookie), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(m["state"], "ready");
    assert_eq!(m["provider"], "fake");
    assert_eq!(m["error"], Value::Null);
}

mod drive;
mod exclusion;
