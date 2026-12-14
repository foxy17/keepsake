//! `POST /enter`: name, optional contact and the event password give a session cookie. With
//! `link` (the `?k=` token of a person or family link), the guest row remembers the link and
//! its photos may be opened at once ([`super::link`]). `POST /link` does the same for a guest who
//! is already in.

use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum_extra::extract::cookie::SignedCookieJar;
use pf_core::api::{EnterRequest, EventStatus, GuestSessionInfo, LinkAttachRequest, LogKind};
use pf_core::config::{FAIL_WINDOW_SECS, PW_FAIL_LIMIT};
use pf_store::NewGuest;
use serde_json::json;

use super::{SlugPath, invalid, log};
use crate::auth::{AttemptLock, GuestSession, guest_cookie, new_token, verify_limited};
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

const NAME_MAX_CHARS: usize = 80;
const CONTACT_MAX_CHARS: usize = 120;

/// Checks, in order: event status, link expiry, the failed-password limit for (IP, event), name
/// and contact, the password, then the person or family link (410 `link_gone` when it is not
/// live; no guest row is made). Only wrong passwords count toward the limit.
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
    // A Locked event says so above even when its link has also expired.
    if crate::expiry::link_expired(&ev, now()) {
        return Err(crate::expiry::expired_error());
    }

    let key = format!("pw:{}:{}", client.limit_key(), ev.id);
    let window = Duration::from_secs(FAIL_WINDOW_SECS);
    // Held until the attempt is counted, so parallel guesses cannot all pass the check first.
    let _attempt = AttemptLock::acquire(&key).await;
    let passwordless = ev.password_hash == crate::auth::PASSWORDLESS;
    if !passwordless
        && let Some(retry) = state
            .limiter
            .blocked(&key, PW_FAIL_LIMIT, window, Instant::now())
    {
        return Err(network_blocked(retry));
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

    if !passwordless && !verify_limited(req.password, ev.password_hash.clone()).await {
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

    // After the password, so a wrong password says nothing about the link.
    let link = match req.link.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        None if state.cfg.gallery_only
            && !ev.allow_all_photos
            && !db(&state, move |s| s.has_highlights(ev.id)).await? =>
        {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "link_required",
                "Ask the host for a personal or family link to this album.",
            ));
        }
        None => None,
        Some(token) => {
            let (event, token) = (ev.clone(), token.to_string());
            let link = db(&state, move |s| {
                super::link::live_by_token(s, &event, &token)
            })
            .await?;
            Some(link.ok_or_else(super::link::link_gone)?.id)
        }
    };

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
        link_id: link,
    };
    let guest = db(&state, move |s| s.create_guest(new_guest)).await?;
    let detail = match link {
        Some(link) => json!({ "link_id": link }),
        None => json!({}),
    };
    let entry = super::log_entry(ev.id, Some(guest.id), LogKind::Enter, detail, &client);
    log(&state, entry).await;
    let link_label = match link {
        Some(link) => {
            let event = ev.clone();
            let (label, (ids, stamp)) = db(&state, move |s| {
                let set = super::link::photo_set(s, &event, link)?;
                Ok((super::link::live_label(s, &event, Some(link))?, set))
            })
            .await?;
            state.guest_mem.set_link_allowed_at(guest.id, ids, stamp);
            label
        }
        None => None,
    };

    let jar = jar.add(guest_cookie(&ev.slug, token, client.https));
    Ok((
        jar,
        Json(GuestSessionInfo {
            name,
            has_selfie: false,
            family_count: None,
            link_label,
        }),
    ))
}

