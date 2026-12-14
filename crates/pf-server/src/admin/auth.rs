//! Admin setup, sign-in, local password recovery and sign-out.

use std::time::{Duration, Instant};

use axum::Extension;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, Json, State};
use axum::http::{HeaderMap, StatusCode};
use axum_extra::extract::cookie::{Cookie, SignedCookieJar};
use pf_core::api::{AdminState, PasswordBody};
use pf_core::config::{ADMIN_FAIL_LIMIT, ADMIN_SESSION_DAYS, FAIL_WINDOW_SECS};

use super::invalid;
use crate::auth::{
    ADMIN_COOKIE, AdminSession, AttemptLock, admin_cookie, hash_password, new_token, verify_limited,
};
use crate::client::ClientInfo;
use crate::config::{Surface, keys};
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

/// Shortest admin password accepted (setup and password change).
pub(crate) const MIN_ADMIN_PASSWORD: usize = 8;

/// Don't let a login using the previous password issue a session after recovery.
pub(super) static PASSWORD_LOCK: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

pub(crate) fn wrong_password() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "wrong_password",
        "That password isn't right.",
    )
}

/// 422 `invalid` unless `pw` has at least [`MIN_ADMIN_PASSWORD`] characters.
pub(crate) fn check_new_password(pw: &str) -> ApiResult<()> {
    if pw.chars().count() < MIN_ADMIN_PASSWORD {
        return Err(invalid(format!(
            "Use at least {MIN_ADMIN_PASSWORD} characters."
        )));
    }
    Ok(())
}

async fn admin_hash(state: &AppState) -> ApiResult<Option<String>> {
    Ok(db(state, |s| s.get_setting(keys::ADMIN_PASSWORD_HASH))
        .await?
        .filter(|h| !h.is_empty()))
}

/// `admin:{ip}` failed-login limiter key and window.
fn limiter_key(client: &ClientInfo) -> String {
    format!("admin:{}", client.limit_key())
}

/// Serializes this address's password attempts. Take it before [`check_not_blocked`] and hold
/// it until after [`record_failure`], so parallel guesses cannot all pass the check first.
pub(crate) async fn attempt_lock(client: &ClientInfo) -> AttemptLock {
    AttemptLock::acquire(&limiter_key(client)).await
}

const FAIL_WINDOW: Duration = Duration::from_secs(FAIL_WINDOW_SECS);

/// 429 `rate_limited` while this address is over the failed-attempt limit.
pub(crate) fn check_not_blocked(state: &AppState, client: &ClientInfo) -> ApiResult<()> {
    match state.limiter.blocked(
        &limiter_key(client),
        ADMIN_FAIL_LIMIT,
        FAIL_WINDOW,
        Instant::now(),
    ) {
        Some(retry) => Err(rate_limited(retry)),
        None => Ok(()),
    }
}

/// Counts one failed attempt for this address.
pub(crate) fn record_failure(state: &AppState, client: &ClientInfo) {
    let _ = state.limiter.hit(
        &limiter_key(client),
        ADMIN_FAIL_LIMIT,
        FAIL_WINDOW,
        Instant::now(),
    );
}

fn rate_limited(retry: u32) -> ApiError {
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many wrong passwords. Try again later.",
    )
    .retry_after(retry)
}

/// Creates a server-side session and adds its signed cookie to `jar`.
async fn start_session(
    state: &AppState,
    jar: SignedCookieJar,
    https: bool,
) -> ApiResult<SignedCookieJar> {
    let (token, hash) = new_token();
    let t = now();
    db(state, move |s| {
        s.create_admin_session(&hash, t, t + ADMIN_SESSION_DAYS * 86_400)
    })
    .await?;
    Ok(jar.add(admin_cookie(token, https)))
}

