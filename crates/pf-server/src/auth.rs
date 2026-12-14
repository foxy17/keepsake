//! Session tokens, cookies, password hashing and the session extractors.
//!
//! A session token is 32 random bytes, base64url. The cookie carries the token (signed with the
//! app's cookie key); the database stores only SHA-256 of the token string.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex as StdMutex};

use axum::extract::FromRequestParts;
use axum::extract::{OptionalFromRequestParts, RawPathParams};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum_extra::extract::cookie::{Cookie, SameSite, SignedCookieJar};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use pf_core::api::EventStatus;
use pf_core::config::ADMIN_SESSION_DAYS;
use pf_store::{EventRow, GuestRow};
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedMutexGuard, Semaphore};

use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

pub const GUEST_COOKIE: &str = "pf_guest";
pub const ADMIN_COOKIE: &str = "pf_admin";
/// Browser lifetime of the guest cookie; the server-side session lasts until revoked.
const GUEST_COOKIE_DAYS: i64 = 30;

/// A fresh session token and the SHA-256 of the token string (what the database stores).
pub fn new_token() -> (String, [u8; 32]) {
    let bytes: [u8; 32] = rand::random();
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let hash = token_hash(&token);
    (token, hash)
}

/// SHA-256 of a token string.
pub fn token_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// `pf_guest=<token>; Path=/e/<slug>; HttpOnly; SameSite=Lax` (+ `Secure` over HTTPS).
/// Add it to a [`SignedCookieJar`] so it gets signed.
pub fn guest_cookie(slug: &str, token: String, https: bool) -> Cookie<'static> {
    Cookie::build((GUEST_COOKIE, token))
        .path(format!("/e/{slug}"))
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(https)
        .max_age(time::Duration::days(GUEST_COOKIE_DAYS))
        .build()
}

/// `pf_admin=<token>; Path=/admin; HttpOnly; SameSite=Strict` (+ `Secure` over HTTPS).
pub fn admin_cookie(token: String, https: bool) -> Cookie<'static> {
    Cookie::build((ADMIN_COOKIE, token))
        .path("/admin")
        .http_only(true)
        .same_site(SameSite::Strict)
        .secure(https)
        .max_age(time::Duration::days(ADMIN_SESSION_DAYS))
        .build()
}

/// Argon2id with the crate defaults, on the blocking pool.
pub async fn hash_password(pw: String) -> ApiResult<String> {
    use argon2::{Argon2, PasswordHasher};
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(pw.as_bytes())
            .map(|h| h.to_string())
            .map_err(ApiError::internal)
    })
    .await
    .map_err(ApiError::internal)?
}

/// Explicit opt-out marker. Empty or malformed hashes still fail authentication.
pub(crate) const PASSWORDLESS: &str = "guest-access-without-password";

/// False for a wrong password or an unparseable hash.
pub async fn verify_password(pw: String, hash: String) -> bool {
    use argon2::{Argon2, PasswordVerifier};
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .verify_password(pw.as_bytes(), hash.as_str())
            .is_ok()
    })
    .await
    .unwrap_or(false)
}

/// At most this many Argon2 verifications run at once (each takes ~19 MiB and a core).
static VERIFY_SLOTS: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(std::thread::available_parallelism().map_or(4, |n| n.get())));

/// `verify_password` behind [`VERIFY_SLOTS`], so a burst of attempts queues instead of
/// allocating memory for every request at once. Used by every password check that a client
/// can repeat (guest enter, admin login, admin password change).
pub(crate) async fn verify_limited(password: String, hash: String) -> bool {
    let Ok(_slot) = VERIFY_SLOTS.acquire().await else {
        return false;
    };
    verify_password(password, hash).await
}

type KeyLocks = StdMutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>;

/// One async lock per rate-limit key; entries are removed when nobody holds or waits on them.
static ATTEMPT_LOCKS: LazyLock<KeyLocks> = LazyLock::new(KeyLocks::default);

/// Serializes password attempts for one rate-limit key (for example `pw:{ip}:{event}` or
/// `admin:{ip}`) from the limit check to the failure count, so parallel guesses cannot all
/// pass the check before any of them is counted. Other keys are not affected.
pub(crate) struct AttemptLock {
    key: String,
    lock: Arc<tokio::sync::Mutex<()>>,
    guard: Option<OwnedMutexGuard<()>>,
}