/// `POST /link`: a guest who is already in opens a person or family link on the same browser
/// (the general album link first, their own link later; or a shared tablet). While the link is
/// live it becomes the guest's link, replacing any other, with an access-log row and its photo
/// set at once, exactly as if they had entered through it. 410 `link_gone` when it is not live
/// (the guest keeps what they had). The same link again changes nothing.
pub(super) async fn attach_link(
    State(state): State<AppState>,
    session: GuestSession,
    client: ClientInfo,
    body: Result<Json<LinkAttachRequest>, JsonRejection>,
) -> ApiResult<Json<GuestSessionInfo>> {
    let Json(req) = body.map_err(|_| invalid("Send the link."))?;
    let token = req.link.trim().to_string();
    let event = session.event.clone();
    let guest = session.guest.id;
    let found = db(&state, move |s| {
        if token.is_empty() {
            return Ok(None);
        }
        let Some(link) = super::link::live_by_token(s, &event, &token)? else {
            return Ok(None);
        };
        let set = super::link::photo_set(s, &event, link.id)?;
        let label = super::link::live_label(s, &event, Some(link.id))?;
        Ok(Some((link.id, set, label)))
    })
    .await?;
    let (link, (ids, stamp), link_label) = found.ok_or_else(super::link::link_gone)?;
    if session.guest.link_id != Some(link) {
        db(&state, move |s| s.set_guest_link(guest, link)).await?;
        let entry = super::log_entry(
            session.event.id,
            Some(guest),
            LogKind::Enter,
            json!({ "link_id": link }),
            &client,
        );
        log(&state, entry).await;
    }
    state.guest_mem.set_link_allowed_at(guest, ids, stamp);
    Ok(Json(GuestSessionInfo {
        has_selfie: state.guest_mem.selfie(guest).is_some(),
        family_count: Some(state.guest_mem.family(guest).len())
            .filter(|&n| n > 0 && session.event.features.guest_family)
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
        name: session.guest.name,
        link_label,
    }))
}

/// 429 `rate_limited` for the shared (IP, event) password limit. Everyone on the venue Wi-Fi
/// shares the address, so the text says so and gives the wait in whole minutes.
fn network_blocked(retry_after_secs: u32) -> ApiError {
    let minutes = retry_after_secs.max(1).div_ceil(60);
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        format!("Too many tries from this network \u{2014} please wait {minutes} {unit}."),
    )
    .retry_after(retry_after_secs.max(1))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn network_blocked_rounds_the_wait_up_to_minutes() {
        let text = |secs| network_blocked(secs).message().to_string();
        assert_eq!(
            text(600),
            "Too many tries from this network \u{2014} please wait 10 minutes."
        );
        assert_eq!(
            text(61),
            "Too many tries from this network \u{2014} please wait 2 minutes."
        );
        assert_eq!(
            text(5),
            "Too many tries from this network \u{2014} please wait 1 minute."
        );
        assert_eq!(network_blocked(0).code(), "rate_limited");
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use pf_core::api::EventStatus;
    use pf_store::EventUpdate;
    use serde_json::json;

    use crate::error::now;
    use crate::expiry::test_times::set_expiry;
    use crate::testing::{TestApp, body_json, call, test_app};

    /// Status and JSON body of a correct `POST /enter` for "alpha".
    async fn enter(app: &TestApp) -> (StatusCode, serde_json::Value) {
        let body = json!({"name": "Asha", "contact": null, "password": "alpha"});
        let req = Request::post("/e/alpha/api/enter")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = call(&app.public, req).await;
        (resp.status(), body_json(resp).await)
    }

    #[tokio::test]
    async fn entering_an_expired_event_is_410() {
        let app = test_app().await;
        let ev = app.seed_event("Alpha", "alpha", &[]).await;
        set_expiry(&app, &ev, Some(now() - 1));
        let (s, body) = enter(&app).await;
        assert_eq!(s, StatusCode::GONE);
        assert_eq!(body["error"], "event_expired");
        assert_eq!(body["message"], "This album has closed.");
        assert!(app.state.store.list_guests(Some(ev.id)).unwrap().is_empty());

        // Extended: guests can enter again.
        set_expiry(&app, &ev, Some(now() + 3600));
        assert_eq!(enter(&app).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_locked_expired_event_says_locked() {
        let app = test_app().await;
        let ev = app.seed_event("Alpha", "alpha", &[]).await;
        set_expiry(&app, &ev, Some(now() - 1));
        let u = EventUpdate {
            status: Some(EventStatus::Locked),
            ..Default::default()
        };
        app.state.store.update_event(ev.id, u).unwrap();
        let (s, body) = enter(&app).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "event_locked");
    }
}