/// `GET /state`: no session needed.
pub(crate) async fn state(
    Extension(surface): Extension<Surface>,
    State(state): State<AppState>,
    session: Option<AdminSession>,
) -> ApiResult<Json<AdminState>> {
    Ok(Json(AdminState {
        can_browse_folders: surface == Surface::Local,
        can_pick_folder: cfg!(windows) && surface == Surface::Local,
        needs_setup: admin_hash(&state).await?.is_none(),
        authenticated: session.is_some(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }))
}

/// `POST /setup`: sets the first admin password. Local listener only, never on the public one
/// (even with `expose_admin`), and only while no password exists.
pub(crate) async fn setup(
    State(state): State<AppState>,
    Extension(surface): Extension<Surface>,
    client: ClientInfo,
    jar: SignedCookieJar,
    body: Result<Json<PasswordBody>, JsonRejection>,
) -> ApiResult<(SignedCookieJar, StatusCode)> {
    // Checked before the body so the public listener cannot tell this route exists.
    if surface != Surface::Local {
        return Err(ApiError::not_found());
    }
    let Json(body) = body.map_err(|e| invalid(e.body_text()))?;
    let _guard = PASSWORD_LOCK.write().await;
    if admin_hash(&state).await?.is_some() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "setup_done",
            "The admin password is already set. Log in instead.",
        ));
    }
    check_new_password(&body.password)?;
    let hash = hash_password(body.password).await?;
    db(&state, move |s| {
        s.set_setting(keys::ADMIN_PASSWORD_HASH, &hash)
    })
    .await?;
    let jar = start_session(&state, jar, client.https).await?;
    Ok((jar, StatusCode::NO_CONTENT))
}

/// Only the local router mounts this. A loopback peer alone could be a reverse proxy.
pub(crate) async fn reset_password(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    client: ClientInfo,
    super::ApiJson(body): super::ApiJson<PasswordBody>,
) -> ApiResult<StatusCode> {
    if !state.cfg.bind.is_loopback()
        || !peer.ip().is_loopback()
        || [
            "origin",
            "forwarded",
            "x-forwarded-for",
            "x-forwarded-host",
            "x-forwarded-proto",
            "cf-connecting-ip",
        ]
        .iter()
        .any(|h| headers.contains_key(*h))
    {
        return Err(ApiError::not_found());
    }
    let code = headers
        .get("x-keepsake-reset")
        .filter(|h| h.as_bytes().len() == 32)
        .ok_or_else(ApiError::not_found)?;
    let path = state.cfg.data_dir.join("admin-reset.code");
    let _guard = PASSWORD_LOCK.write().await;
    if tokio::fs::read(&path).await.as_deref().ok() != Some(code.as_bytes()) {
        return Err(ApiError::not_found());
    }
    check_new_password(&body.password)?;
    let hash = hash_password(body.password).await?;
    tokio::fs::remove_file(path)
        .await
        .map_err(|_| ApiError::not_found())?;
    db(&state, move |s| {
        s.replace_admin_password(keys::ADMIN_PASSWORD_HASH, &hash, None)
    })
    .await?;
    state.limiter.clear(&limiter_key(&client));
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /login`: 10 failures per 10 minutes per address, then 429.
pub(crate) async fn login(
    State(state): State<AppState>,
    client: ClientInfo,
    jar: SignedCookieJar,
    super::ApiJson(body): super::ApiJson<PasswordBody>,
) -> ApiResult<(SignedCookieJar, StatusCode)> {
    let _attempt = attempt_lock(&client).await;
    let _guard = PASSWORD_LOCK.read().await;
    check_not_blocked(&state, &client)?;
    let ok = match admin_hash(&state).await? {
        Some(hash) => verify_limited(body.password, hash).await,
        None => false,
    };
    if !ok {
        record_failure(&state, &client);
        return Err(wrong_password());
    }
    let jar = start_session(&state, jar, client.https).await?;
    Ok((jar, StatusCode::NO_CONTENT))
}

/// `POST /logout`: ends this session on the server and clears the cookie.
pub(crate) async fn logout(
    session: AdminSession,
    State(state): State<AppState>,
    jar: SignedCookieJar,
) -> ApiResult<(SignedCookieJar, StatusCode)> {
    let hash = session.token_hash;
    db(&state, move |s| s.delete_admin_session(&hash)).await?;
    let jar = jar.remove(Cookie::build(ADMIN_COOKIE).path("/admin"));
    Ok((jar, StatusCode::NO_CONTENT))
}