impl AttemptLock {
    pub(crate) async fn acquire(key: &str) -> Self {
        let lock = ATTEMPT_LOCKS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(key.to_owned())
            .or_default()
            .clone();
        let guard = lock.clone().lock_owned().await;
        AttemptLock {
            key: key.to_owned(),
            lock,
            guard: Some(guard),
        }
    }
}

impl Drop for AttemptLock {
    fn drop(&mut self) {
        self.guard.take();
        let mut locks = ATTEMPT_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
        // Clones are only made under the map lock: 2 means the map and us, nobody waiting.
        if Arc::strong_count(&self.lock) == 2 {
            locks.remove(&self.key);
        }
    }
}

/// The token in a signed cookie, if the cookie is present and its signature checks out.
fn signed_token(parts: &Parts, state: &AppState, name: &str) -> Option<String> {
    SignedCookieJar::from_headers(&parts.headers, state.cookie_key.clone())
        .get(name)
        .map(|c| c.value().to_owned())
}

/// 401 `signed_out`: the host signed this guest out (revoked the session).
fn signed_out() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "signed_out",
        "The host signed you out. Contact the host if you need access again.",
    )
}

/// 401 `password_changed`: the event password changed since this guest entered.
fn password_changed() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "password_changed",
        "The event password changed. Ask the host for the new password.",
    )
}

/// A valid guest session for the `{slug}` event in the request path.
///
/// Rejects with 401 unless the `pf_guest` cookie is correctly signed, names a guest of this
/// event, the guest is not revoked and the event password has not changed since the guest
/// entered. The code is `unauthorized` for a missing, tampered or unknown cookie and for a
/// cookie of another event; a cookie of this event gets `signed_out` (revoked by the host) or
/// `password_changed` (stale password version) instead. 403 `event_closed` when the event is
/// closed, then 410 `event_expired` when its link has expired (checked on every request, so
/// extending the link brings the session back). `Option<GuestSession>` yields `None` instead of
/// those rejections.
#[derive(Clone, Debug)]
pub struct GuestSession {
    pub folder_id: Option<i64>,
    pub guest: GuestRow,
    pub event: EventRow,
}

// A folder cookie must never authenticate on the event route or another folder.
pub(crate) fn folder_session_hash(folder: i64, token: &str) -> [u8; 32] {
    token_hash(&format!("folder:{folder}:{token}"))
}

async fn path_slug(parts: &mut Parts, state: &AppState) -> Option<String> {
    let params = RawPathParams::from_request_parts(parts, state).await.ok()?;
    params
        .iter()
        .find(|(k, _)| *k == "slug")
        .map(|(_, v)| v.to_owned())
}

impl FromRequestParts<AppState> for GuestSession {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let slug = path_slug(parts, state)
            .await
            .ok_or_else(ApiError::unauthorized)?;
        let token = signed_token(parts, state, GUEST_COOKIE).ok_or_else(ApiError::unauthorized)?;
        let folder_route = parts
            .extensions
            .get::<crate::guest::FolderRoute>()
            .is_some();
        let Some((guest, event, folder_id)) = db(state, move |s| {
            if folder_route {
                let Some((id, event, _)) = s.folder_by_token(&slug)? else {
                    return Ok(None);
                };
                let hash = folder_session_hash(id, &token);
                Ok(Some((
                    s.find_guest_by_token(&hash)?,
                    s.get_event(event)?,
                    Some(id),
                )))
            } else {
                Ok(Some((
                    s.find_guest_by_token(&token_hash(&token))?,
                    s.get_event_by_slug(&slug)?,
                    None,
                )))
            }
        })
        .await?
        else {
            return Err(crate::guest::folder_unavailable());
        };
        let (Some(guest), Some(event)) = (guest, event) else {
            return Err(ApiError::unauthorized());
        };
        // Another event's cookie learns nothing about that event: the generic answer.
        if guest.event_id != event.id {
            return Err(ApiError::unauthorized());
        }
        // A verified session of this event is told why it ended. A host sign-out wins when
        // both happened, since the new password alone is what the host would hand out.
        if guest.revoked_at.is_some() {
            return Err(signed_out());
        }
        if guest.password_version != event.password_version {
            return Err(password_changed());
        }
        if event.status == EventStatus::Closed {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "event_closed",
                "This event is closed.",
            ));
        }
        // After Closed, so a closed event still says so; a Locked one keeps its sessions until
        // the link expires.
        if crate::expiry::link_expired(&event, now()) {
            return Err(crate::expiry::expired_error());
        }
        state.guest_mem.touch(guest.id, std::time::Instant::now());
        Ok(GuestSession {
            guest,
            event,
            folder_id,
        })
    }
}

