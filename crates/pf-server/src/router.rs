//! Routes, layers, the two listeners and startup.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, oneshot};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Extension, serve};
use axum_extra::extract::cookie::Key;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{StreamExt, stream::FuturesUnordered};
use pf_core::config::THUMB_BATCH_CONTENT_TYPE;
use pf_core::{Error, Result};
use pf_store::Store;
use pf_tunnel::TunnelManager;
use tokio::net::TcpListener;
use tower_http::compression::predicate::NotForContentType;
use tower_http::compression::{CompressionLayer, DefaultPredicate, Predicate};
use tower_http::trace::TraceLayer;

use crate::client::TrustPrivateProxy;
use crate::config::{ServerConfig, StoredSettings, Surface, keys};
use crate::error::{ApiError, db};
use crate::models_task::{ExtrasJob, ModelsJob, load_extras, load_models};
use crate::state::AppState;
use crate::{admin, assets, counting, guest, inflight};

/// Largest request body accepted (selfie uploads are capped lower by their handler).
pub const MAX_REQUEST_BYTES: usize = 12 * 1024 * 1024;
/// How long in-flight requests get to finish after Ctrl+C.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// The app for one listener. `Surface::Local` serves admin and guest; `Surface::Public` serves
/// guest only, with every `/admin` path answering 404 unless the `expose_admin` setting is on
/// (checked on every request).
pub fn build_router(state: AppState, surface: Surface) -> Router {
    let mut routes = Router::new()
        .nest("/e/{slug}/api", guest::router())
        .nest("/s/{slug}/api", guest::folder_router())
        .route("/s/{slug}", get(assets::guest_index))
        .route("/s/{slug}/", get(assets::guest_index))
        .nest("/admin/api", admin::router(surface))
        .route("/e/{slug}", get(add_slash))
        .route("/e/{slug}/", get(assets::guest_index))
        .route("/_g/{*path}", get(assets::guest_asset))
        .route("/admin", get(|| async { Redirect::permanent("/admin/") }))
        .route("/admin/", get(assets::admin_index))
        .route("/admin/assets/{*path}", get(assets::admin_asset));
    if surface == Surface::Local {
        routes = routes.route(
            "/",
            get(|| async { (StatusCode::FOUND, [(header::LOCATION, "/admin/")]) }),
        );
    }
    let routes = routes
        .fallback(|| async { ApiError::not_found() })
        .with_state(state.clone());
    apply_layers(routes, state, surface)
}

/// Body limit, compression, guest byte counting, on the public listener the in-flight count
/// (see [`inflight`]) and the admin gate, the `Surface` and [`TrustPrivateProxy`] extensions and
/// request tracing (outermost).
fn apply_layers(routes: Router, state: AppState, surface: Surface) -> Router {
    let trust_private = TrustPrivateProxy(state.cfg.trust_private_proxy);
    let mut app = routes
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        .layer(
            CompressionLayer::new().compress_when(
                // Stored zips and thumbnail batches of JPEGs do not shrink; images are already
                // skipped by default.
                DefaultPredicate::new()
                    .and(NotForContentType::const_new("application/zip"))
                    .and(NotForContentType::const_new(THUMB_BATCH_CONTENT_TYPE)),
            ),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            counting::count_guest_bytes,
        ));
    if surface == Surface::Public {
        app = app
            .layer(middleware::from_fn_with_state(
                state.clone(),
                inflight::admit,
            ))
            .layer(middleware::from_fn_with_state(state, public_admin_gate));
    }
    app.layer(Extension(surface))
        .layer(Extension(trust_private))
        .layer(middleware::map_response(security_headers))
        .layer(TraceLayer::new_for_http().make_span_with(|request: &Request| {
            tracing::debug_span!("request", method = %request.method(), path = request.uri().path())
        }))
}

/// On every response: no MIME sniffing, no Referer (guest URLs name the event), and no
/// framing by other sites (clickjacking the dashboard or the guest page).
async fn security_headers(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
    ] {
        h.entry(name)
            .or_insert(header::HeaderValue::from_static(value));
    }
    resp
}

