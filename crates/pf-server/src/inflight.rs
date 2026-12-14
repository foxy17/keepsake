//! Tunnel budget mode: keeps the built-in quick tunnel under Cloudflare's request cap.
//!
//! A quick tunnel refuses every request past [`TUNNEL_INFLIGHT_CAP`] in flight, page loads
//! included. [`admit`] counts the guest requests in flight on the public listener (a request
//! counts until its response body has been sent or dropped) and, only while the quick tunnel is
//! running, turns image requests away with a short retry time once [`TUNNEL_INFLIGHT_SOFT`] are
//! in flight, so the remaining slots stay free for pages and API calls. In that mode a guest may
//! also stream only one zip at a time ([`InFlight::try_zip`]). A named tunnel, a reverse proxy,
//! the LAN and the local listener are never limited.
//!
//! cloudflared connects to the public listener from loopback, so only requests whose TCP peer is
//! loopback are counted or limited (see [`TunnelBudget`]). LAN guests reaching the public port
//! directly (`--bind 0.0.0.0`) bypass all of it. The peer comes from the connection, never from
//! a header.
//!
//! The count is what this server is answering, not what Cloudflare counts against its cap: hyper
//! takes a small or medium body into its write buffer at once, and cloudflared and Cloudflare's
//! edge buffer the rest, so a response stops counting long before a slow phone has it.
//! cloudflared's own `cloudflared_tunnel_concurrent_requests_per_tunnel` gauge behaves the same
//! (on a real quick tunnel, 20 downloads throttled to 20 kB/s took 50 s to drain while the gauge
//! read 0 after the first second), so it is no better a measure and is not used.

use std::collections::HashSet;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::connect_info::MockConnectInfo;
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{Extensions, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http_body::{Frame, SizeHint};
use pf_core::config::TUNNEL_INFLIGHT_SOFT;
use pf_core::types::GuestId;
use pf_tunnel::TunnelState;

use crate::config::Surface;
use crate::counting::is_guest_path;
use crate::error::ApiError;
use crate::state::AppState;

/// Width of one peak bucket.
const BUCKET_SECS: u64 = 10;
/// Six buckets: the last minute.
const BUCKETS: usize = 6;
/// At most one "turned away" log line per this long.
const LOG_EVERY: Duration = Duration::from_secs(60);
/// What a guest whose thumbnail or preview was turned away is told.
const BUSY_MESSAGE: &str = "Lots of guests are here right now. Please try again in a moment.";

/// Guest requests in flight on the public listener, their recent peak, and the guests with a
/// zip streaming.
pub struct InFlight {
    count: AtomicUsize,
    /// Where bucket numbers start.
    epoch: Instant,
    /// `(bucket number, highest count seen in it)`, indexed by bucket number modulo
    /// [`BUCKETS`].
    peaks: Mutex<[(u64, usize); BUCKETS]>,
    zips: Mutex<HashSet<GuestId>>,
    refusals: Mutex<Refusals>,
}

/// Requests turned away since the last log line, and when that line was written.
#[derive(Default)]
struct Refusals {
    since_line: u64,
    last_line: Option<Instant>,
}

/// Locks `m`, carrying on with the data if a panicking thread poisoned it (every value guarded
/// here is valid at all times).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl InFlight {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            count: AtomicUsize::new(0),
            epoch: Instant::now(),
            peaks: Mutex::new([(0, 0); BUCKETS]),
            zips: Mutex::new(HashSet::new()),
            refusals: Mutex::new(Refusals::default()),
        })
    }

    /// Guest requests in flight on the public listener right now.
    pub fn current(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    /// The highest count in the last minute (never below the count right now).
    pub fn peak(&self, now: Instant) -> usize {
        let bucket = self.bucket(now);
        let seen = lock(&self.peaks)
            .iter()
            .filter(|(b, _)| *b <= bucket && bucket - *b < BUCKETS as u64)
            .map(|(_, max)| *max)
            .max()
            .unwrap_or(0);
        seen.max(self.current())
    }

    /// Counts one request until the guard is dropped.
    pub fn enter(self: &Arc<Self>) -> InFlightGuard {
        let count = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        self.note(count, Instant::now());
        InFlightGuard(self.clone())
    }

    /// Marks `guest` as downloading a zip until the permit is dropped. `None` when that guest
    /// already has one streaming. There is no limit across guests.
    pub fn try_zip(self: &Arc<Self>, guest: GuestId) -> Option<ZipPermit> {
        lock(&self.zips).insert(guest).then(|| ZipPermit {
            inflight: self.clone(),
            guest,
        })
    }

    fn bucket(&self, t: Instant) -> u64 {
        t.saturating_duration_since(self.epoch).as_secs() / BUCKET_SECS
    }

    /// Records that `count` requests were in flight at `t`.
    fn note(&self, count: usize, t: Instant) {
        let bucket = self.bucket(t);
        let mut peaks = lock(&self.peaks);
        let slot = &mut peaks[(bucket % BUCKETS as u64) as usize];
        if slot.0 != bucket {
            *slot = (bucket, 0);
        }
        slot.1 = slot.1.max(count);
    }

    /// Counts one request turned away; logs on the first and then at most once a minute.
    fn refused(&self, now: Instant) {
        let mut r = lock(&self.refusals);
        r.since_line += 1;
        if r.last_line
            .is_some_and(|t| now.duration_since(t) < LOG_EVERY)
        {
            return;
        }
        tracing::warn!(
            "free link busy: turned away {} image request(s) since the last report \
             (peak {} in flight in the last minute)",
            r.since_line,
            self.peak(now),
        );
        r.since_line = 0;
        r.last_line = Some(now);
    }
}

