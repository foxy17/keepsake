use super::{SlugPath, heartbeat, images, log, log_entry, not_me, photos, selfie, thumbs, zip};
use crate::{
    auth::{GuestSession, folder_session_hash, guest_cookie, new_token},
    client::ClientInfo,
    error::{ApiError, ApiResult, db, now},
    expiry,
    state::AppState,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    routing::{get, post},
};
use axum_extra::extract::cookie::SignedCookieJar;
use pf_core::api::{CleanupMode, EventPublic, EventStatus, GuestSessionInfo, LogKind};
use pf_store::NewGuest;

#[derive(Clone)]
pub(crate) struct FolderRoute;

pub(crate) fn folder_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::GONE,
        "folder_gone",
        "This folder link is no longer active.",
    )
}

pub(crate) fn folder_router() -> Router<AppState> {
    Router::new()
        .route("/open", post(open))
        .route("/banner.jpg", get(super::event::cover))
        .route("/uploads", super::upload_routes())
        .route("/selfie", post(selfie::upload))
        .route("/selfie/{ticket}", get(selfie::status))
        .route("/not-me", post(not_me::set))
        .route("/photos", get(photos::photos))
        .route("/photo-ids", get(photos::photo_ids))
        .route("/thumbs", get(thumbs::batch))
        .route("/photos/{id}/thumb", get(images::thumb))
        .route("/photos/{id}/preview", get(images::preview))
        .route("/photos/{id}/download", get(images::download))
        .route("/download-size", post(images::download_size))
        .route("/zip", post(zip::zip))
        .route("/heartbeat", post(heartbeat::heartbeat))
        .layer(Extension(FolderRoute))
        .layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async move {
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("private, no-store"),
                );
                response
            },
        ))
}

async fn open(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    client: ClientInfo,
    jar: SignedCookieJar,
    session: Option<GuestSession>,
) -> ApiResult<(SignedCookieJar, Json<EventPublic>)> {
    let key = slug.clone();
    let (folder, ev, name) = db(&state, move |s| {
        let Some((id, event, name)) = s.folder_by_token(&key)? else {
            return Ok(None);
        };
        Ok(s.get_event(event)?.map(|ev| (id, ev, name)))
    })
    .await?
    .ok_or_else(folder_unavailable)?;
    let time = now();
    if expiry::link_expired(&ev, time) {
        return Err(expiry::expired_error());
    }
    if ev.status == EventStatus::Closed || (ev.status == EventStatus::Locked && session.is_none()) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "event_closed",
            "This folder is closed.",
        ));
    }
    let guest_name = format!("Folder: {name}");
    let jar = if session.is_none() {
        let (token, _) = new_token();
        let guest = NewGuest {
            event_id: ev.id,
            name: guest_name.clone(),
            contact: None,
            token_hash: folder_session_hash(folder, &token),
            password_version: ev.password_version,
            ip: Some(client.ip.clone()),
            country: client.country.clone(),
            user_agent: (!client.user_agent.is_empty()).then(|| client.user_agent.clone()),
            now: time,
            link_id: None,
        };
        let guest = db(&state, move |s| s.create_guest(guest)).await?;
        log(
            &state,
            log_entry(
                ev.id,
                Some(guest.id),
                LogKind::Enter,
                serde_json::json!({"folder_id":folder}),
                &client,
            ),
        )
        .await;
        let mut cookie = guest_cookie(&slug, token, client.https);
        cookie.set_path(format!("/s/{slug}"));
        jar.add(cookie)
    } else {
        jar
    };
    let uploads_open = expiry::uploads_open(&ev, time);
    let downloads_closed = expiry::downloads_closed(&ev, time);
    Ok((
        jar,
        Json(EventPublic {
            slug: format!("folder.{folder}"),
            name: ev.name,
            has_cover: false,
            theme: ev.theme,
            status: ev.status,
            require_contact: false,
            allow_all_photos: false,
            download_mode: ev.download_mode,
            session: Some(GuestSessionInfo {
                name: guest_name,
                has_selfie: session.is_some_and(|s| state.guest_mem.selfie(s.guest.id).is_some()),
                family_count: None,
                link_label: Some(name),
            }),
            derivative_rev: Some(ev.derivative_rev),
            expires_at: ev.features.expires_at,
            expired: None,
            downloads_closed: downloads_closed.then_some(true),
            uploads_open: Some(uploads_open),
            guest_family: None,
            cleanup: Some(CleanupMode::Off),
            link_ok: None,
            gallery_only: state.cfg.gallery_only.then_some(true),
            passwordless: Some(true),
            highlights: None,
        }),
    ))
}