/// `/e/{slug}` → 308 `/e/{slug}/`, the guest page's canonical URL (its cookie path is `/e/{slug}`).
async fn add_slash(Path(slug): Path<String>) -> Redirect {
    use std::fmt::Write as _;
    // The path parameter arrives percent-decoded: encode it again for the Location header.
    let mut location = String::from("/e/");
    for b in slug.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            location.push(char::from(b));
        } else {
            let _ = write!(location, "%{b:02X}");
        }
    }
    location.push('/');
    Redirect::permanent(&location)
}

fn is_admin_path(path: &str) -> bool {
    path == "/admin" || path.starts_with("/admin/")
}

/// On the public listener, `/admin` paths exist only while `expose_admin` is `true`.
async fn public_admin_gate(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if is_admin_path(req.uri().path()) {
        let exposed = db(&state, |s| s.get_setting(keys::EXPOSE_ADMIN)).await;
        match exposed {
            Ok(Some(v)) if v.trim() == "true" => {}
            Ok(_) => return ApiError::not_found().into_response(),
            Err(e) => return e.into_response(),
        }
    }
    next.run(req).await
}

/// Loads the cookie signing key, creating (64 random bytes, base64) and storing it on first run.
fn load_cookie_key(store: &Store) -> Result<Key> {
    if let Some(stored) = store.get_setting(keys::COOKIE_KEY)?
        && let Ok(bytes) = STANDARD.decode(stored.trim())
        && bytes.len() >= 64
    {
        return Ok(Key::from(&bytes));
    }
    let bytes: [u8; 64] = rand::random();
    store.set_setting(keys::COOKIE_KEY, &STANDARD.encode(bytes))?;
    Ok(Key::from(&bytes))
}

pub(crate) struct LivePorts {
    pub fixed: bool,
    current: AtomicU16,
    pub switch: Arc<Mutex<()>>,
    pub changes: mpsc::Sender<PortChange>,
}

impl LivePorts {
    pub fn dashboard(&self) -> u16 {
        self.current.load(Ordering::Relaxed)
    }
}

pub(crate) struct PortChange {
    pub local: TcpListener,
    pub public: TcpListener,
    pub applied: oneshot::Sender<()>,
}

type ListenerTask = tokio::task::JoinHandle<std::io::Result<()>>;

struct Listeners {
    local: ListenerTask,
    public: ListenerTask,
    draining: FuturesUnordered<ListenerTask>,
}

impl Listeners {
    fn replace(&mut self, local: ListenerTask, public: ListenerTask) {
        self.draining
            .push(std::mem::replace(&mut self.local, local));
        self.draining
            .push(std::mem::replace(&mut self.public, public));
    }

    async fn finish(mut self) {
        self.draining.push(self.local);
        self.draining.push(self.public);
        let _ = tokio::time::timeout(SHUTDOWN_GRACE, async {
            while self.draining.next().await.is_some() {}
        })
        .await;
    }
}

pub(crate) async fn bind(ip: std::net::IpAddr, port: u16) -> Result<TcpListener> {
    TcpListener::bind(SocketAddr::new(ip, port))
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied => Error::Invalid(
                format!("Port {port} is already in use. Start with --port <other>."),
            ),
            _ => Error::Invalid(format!("Cannot listen on {ip}:{port}: {e}")),
        })
}

/// Opens `url` in the default browser; failures are only logged.
fn open_in_browser(url: &str) {
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = result {
        tracing::warn!("could not open a browser: {e}");
    }
}