/// One request in flight; dropping it ends the count.
pub struct InFlightGuard(Arc<InFlight>);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.count.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One guest's zip download; dropping it lets that guest start another.
pub struct ZipPermit {
    inflight: Arc<InFlight>,
    guest: GuestId,
}

impl Drop for ZipPermit {
    fn drop(&mut self) {
        lock(&self.inflight.zips).remove(&self.guest);
    }
}

/// True on the public listener while the built-in quick tunnel is running.
pub fn budget_applies(state: &AppState, surface: Surface) -> bool {
    surface == Surface::Public && matches!(state.tunnel.state(), TunnelState::Running { .. })
}

/// GET of a thumbnail, a thumbnail batch, a preview or the cover. `path` has no query string.
pub fn is_deferrable(method: &Method, path: &str) -> bool {
    if method != Method::GET {
        return false;
    }
    let Some((slug, rest)) = path
        .strip_prefix("/e/")
        .or_else(|| path.strip_prefix("/s/"))
        .and_then(|rest| rest.split_once('/'))
    else {
        return false;
    };
    let Some(api) = rest.strip_prefix("api/").filter(|_| !slug.is_empty()) else {
        return false;
    };
    match api {
        "thumbs" | "cover" => true,
        _ => api
            .strip_prefix("photos/")
            .and_then(|p| p.split_once('/'))
            .is_some_and(|(id, image)| !id.is_empty() && matches!(image, "thumb" | "preview")),
    }
}

/// Whether tunnel budget mode applies to this request: it came through the built-in quick tunnel
/// ([`budget_applies`] to its `Surface`, and its TCP peer is loopback).
pub struct TunnelBudget(pub bool);

impl FromRequestParts<AppState> for TunnelBudget {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Infallible> {
        let surface = parts.extensions.get::<Surface>().copied();
        let applies = surface.is_some_and(|s| budget_applies(state, s));
        Ok(Self(applies && loopback_peer(&parts.extensions)))
    }
}

/// Whether the request's TCP peer is loopback, as cloudflared's connections to the public
/// listener are. Read from the connection (`ConnectInfo`), never from a header. A request without
/// connection info (only test routers that set none) counts as loopback, as in
/// [`crate::ClientInfo`].
pub(crate) fn loopback_peer(extensions: &Extensions) -> bool {
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0)
        .or_else(|| extensions.get::<MockConnectInfo<SocketAddr>>().map(|c| c.0));
    peer.is_none_or(|addr| addr.ip().to_canonical().is_loopback())
}