impl OptionalFromRequestParts<AppState> for GuestSession {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Option<Self>> {
        optional(<Self as FromRequestParts<AppState>>::from_request_parts(parts, state).await)
    }
}

/// A valid, unexpired admin session (401 `unauthorized` otherwise). `token_hash` identifies the
/// session, e.g. to log it out or keep it when other sessions are dropped.
#[derive(Clone, Debug)]
pub struct AdminSession {
    pub token_hash: [u8; 32],
}

impl FromRequestParts<AppState> for AdminSession {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let token = signed_token(parts, state, ADMIN_COOKIE).ok_or_else(ApiError::unauthorized)?;
        let hash = token_hash(&token);
        let t = now();
        if db(state, move |s| s.admin_session_valid(&hash, t)).await? {
            Ok(AdminSession { token_hash: hash })
        } else {
            Err(ApiError::unauthorized())
        }
    }
}

impl OptionalFromRequestParts<AppState> for AdminSession {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Option<Self>> {
        optional(<Self as FromRequestParts<AppState>>::from_request_parts(parts, state).await)
    }
}

/// Auth failures (401/403) become `None`; server errors stay errors.
fn optional<T>(r: ApiResult<T>) -> ApiResult<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.status().is_client_error() => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expiry::test_times::set_expiry;
    use crate::testing::{SeedPhoto, TestApp, body_json, call, test_app};
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use axum::routing::get;
    use pf_store::EventUpdate;

    const RED: [u8; 3] = [255, 0, 0];

    fn probe(app: &TestApp) -> Router {
        Router::new()
            .route(
                "/e/{slug}/api/probe",
                get(|s: GuestSession| async move { s.guest.name }),
            )
            .route(
                "/e/{slug}/api/photos/{id}/probe",
                get(|s: GuestSession| async move { format!("{}@{}", s.guest.name, s.event.slug) }),
            )
            .route(
                "/e/{slug}/api/maybe",
                get(|s: Option<GuestSession>| async move {
                    s.map(|s| s.guest.name).unwrap_or_else(|| "none".into())
                }),
            )
            .route(
                "/admin/api/probe",
                get(|s: AdminSession| async move { format!("{}", s.token_hash.len()) }),
            )
            .route(
                "/admin/api/maybe",
                get(|s: Option<AdminSession>| async move { s.is_some().to_string() }),
            )
            .with_state(app.state.clone())
    }

    async fn get_with(router: &Router, uri: &str, cookie: Option<&str>) -> (StatusCode, String) {
        let mut req = Request::get(uri);
        if let Some(c) = cookie {
            req = req.header("cookie", c);
        }
        let resp = call(router, req.body(Body::empty()).unwrap()).await;
        let status = resp.status();
        let body = crate::testing::body_bytes(resp).await;
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// The JSON body of a request that must be refused with 401.
    async fn refused(router: &Router, uri: &str, cookie: &str) -> serde_json::Value {
        let resp = call(
            router,
            Request::get(uri)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{uri}");
        body_json(resp).await
    }

    async fn seeded(app: &TestApp, name: &str) -> EventRow {
        app.seed_event(
            name,
            "pw",
            &[SeedPhoto {
                rel_path: "a.png",
                left: RED,
                right: RED,
            }],
        )
        .await
    }

    #[tokio::test]
    async fn guest_session_accepts_valid_cookie() {
        let app = test_app().await;
        let ev = seeded(&app, "Alpha").await;
        let cookie = app.guest_cookie(&ev.slug, "Asha").await;
        let r = probe(&app);
        let (s, body) = get_with(&r, &format!("/e/{}/api/probe", ev.slug), Some(&cookie)).await;
        assert_eq!((s, body.as_str()), (StatusCode::OK, "Asha"));
        // Works when the route has more path parameters than the slug.
        let (s, body) = get_with(
            &r,
            &format!("/e/{}/api/photos/7/probe", ev.slug),
            Some(&cookie),
        )
        .await;
        assert_eq!((s, body), (StatusCode::OK, format!("Asha@{}", ev.slug)));
        let (s, body) = get_with(&r, &format!("/e/{}/api/maybe", ev.slug), Some(&cookie)).await;
        assert_eq!((s, body.as_str()), (StatusCode::OK, "Asha"));
    }

    #[tokio::test]
    async fn guest_session_rejects_tampered_cookie() {
        let app = test_app().await;
        let ev = seeded(&app, "Alpha").await;
        let cookie = app.guest_cookie(&ev.slug, "Asha").await;
        let mut tampered: Vec<char> = cookie.chars().collect();
        let last = tampered.len() - 1;
        tampered[last] = if tampered[last] == 'A' { 'B' } else { 'A' };
        let tampered: String = tampered.into_iter().collect();

        let r = probe(&app);
        let uri = format!("/e/{}/api/probe", ev.slug);
        let resp = call(
            &r,
            Request::get(&uri)
                .header("cookie", &tampered)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body_json(resp).await["error"], "unauthorized");
        let (s, _) = get_with(&r, &uri, None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (s, body) = get_with(&r, &format!("/e/{}/api/maybe", ev.slug), Some(&tampered)).await;
        assert_eq!((s, body.as_str()), (StatusCode::OK, "none"));
    }

    #[tokio::test]
    async fn guest_session_is_event_scoped() {
        let app = test_app().await;
        let a = seeded(&app, "Alpha").await;
        let b = seeded(&app, "Beta").await;
        let cookie_a = app.guest_cookie(&a.slug, "Asha").await;
        let r = probe(&app);
        let (s, _) = get_with(&r, &format!("/e/{}/api/probe", b.slug), Some(&cookie_a)).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let (s, _) = get_with(&r, "/e/nope/api/probe", Some(&cookie_a)).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        let a_uri = format!("/e/{}/api/probe", a.slug);
        let (s, _) = get_with(&r, &a_uri, Some(&cookie_a)).await;
        assert_eq!(s, StatusCode::OK);

        // A signed-out cookie of event A says nothing about why when sent to another event.
        let gid = app.state.store.list_guests(Some(a.id)).unwrap()[0].guest.id;
        app.state.store.revoke_guest(gid, now()).unwrap();
        let b_uri = format!("/e/{}/api/probe", b.slug);
        assert_eq!(
            refused(&r, &b_uri, &cookie_a).await["error"],
            "unauthorized"
        );
        assert_eq!(
            refused(&r, "/e/nope/api/probe", &cookie_a).await["error"],
            "unauthorized"
        );
        assert_eq!(refused(&r, &a_uri, &cookie_a).await["error"], "signed_out");
        // A signed token with no session behind it stays generic too.
        let (token, _) = new_token();
        let unknown = app.sign_cookie(guest_cookie(&a.slug, token, false));
        assert_eq!(refused(&r, &a_uri, &unknown).await["error"], "unauthorized");
    }

    #[tokio::test]
    async fn guest_session_rejects_revoked_and_stale_password_version() {
        let app = test_app().await;
        let ev = seeded(&app, "Alpha").await;
        let r = probe(&app);
        let uri = format!("/e/{}/api/probe", ev.slug);

        let revoked = app.guest_cookie(&ev.slug, "Revoked").await;
        let guest = app.state.store.list_guests(Some(ev.id)).unwrap();
        let id = guest
            .iter()
            .find(|g| g.guest.name == "Revoked")
            .unwrap()
            .guest
            .id;
        app.state.store.revoke_guest(id, now()).unwrap();
        let body = refused(&r, &uri, &revoked).await;
        assert_eq!(body["error"], "signed_out");
        assert_eq!(
            body["message"],
            "The host signed you out. Contact the host if you need access again."
        );

        let stale = app.guest_cookie(&ev.slug, "Stale").await;
        assert_eq!(get_with(&r, &uri, Some(&stale)).await.0, StatusCode::OK);
        app.state
            .store
            .update_event(
                ev.id,
                EventUpdate {
                    password_hash: Some(hash_password("new-pw".into()).await.unwrap()),
                    ..Default::default()
                },
            )
            .unwrap();
        let body = refused(&r, &uri, &stale).await;
        assert_eq!(body["error"], "password_changed");
        assert_eq!(
            body["message"],
            "The event password changed. Ask the host for the new password."
        );
        // Revoked and stale at once: the host sign-out is what the guest needs to know.
        assert_eq!(refused(&r, &uri, &revoked).await["error"], "signed_out");
        // Both are plain "no session" for the optional extractor.
        let (s, body) = get_with(&r, &format!("/e/{}/api/maybe", ev.slug), Some(&stale)).await;
        assert_eq!((s, body.as_str()), (StatusCode::OK, "none"));
        let fresh = app.guest_cookie(&ev.slug, "Fresh").await;
        assert_eq!(get_with(&r, &uri, Some(&fresh)).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn guest_session_closed_event_is_403() {
        let app = test_app().await;
        let ev = seeded(&app, "Alpha").await;
        let cookie = app.guest_cookie(&ev.slug, "Asha").await;
        app.state
            .store
            .update_event(
                ev.id,
                EventUpdate {
                    status: Some(EventStatus::Closed),
                    ..Default::default()
                },
            )
            .unwrap();
        let r = probe(&app);
        let resp = call(
            &r,
            Request::get(format!("/e/{}/api/probe", ev.slug))
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_json(resp).await["error"], "event_closed");
        let (s, body) = get_with(&r, &format!("/e/{}/api/maybe", ev.slug), Some(&cookie)).await;
        assert_eq!((s, body.as_str()), (StatusCode::OK, "none"));

        // Locked events keep existing sessions.
        app.state
            .store
            .update_event(
                ev.id,
                EventUpdate {
                    status: Some(EventStatus::Locked),
                    ..Default::default()
                },
            )
            .unwrap();
        let (s, _) = get_with(&r, &format!("/e/{}/api/probe", ev.slug), Some(&cookie)).await;
        assert_eq!(s, StatusCode::OK);
    }

    fn set_status(app: &TestApp, ev: &EventRow, status: EventStatus) {
        let u = EventUpdate {
            status: Some(status),
            ..Default::default()
        };
        app.state.store.update_event(ev.id, u).unwrap();
    }

    /// Status and JSON body of a probe request.
    async fn probe_json(r: &Router, uri: &str, cookie: &str) -> (StatusCode, serde_json::Value) {
        let req = Request::get(uri).header("cookie", cookie);
        let resp = call(r, req.body(Body::empty()).unwrap()).await;
        (resp.status(), body_json(resp).await)
    }

    #[tokio::test]
    async fn an_expired_link_is_410_for_sessions() {
        let app = test_app().await;
        let ev = seeded(&app, "Alpha").await;
        let cookie = app.guest_cookie(&ev.slug, "Asha").await;
        set_expiry(&app, &ev, Some(now() - 1));
        let r = probe(&app);
        let (s, body) = probe_json(&r, &format!("/e/{}/api/probe", ev.slug), &cookie).await;
        assert_eq!(s, StatusCode::GONE);
        assert_eq!(body["error"], "event_expired");
        assert_eq!(body["message"], "This album has closed.");
        let (s, body) = get_with(&r, &format!("/e/{}/api/maybe", ev.slug), Some(&cookie)).await;
        assert_eq!((s, body.as_str()), (StatusCode::OK, "none"));
    }

    #[tokio::test]
    async fn extending_brings_sessions_back() {
        let app = test_app().await;
        let ev = seeded(&app, "Alpha").await;
        let cookie = app.guest_cookie(&ev.slug, "Asha").await;
        let r = probe(&app);
        let uri = format!("/e/{}/api/probe", ev.slug);
        set_expiry(&app, &ev, Some(now() - 1));
        assert_eq!(get_with(&r, &uri, Some(&cookie)).await.0, StatusCode::GONE);
        set_expiry(&app, &ev, Some(now() + 3600));
        assert_eq!(
            get_with(&r, &uri, Some(&cookie)).await,
            (StatusCode::OK, "Asha".to_string())
        );
        set_expiry(&app, &ev, None);
        assert_eq!(
            get_with(&r, &uri, Some(&cookie)).await,
            (StatusCode::OK, "Asha".to_string())
        );
    }

    #[tokio::test]
    async fn closed_and_locked_come_first() {
        let app = test_app().await;
        let ev = seeded(&app, "Alpha").await;
        let cookie = app.guest_cookie(&ev.slug, "Asha").await;
        let r = probe(&app);
        let uri = format!("/e/{}/api/probe", ev.slug);
        set_expiry(&app, &ev, Some(now() - 1));

        set_status(&app, &ev, EventStatus::Closed);
        let (s, body) = probe_json(&r, &uri, &cookie).await;
        assert_eq!(
            (s, body["error"].as_str()),
            (StatusCode::FORBIDDEN, Some("event_closed"))
        );

        // Locked keeps existing sessions, so an expired link is what stops them.
        set_status(&app, &ev, EventStatus::Locked);
        let (s, body) = probe_json(&r, &uri, &cookie).await;
        assert_eq!(
            (s, body["error"].as_str()),
            (StatusCode::GONE, Some("event_expired"))
        );
    }

    #[tokio::test]
    async fn admin_session_valid_expired_missing() {
        let app = test_app().await;
        let r = probe(&app);
        let valid = app.admin_cookie().await;
        assert_eq!(
            get_with(&r, "/admin/api/probe", Some(&valid)).await,
            (StatusCode::OK, "32".to_string())
        );
        assert_eq!(
            get_with(&r, "/admin/api/maybe", Some(&valid)).await.1,
            "true"
        );

        let resp = call(
            &r,
            Request::get("/admin/api/probe")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body_json(resp).await["error"], "unauthorized");
        assert_eq!(get_with(&r, "/admin/api/maybe", None).await.1, "false");

        let (token, hash) = new_token();
        let t = now();
        app.state
            .store
            .create_admin_session(&hash, t - 100, t - 1)
            .unwrap();
        let expired = app.sign_cookie(admin_cookie(token, false));
        assert_eq!(
            get_with(&r, "/admin/api/probe", Some(&expired)).await.0,
            StatusCode::UNAUTHORIZED
        );

        // A guest cookie is not an admin cookie, even with the same token.
        let (token, hash) = new_token();
        app.state
            .store
            .create_admin_session(&hash, t, t + 100)
            .unwrap();
        let wrong_name = app.sign_cookie(guest_cookie("x", token, false));
        assert_eq!(
            get_with(&r, "/admin/api/probe", Some(&wrong_name)).await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn cookies_have_expected_attributes() {
        let g = guest_cookie("a", "tok".into(), false).to_string();
        assert!(g.starts_with("pf_guest=tok"), "{g}");
        for part in ["HttpOnly", "SameSite=Lax", "Path=/e/a"] {
            assert!(g.contains(part), "{g} lacks {part}");
        }
        assert!(!g.contains("Secure"), "{g}");
        let g = guest_cookie("a", "tok".into(), true).to_string();
        assert!(g.contains("Secure"), "{g}");

        let a = admin_cookie("tok".into(), false).to_string();
        assert!(a.starts_with("pf_admin=tok"), "{a}");
        for part in ["HttpOnly", "SameSite=Strict", "Path=/admin"] {
            assert!(a.contains(part), "{a} lacks {part}");
        }
        assert!(!a.contains("Secure"), "{a}");
        assert!(
            admin_cookie("tok".into(), true)
                .to_string()
                .contains("Secure")
        );
    }

    #[tokio::test]
    async fn password_hash_round_trip() {
        let hash = hash_password("hunter22".into()).await.unwrap();
        assert!(hash.starts_with("$argon2id$"), "{hash}");
        assert!(verify_password("hunter22".into(), hash.clone()).await);
        assert!(!verify_password("hunter23".into(), hash).await);
        assert!(!verify_password("x".into(), "not a hash".into()).await);
    }

    fn lock_held(key: &str) -> bool {
        ATTEMPT_LOCKS.lock().unwrap().contains_key(key)
    }

    #[tokio::test]
    async fn attempt_locks_are_removed_when_free() {
        let key = "unit:attempt-lock";
        let first = AttemptLock::acquire(key).await;
        assert!(lock_held(key));
        let waiter = tokio::spawn(AttemptLock::acquire(key));
        tokio::task::yield_now().await;
        drop(first);
        assert!(lock_held(key), "a waiter still needs the lock");
        drop(waiter.await.unwrap());
        assert!(!lock_held(key));
    }

    #[test]
    fn tokens_are_random_and_hashed() {
        let (a, ha) = new_token();
        let (b, hb) = new_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(ha, token_hash(&a));
        assert_ne!(ha, hb);
    }
}