/// Starts photofinder and serves until Ctrl+C.
///
/// Creates `data_dir`, opens `photofinder.db`, loads or creates the cookie key, reads the stored
/// settings (command-line values win), binds both listeners (failing with a clear message if a
/// port is taken), starts loading the face models (and the extra models when they are switched
/// on) in the background, prints the URLs and opens the dashboard. On Ctrl+C the tunnel is stopped and in-flight requests get a few seconds.
pub async fn run(mut cfg: ServerConfig) -> Result<()> {
    std::fs::create_dir_all(&cfg.data_dir)?;
    cfg.data_dir = std::path::absolute(&cfg.data_dir)?;
    cfg.models_dir = std::path::absolute(&cfg.models_dir)?;
    let store = Store::open(&cfg.data_dir.join("photofinder.db"))?;
    if let Ok(url) = std::env::var("PHOTOFINDER_PUBLIC_URL") {
        admin::tunnel::seed_origin(&store, &url)?;
    }
    let cookie_key = load_cookie_key(&store)?;
    let settings = StoredSettings::load(&store)?;
    let fixed = cfg.port != 0 || cfg.public_port != 0;
    if cfg.port == 0 {
        cfg.port = settings.port;
    }
    if cfg.public_port == 0 {
        cfg.public_port = cfg.port.checked_add(1).ok_or_else(|| {
            Error::Invalid(format!(
                "Port {} leaves no room for the guest port (port + 1). Start with --port <other>.",
                cfg.port
            ))
        })?;
    }

    let local = bind(cfg.bind, cfg.port).await?;
    let public = bind(cfg.bind, cfg.public_port).await?;

    let threads = settings.index_threads as usize;
    let tunnel = TunnelManager::new(cfg.data_dir.join("bin"));
    let (changes, mut requests) = mpsc::channel(1);
    let ports = Arc::new(LivePorts {
        fixed,
        current: AtomicU16::new(cfg.port),
        switch: Arc::default(),
        changes,
    });
    let mut state = AppState::new(cfg.clone(), store, cookie_key, tunnel, threads);
    state.ports = Some(ports.clone());
    state.start_expiry();

    if cfg.gallery_only {
        println!("Gallery-only mode: model loading, photo processing and selfie search are off.");
    } else {
        tokio::spawn(load_models(ModelsJob {
            slot: state.analyzer.clone(),
            tracker: state.models.clone(),
            models_dir: cfg.models_dir.clone(),
            fake: cfg.fake_analyzer,
            detector: settings.detector_model,
            use_directml: settings.use_directml,
            threads,
        }));
        if settings.extra_models {
            tokio::spawn(load_extras(ExtrasJob {
                slot: state.grader.clone(),
                tracker: state.extras.clone(),
                models_dir: cfg.models_dir.clone(),
                fake: cfg.fake_analyzer,
                threads,
            }));
        }
    }
    let admin_url = format!("http://localhost:{}/admin/", cfg.port);
    println!(
        "{} {}",
        pf_core::config::APP_NAME,
        env!("CARGO_PKG_VERSION")
    );
    println!("Admin:  {admin_url}");
    println!("Guests: http://localhost:{}/e/<event>/", cfg.public_port);
    println!("Data:   {}", cfg.data_dir.display());
    println!("Close this window or press Ctrl+C to stop.");

    #[cfg(windows)]
    let tray_stop = std::sync::Arc::new(tokio::sync::Notify::new());
    #[cfg(windows)]
    let _tray = if cfg.open_browser || cfg.start_in_tray {
        Some(tray::start(ports.clone(), tray_stop.clone()).map_err(|e| {
            std::io::Error::other(format!(
                "Cannot start the Windows tray: {e}. Run with --no-open for console mode."
            ))
        })?)
    } else {
        None
    };
    #[cfg(windows)]
    if crate::startup::available(&state)
        && let Err(e) = crate::startup::initialize(&cfg)
    {
        tracing::warn!("Could not configure startup at sign-in: {e}");
    }
    #[cfg(windows)]
    let quit = tray_stop.notified();
    #[cfg(not(windows))]
    let quit = std::future::pending::<()>();

    let (stop_tx, _) = tokio::sync::watch::channel(());
    let serve_on = |listener: TcpListener, surface: Surface| {
        let app = build_router(state.clone(), surface);
        let mut stop = stop_tx.subscribe();
        tokio::spawn(async move {
            serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = stop.changed().await;
            })
            .await
        })
    };
    let mut listeners = Listeners {
        local: serve_on(local, Surface::Local),
        public: serve_on(public, Surface::Public),
        draining: FuturesUnordered::new(),
    };

    if cfg.open_browser {
        open_in_browser(&admin_url);
    }

    let shutdown = shutdown_signal();
    tokio::pin!(shutdown, quit);
    loop {
        tokio::select! {
            () = &mut shutdown => break,
            () = &mut quit => break,
            r = &mut listeners.local => return listener_stopped(r),
            r = &mut listeners.public => return listener_stopped(r),
            Some(result) = listeners.draining.next(), if !listeners.draining.is_empty() => {
                if let Err(e) = listener_stopped(result) {
                    tracing::warn!("Retired listener failed: {e}");
                }
            }
            Some(change) = requests.recv() => {
                let port = change.local.local_addr()?.port();
                // Drain existing responses, including the PATCH that requested this switch.
                stop_tx.send_replace(());
                listeners.replace(
                    serve_on(change.local, Surface::Local),
                    serve_on(change.public, Surface::Public),
                );
                ports.current.store(port, Ordering::Relaxed);
                let _ = change.applied.send(());
                tracing::info!("Dashboard moved to port {port}, guests to {}", port + 1);
            }
        }
    }
    requests.close();
    println!("Stopping...");
    state.tunnel.stop().await;
    stop_tx.send_replace(());
    listeners.finish().await;
    Ok(())
}