/// Middleware for the public listener: counts guest requests from a loopback peer (the tunnel)
/// until their response body is done, and in tunnel budget mode answers their image requests 429
/// `busy` (retry in 1 to 3 s) while [`TUNNEL_INFLIGHT_SOFT`] or more are in flight, without
/// running the handler. Requests from other peers pass straight through.
pub async fn admit(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if !is_guest_path(path) || !loopback_peer(req.extensions()) {
        return next.run(req).await;
    }
    let inflight = &state.inflight;
    if inflight.current() >= TUNNEL_INFLIGHT_SOFT
        && is_deferrable(req.method(), path)
        && budget_applies(&state, Surface::Public)
    {
        inflight.refused(Instant::now());
        let retry_after = rand::random_range(1..=3u32);
        return ApiError::busy(BUSY_MESSAGE, retry_after).into_response();
    }
    let guard = inflight.enter();
    let resp = next.run(req).await;
    let (parts, body) = resp.into_parts();
    let body = Body::new(Guarded {
        inner: body,
        guard: Some(guard),
    });
    Response::from_parts(parts, body)
}

/// A response body that keeps its request counted until it has ended or been dropped. Size
/// hint and end of stream come from the inner body, so `Content-Length` is kept.
struct Guarded {
    inner: Body,
    guard: Option<InFlightGuard>,
}

impl HttpBody for Guarded {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        if matches!(polled, Poll::Ready(None | Some(Err(_)))) {
            self.guard = None;
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{SeedPhoto, TestApp, body_bytes, body_json, call, test_app};
    use axum::Router;
    use axum::http::{Request, StatusCode, header};
    use axum::routing::get;
    use http_body_util::BodyExt;

    /// The "Alpha" event with one photo, a guest cookie and that photo's id.
    async fn alpha() -> (TestApp, String, i64) {
        let app = test_app().await;
        let ev = app
            .seed_event(
                "Alpha",
                "alpha",
                &[SeedPhoto {
                    rel_path: "r1.png",
                    left: [255, 0, 0],
                    right: [255, 0, 0],
                }],
            )
            .await;
        let cookie = app.guest_cookie("alpha", "Asha").await;
        let id = app.state.store.list_photo_ids(ev.id).unwrap()[0];
        (app, cookie, id)
    }

    async fn get_with(router: &Router, uri: &str, cookie: &str) -> Response {
        let req = Request::get(uri)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        call(router, req).await
    }

    async fn start_tunnel(app: &TestApp) {
        app.state
            .tunnel
            .start(app.state.cfg.public_port)
            .await
            .unwrap();
    }

    fn hold(app: &TestApp, n: usize) -> Vec<InFlightGuard> {
        (0..n).map(|_| app.state.inflight.enter()).collect()
    }

    #[tokio::test]
    async fn counts_until_the_body_is_dropped() {
        let app = test_app().await;
        let chunks = || {
            let items: Vec<Result<Bytes, std::io::Error>> =
                vec![Ok("abc".into()), Ok("def".into())];
            Body::from_stream(futures_util::stream::iter(items))
        };
        let r = Router::new()
            .route("/e/x/streamed", get(move || async move { chunks() }))
            .route("/e/x/sized", get(|| async { "hello" }))
            .layer(axum::middleware::from_fn_with_state(
                app.state.clone(),
                admit,
            ));
        let inflight = &app.state.inflight;
        let req = |uri: &str| Request::get(uri).body(Body::empty()).unwrap();

        // Read to the end.
        let resp = call(&r, req("/e/x/streamed")).await;
        assert_eq!(inflight.current(), 1, "counted while the body is unsent");
        assert_eq!(body_bytes(resp).await, "abcdef");
        assert_eq!(inflight.current(), 0);

        // Ended, though the body itself is still held.
        let mut body = call(&r, req("/e/x/streamed")).await.into_body();
        while let Some(frame) = body.frame().await {
            frame.unwrap();
            assert_eq!(inflight.current(), 1);
        }
        assert_eq!(inflight.current(), 0);
        drop(body);

        // Dropped unread.
        let resp = call(&r, req("/e/x/streamed")).await;
        assert_eq!(inflight.current(), 1);
        drop(resp);
        assert_eq!(inflight.current(), 0);

        // A known-size body keeps its size (and so its Content-Length).
        let resp = call(&r, req("/e/x/sized")).await;
        assert_eq!(resp.body().size_hint().exact(), Some(5));
        assert_eq!(inflight.current(), 1);
        drop(resp);
        assert_eq!(inflight.current(), 0);

        // Other paths are not guest requests and are not counted.
        let r = Router::new()
            .route("/admin/x", get(|| async { "x" }))
            .layer(axum::middleware::from_fn_with_state(
                app.state.clone(),
                admit,
            ));
        let resp = call(&r, req("/admin/x")).await;
        assert_eq!(inflight.current(), 0);
        drop(resp);
    }

