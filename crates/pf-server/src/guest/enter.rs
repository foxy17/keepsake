//! `POST /enter`: name, optional contact and the event password give a session cookie.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum_extra::extract::cookie::SignedCookieJar;
use pf_core::api::{EnterRequest, EventStatus, GuestSessionInfo, LogKind};
use pf_core::config::{FAIL_WINDOW_SECS, PW_FAIL_LIMIT};
use pf_store::NewGuest;
use serde_json::json;
use tokio::sync::{OwnedMutexGuard, Semaphore};

use super::{SlugPath, invalid, log, rate_limited};
use crate::auth::{guest_cookie, new_token, verify_password};
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

const NAME_MAX_CHARS: usize = 80;
const CONTACT_MAX_CHARS: usize = 120;

/// Checks, in order: event status, the failed-password limit for (IP, event), name and contact,
/// then the password. Only wrong passwords count toward the limit.
pub(super) async fn enter(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    client: ClientInfo,
    jar: SignedCookieJar,
    body: Result<Json<EnterRequest>, JsonRejection>,
) -> ApiResult<(SignedCookieJar, Json<GuestSessionInfo>)> {
    let Json(req) = body.map_err(|_| invalid("Send a name and the event password."))?;
    let ev = db(&state, move |s| s.get_event_by_slug(&slug))
        .await?
        .ok_or_else(ApiError::not_found)?;
    match ev.status {
        EventStatus::Open => {}
        EventStatus::Locked => {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "event_locked",
                "This event isn't accepting new guests.",
            ));
        }
        EventStatus::Closed => {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "event_closed",
                "This event is closed.",
            ));
        }
    }

    let key = format!("pw:{}:{}", client.ip, ev.id);
    let window = Duration::from_secs(FAIL_WINDOW_SECS);
    // Held until the attempt is counted, so parallel guesses cannot all pass the check first.
    let _attempt = AttemptLock::acquire(&key).await;
    if let Some(retry) = state
        .limiter
        .blocked(&key, PW_FAIL_LIMIT, window, Instant::now())
    {
        return Err(rate_limited(retry));
    }

    let name = req.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "name_required",
            "Please enter your name.",
        ));
    }
    if name.chars().count() > NAME_MAX_CHARS {
        return Err(invalid("That name is too long."));
    }
    let contact = req
        .contact
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    if contact
        .as_ref()
        .is_some_and(|c| c.chars().count() > CONTACT_MAX_CHARS)
    {
        return Err(invalid("That phone number or email is too long."));
    }
    if ev.require_contact && contact.is_none() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "contact_required",
            "Please enter a phone number or email.",
        ));
    }

    if !verify_limited(req.password, ev.password_hash.clone()).await {
        let _ = state
            .limiter
            .hit(&key, PW_FAIL_LIMIT, window, Instant::now());
        log(
            &state,
            super::log_entry(
                ev.id,
                None,
                LogKind::EnterFailed,
                json!({ "name": name }),
                &client,
            ),
        )
        .await;
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "wrong_password",
            "That password isn't right.",
        ));
    }

    let (token, token_hash) = new_token();
    let new_guest = NewGuest {
        event_id: ev.id,
        name: name.clone(),
        contact,
        token_hash,
        password_version: ev.password_version,
        ip: Some(client.ip.clone()),
        country: client.country.clone(),
        user_agent: (!client.user_agent.is_empty()).then(|| client.user_agent.clone()),
        now: now(),
    };
    let guest = db(&state, move |s| s.create_guest(new_guest)).await?;
    let entry = super::log_entry(ev.id, Some(guest.id), LogKind::Enter, json!({}), &client);
    log(&state, entry).await;

    let jar = jar.add(guest_cookie(&ev.slug, token, client.https));
    Ok((
        jar,
        Json(GuestSessionInfo {
            name,
            has_selfie: false,
        }),
    ))
}

/// At most this many Argon2 verifications run at once (each takes ~19 MiB and a core).
static VERIFY_SLOTS: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(std::thread::available_parallelism().map_or(4, |n| n.get())));

/// `verify_password` behind [`VERIFY_SLOTS`], so a burst of attempts queues instead of
/// allocating memory for every request at once.
async fn verify_limited(password: String, hash: String) -> bool {
    let Ok(_slot) = VERIFY_SLOTS.acquire().await else {
        return false;
    };
    verify_password(password, hash).await
}

type KeyLocks = Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>;

/// One async lock per rate-limit key; entries are removed when nobody holds or waits on them.
static ATTEMPT_LOCKS: LazyLock<KeyLocks> = LazyLock::new(KeyLocks::default);

/// Serializes password attempts for one (IP, event) from the limit check to the failure count.
/// Other addresses and events are not affected.
struct AttemptLock {
    key: String,
    lock: Arc<tokio::sync::Mutex<()>>,
    guard: Option<OwnedMutexGuard<()>>,
}

impl AttemptLock {
    async fn acquire(key: &str) -> Self {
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

#[cfg(test)]
mod unit {
    use super::*;

    fn held(key: &str) -> bool {
        ATTEMPT_LOCKS.lock().unwrap().contains_key(key)
    }

    #[tokio::test]
    async fn attempt_locks_are_removed_when_free() {
        let key = "unit:attempt-lock";
        let first = AttemptLock::acquire(key).await;
        assert!(held(key));
        let waiter = tokio::spawn(AttemptLock::acquire(key));
        tokio::task::yield_now().await;
        drop(first);
        assert!(held(key), "a waiter still needs the lock");
        drop(waiter.await.unwrap());
        assert!(!held(key));
    }
}