/// Waits for Ctrl+C or, on Windows, for the console window being closed (the README's way to
/// stop the app), the user logging off or the PC shutting down; on Unix also for SIGTERM
/// (`docker stop`). Windows ends the process about 5 s after a close event, which is enough to
/// stop the tunnel. cloudflared also dies with the process if this never runs
/// (`pf_tunnel` puts it in a kill-on-close job).
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::warn!("cannot listen for Ctrl+C: {e}");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(windows)]
    let other = async {
        use tokio::signal::windows;
        let (Ok(mut close), Ok(mut logoff), Ok(mut shutdown), Ok(mut brk)) = (
            windows::ctrl_close(),
            windows::ctrl_logoff(),
            windows::ctrl_shutdown(),
            windows::ctrl_break(),
        ) else {
            tracing::warn!("cannot listen for the console window closing");
            return std::future::pending::<()>().await;
        };
        tokio::select! {
            _ = close.recv() => {}
            _ = logoff.recv() => {}
            _ = shutdown.recv() => {}
            _ = brk.recv() => {}
        }
    };
    #[cfg(unix)]
    let other = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                term.recv().await;
            }
            Err(e) => {
                tracing::warn!("cannot listen for SIGTERM: {e}");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(any(windows, unix)))]
    let other = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = other => {}
    }
}