    async fn assert_busy(resp: Response, what: &str) {
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS, "{what}");
        let header: u32 = resp.headers()[header::RETRY_AFTER]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let body = body_json(resp).await;
        assert_eq!(body["error"], "busy", "{what}");
        assert_eq!(body["message"], BUSY_MESSAGE, "{what}");
        let secs = body["retry_after_secs"].as_u64().unwrap();
        assert!((1..=3).contains(&secs), "{what}: {secs}");
        assert_eq!(u64::from(header), secs, "{what}");
    }

    #[tokio::test]
    async fn turns_images_away_at_the_soft_limit() {
        let (app, cookie, id) = alpha().await;
        start_tunnel(&app).await;
        let mut guards = hold(&app, TUNNEL_INFLIGHT_SOFT);

        for uri in [
            format!("/e/alpha/api/photos/{id}/thumb"),
            format!("/e/alpha/api/photos/{id}/preview"),
            "/e/alpha/api/cover".into(),
            "/e/alpha/api/cover?size=phone".into(),
            "/e/alpha/api/thumbs?ids=1".into(),
        ] {
            assert_busy(get_with(&app.public, &uri, &cookie).await, &uri).await;
        }
        assert_eq!(app.state.inflight.current(), TUNNEL_INFLIGHT_SOFT);

        // Pages, assets and API calls still get through.
        for uri in ["/e/x/", "/_g/assets/app.js", "/e/alpha/api/event"] {
            let resp = get_with(&app.public, uri, &cookie).await;
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
        }
        let beat = Request::post("/e/alpha/api/heartbeat")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"page":"all"}"#))
            .unwrap();
        assert_eq!(
            call(&app.public, beat).await.status(),
            StatusCode::NO_CONTENT
        );