/// A listener stopped without Ctrl+C.
fn listener_stopped(
    r: std::result::Result<std::io::Result<()>, tokio::task::JoinError>,
) -> Result<()> {
    match r {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(Error::Io(e)),
        Err(e) => Err(Error::Invalid(format!("server task failed: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{body_bytes, call, test_app};
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn shutdown_waits_for_retired_listeners_with_one_shared_deadline() {
        let listener = |seconds| {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(seconds)).await;
                Ok(())
            })
        };
        for (public, local, expected) in [(4, 2, Duration::from_secs(4)), (2, 8, SHUTDOWN_GRACE)] {
            let mut listeners = Listeners {
                local: listener(0),
                public: listener(public),
                draining: FuturesUnordered::new(),
            };
            listeners.replace(listener(local), listener(0));
            listeners.replace(listener(0), listener(0));
            let start = tokio::time::Instant::now();
            listeners.finish().await;
            assert_eq!(start.elapsed(), expected);
        }
    }

    async fn get(router: &Router, uri: &str) -> axum::response::Response {
        call(router, Request::get(uri).body(Body::empty()).unwrap()).await
    }

    #[tokio::test]
    async fn every_response_has_the_security_headers() {
        let app = test_app().await;
        for (router, uri) in [
            (&app.local, "/admin/"),
            (&app.local, "/admin/api/state"),
            (&app.public, "/e/nope/"),
            (&app.public, "/e/nope/api/event"),
            (&app.public, "/admin/"),
        ] {
            let resp = get(router, uri).await;
            let h = resp.headers();
            assert_eq!(h["x-content-type-options"], "nosniff", "{uri}");
            assert_eq!(h["referrer-policy"], "no-referrer", "{uri}");
            assert_eq!(h["x-frame-options"], "DENY", "{uri}");
            assert_eq!(
                h["content-security-policy"], "frame-ancestors 'none'",
                "{uri}"
            );
        }
    }

    #[tokio::test]
    async fn local_root_redirects_to_admin() {
        let app = test_app().await;
        let resp = get(&app.local, "/").await;
        assert_eq!(resp.status(), StatusCode::FOUND);
        assert_eq!(resp.headers()[header::LOCATION], "/admin/");
        let resp = get(&app.local, "/admin").await;
        assert_eq!(resp.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(resp.headers()[header::LOCATION], "/admin/");
    }

    #[tokio::test]
    async fn public_root_is_404() {
        let app = test_app().await;
        assert_eq!(get(&app.public, "/").await.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            get(&app.public, "/nope").await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn public_surface_hides_admin_by_default() {
        let app = test_app().await;
        for uri in [
            "/admin",
            "/admin/",
            "/admin/api/state",
            "/admin/assets/app.js",
        ] {
            assert_eq!(
                get(&app.public, uri).await.status(),
                StatusCode::NOT_FOUND,
                "{uri}"
            );
        }
        // The local listener always serves the dashboard.
        assert_eq!(get(&app.local, "/admin/").await.status(), StatusCode::OK);
        // Guest pages still work on the public listener.
        assert_eq!(get(&app.public, "/e/x/").await.status(), StatusCode::OK);

        app.state.store.set_setting("expose_admin", "true").unwrap();
        assert_eq!(get(&app.public, "/admin/").await.status(), StatusCode::OK);
        assert_eq!(
            get(&app.public, "/admin/assets/app.js").await.status(),
            StatusCode::OK
        );
        // Read per request: turning it off hides it again without a restart.
        app.state
            .store
            .set_setting("expose_admin", "false")
            .unwrap();
        assert_eq!(
            get(&app.public, "/admin/").await.status(),
            StatusCode::NOT_FOUND
        );
        // Paths that merely start with "admin" are not admin paths.
        assert_eq!(
            get(&app.public, "/administrator").await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn guest_page_served_for_any_slug_with_no_cache() {
        let app = test_app().await;
        for router in [&app.local, &app.public] {
            let resp = get(router, "/e/anything/").await;
            assert_eq!(resp.status(), StatusCode::OK);
            assert!(
                resp.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .starts_with("text/html")
            );
            assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-cache");
            let body = body_bytes(resp).await;
            assert!(String::from_utf8_lossy(&body).contains("photofinder test fixture"));

            let resp = get(router, "/e/anything").await;
            assert_eq!(resp.status(), StatusCode::PERMANENT_REDIRECT);
            assert_eq!(resp.headers()[header::LOCATION], "/e/anything/");
        }
        let resp = get(&app.local, "/admin/").await;
        assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-cache");
    }

    #[tokio::test]
    async fn hashed_assets_are_immutable() {
        let app = test_app().await;
        for uri in ["/_g/assets/app.js", "/admin/assets/app.js"] {
            let resp = get(&app.local, uri).await;
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
            assert_eq!(
                resp.headers()[header::CACHE_CONTROL],
                "public, max-age=31536000, immutable"
            );
            assert!(
                resp.headers()[header::CONTENT_TYPE]
                    .to_str()
                    .unwrap()
                    .contains("javascript")
            );
        }
        assert_eq!(
            get(&app.local, "/_g/assets/missing.js").await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(&app.local, "/_g/assets/../index.html").await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn response_bytes_feed_bandwidth_meter() {
        let app = test_app().await;
        let before = app.state.meter.total();
        let resp = get(&app.public, "/_g/assets/app.js").await;
        let len = body_bytes(resp).await.len() as u64;
        assert!(len > 0);
        assert_eq!(app.state.meter.total(), before + len);

        let resp = get(&app.public, "/e/x/").await;
        let len2 = body_bytes(resp).await.len() as u64;
        assert_eq!(app.state.meter.total(), before + len + len2);

        // Admin traffic is not guest bandwidth.
        let resp = get(&app.local, "/admin/").await;
        body_bytes(resp).await;
        assert_eq!(app.state.meter.total(), before + len + len2);
    }

    #[tokio::test]
    async fn compresses_text_but_not_zips() {
        let app = test_app().await;
        let r = Router::new()
            .route(
                "/e/{slug}/api/text",
                axum::routing::get(|| async {
                    ([(header::CONTENT_TYPE, "text/plain")], "x".repeat(4096))
                }),
            )
            .route(
                "/e/{slug}/api/zip",
                axum::routing::get(|| async {
                    (
                        [(header::CONTENT_TYPE, "application/zip")],
                        "x".repeat(4096),
                    )
                }),
            )
            .route(
                "/e/{slug}/api/thumbs",
                axum::routing::get(|| async {
                    (
                        [(
                            header::CONTENT_TYPE,
                            pf_core::config::THUMB_BATCH_CONTENT_TYPE,
                        )],
                        "x".repeat(4096),
                    )
                }),
            )
            .with_state(app.state.clone());
        let r = apply_layers(r, app.state.clone(), Surface::Public);
        let gz = |uri: &str| {
            Request::get(uri)
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap()
        };
        let resp = call(&r, gz("/e/x/api/text")).await;
        assert_eq!(resp.headers()[header::CONTENT_ENCODING], "gzip");
        let resp = call(&r, gz("/e/x/api/zip")).await;
        assert!(resp.headers().get(header::CONTENT_ENCODING).is_none());
        // Thumbnail batches are JPEGs in a frame: not worth compressing.
        let resp = call(&r, gz("/e/x/api/thumbs")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get(header::CONTENT_ENCODING).is_none());
    }

    #[tokio::test]
    async fn request_body_limit_is_12_mb() {
        use axum::routing::post;
        let app = test_app().await;
        let r = Router::new()
            .route(
                "/e/{slug}/api/upload",
                post(|b: axum::body::Bytes| async move { b.len().to_string() }),
            )
            .with_state(app.state.clone());
        let r = apply_layers(r, app.state.clone(), Surface::Local);
        let ok = call(
            &r,
            Request::post("/e/x/api/upload")
                .body(Body::from(vec![0u8; 11 * 1024 * 1024]))
                .unwrap(),
        )
        .await;
        assert_eq!(ok.status(), StatusCode::OK);
        let too_big = call(
            &r,
            Request::post("/e/x/api/upload")
                .body(Body::from(vec![0u8; 13 * 1024 * 1024]))
                .unwrap(),
        )
        .await;
        assert_eq!(too_big.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    fn cfg_for(dir: &std::path::Path, port: u16) -> ServerConfig {
        ServerConfig {
            data_dir: dir.join("data"),
            models_dir: dir.join("data").join("models"),
            bind: std::net::IpAddr::from([127, 0, 0, 1]),
            port,
            public_port: 0,
            open_browser: false,
            start_in_tray: false,
            gallery_only: false,
            fake_analyzer: true,
            trust_private_proxy: false,
        }
    }

    #[tokio::test]
    async fn run_fails_clearly_when_port_taken() {
        let dir = tempfile::tempdir().unwrap();
        // Local port taken.
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        let err = tokio::time::timeout(Duration::from_secs(20), run(cfg_for(dir.path(), port)))
            .await
            .expect("run must fail fast")
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("already in use"), "{msg}");
        assert!(msg.contains(&port.to_string()), "{msg}");
        assert!(dir.path().join("data").join("photofinder.db").exists());

        // Public port (port + 1) taken.
        let held2 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let public = held2.local_addr().unwrap().port();
        let err = tokio::time::timeout(
            Duration::from_secs(20),
            run(cfg_for(dir.path(), public - 1)),
        )
        .await
        .expect("run must fail fast")
        .unwrap_err();
        assert!(err.to_string().contains("already in use"), "{err}");
        drop((held, held2));
    }

    #[tokio::test]
    async fn run_persists_cookie_key_and_uses_stored_port() {
        let dir = tempfile::tempdir().unwrap();
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        {
            std::fs::create_dir_all(dir.path().join("data")).unwrap();
            let store = Store::open(&dir.path().join("data").join("photofinder.db")).unwrap();
            store.set_setting("port", &port.to_string()).unwrap();
        }
        // Port 0 on the command line means "use the stored setting".
        let err = run(cfg_for(dir.path(), 0)).await.unwrap_err();
        assert!(err.to_string().contains(&port.to_string()), "{err}");
        let store = Store::open(&dir.path().join("data").join("photofinder.db")).unwrap();
        let key = store.get_setting("cookie_key").unwrap().unwrap();
        drop(store);
        let _ = run(cfg_for(dir.path(), 0)).await;
        let store = Store::open(&dir.path().join("data").join("photofinder.db")).unwrap();
        assert_eq!(store.get_setting("cookie_key").unwrap().unwrap(), key);
        drop(held);
    }
}

#[cfg(windows)]
#[path = "tray.rs"]
mod tray;