        guards.pop();
        let thumb = format!("/e/alpha/api/photos/{id}/thumb");
        let resp = get_with(&app.public, &thumb, &cookie).await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn no_limit_without_the_quick_tunnel_or_on_the_local_listener() {
        let (app, cookie, id) = alpha().await;
        let _guards = hold(&app, TUNNEL_INFLIGHT_SOFT + 10);
        let thumb = format!("/e/alpha/api/photos/{id}/thumb");

        let resp = get_with(&app.public, &thumb, &cookie).await;
        assert_eq!(resp.status(), StatusCode::OK, "tunnel stopped");

        start_tunnel(&app).await;
        let resp = get_with(&app.local, &thumb, &cookie).await;
        assert_eq!(resp.status(), StatusCode::OK, "local listener");
        let resp = get_with(&app.public, &thumb, &cookie).await;
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS, "public");
    }

    /// `--bind 0.0.0.0`: a LAN guest reaches the public port directly, not through cloudflared.
    #[tokio::test]
    async fn lan_guests_are_neither_counted_nor_limited() {
        let (app, cookie, id) = alpha().await;
        start_tunnel(&app).await;
        let _guards = hold(&app, TUNNEL_INFLIGHT_SOFT);
        let lan = crate::router::build_router(app.state.clone(), Surface::Public).layer(
            MockConnectInfo(SocketAddr::from(([192, 168, 1, 20], 50_000))),
        );
        let thumb = format!("/e/alpha/api/photos/{id}/thumb");
        let resp = get_with(&lan, &thumb, &cookie).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            app.state.inflight.current(),
            TUNNEL_INFLIGHT_SOFT,
            "not counted while its body is unsent"
        );
        drop(resp);
        // The same request through the tunnel (loopback peer) is turned away.
        assert_busy(get_with(&app.public, &thumb, &cookie).await, "tunnel").await;
    }

    #[test]
    fn only_loopback_peers_are_tunnel_traffic() {
        let with_peer = |addr: SocketAddr| {
            let mut ext = Extensions::new();
            ext.insert(ConnectInfo(addr));
            loopback_peer(&ext)
        };
        assert!(with_peer(SocketAddr::from(([127, 0, 0, 1], 1))));
        assert!(with_peer("[::1]:1".parse().unwrap()));
        assert!(with_peer("[::ffff:127.0.0.1]:1".parse().unwrap()));
        assert!(!with_peer(SocketAddr::from(([192, 168, 1, 20], 1))));
        assert!(!with_peer("[fe80::1]:1".parse().unwrap()));
        // The real connection wins over a test mock.
        let mut ext = Extensions::new();
        ext.insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 5], 1))));
        ext.insert(MockConnectInfo(SocketAddr::from(([127, 0, 0, 1], 1))));
        assert!(!loopback_peer(&ext));
        // Only test routers that set no connection info get here.
        assert!(loopback_peer(&Extensions::new()), "no connection info");
    }

    #[test]
    fn deferrable_paths() {
        let get = Method::GET;
        for (method, path, want) in [
            (&get, "/e/x/api/photos/5/thumb", true),
            (&get, "/e/x/api/photos/5/preview", true),
            (&get, "/e/x/api/thumbs", true),
            (&get, "/e/x/api/cover", true),
            (&get, "/e/x/api/photos/5/download", false),
            (&Method::POST, "/e/x/api/zip", false),
            (&get, "/e/x/api/zip", false),
            (&Method::POST, "/e/x/api/thumbs", false),
            (&Method::HEAD, "/e/x/api/cover", false),
            (&get, "/e/x/api/event", false),
            (&get, "/e/x/api/photos", false),
            (&get, "/e/x/api/photos//thumb", false),
            (&get, "/e/x/api/photos/5/thumb/x", false),
            (&get, "/e/x/api/photo-ids", false),
            (&get, "/e/x/", false),
            (&get, "/e//api/cover", false),
            (&get, "/_g/assets/app.js", false),
            (&get, "/admin/api/live", false),
            (&get, "/e/x/api/heartbeat", false),
        ] {
            assert_eq!(is_deferrable(method, path), want, "{method} {path}");
        }
    }

    #[test]
    fn peak_is_the_highest_of_the_last_minute() {
        let inflight = InFlight::new();
        let t = Instant::now();
        let s = Duration::from_secs;
        assert_eq!(inflight.peak(t), 0);
        inflight.note(40, t);
        inflight.note(5, t + s(20));
        assert_eq!(inflight.peak(t + s(30)), 40);
        inflight.note(7, t + s(90));
        assert_eq!(inflight.peak(t + s(100)), 7, "40 and 5 are gone");
        assert_eq!(inflight.peak(t + s(200)), 0);

        // Never below what is in flight now.
        let _g = inflight.enter();
        assert_eq!(inflight.peak(Instant::now() + s(300)), 1);
    }

    #[test]
    fn one_zip_per_guest() {
        let inflight = InFlight::new();
        let a = inflight.try_zip(1).unwrap();
        assert!(inflight.try_zip(1).is_none());
        let _b = inflight.try_zip(2).unwrap();
        drop(a);
        assert!(inflight.try_zip(1).is_some());
    }
}
