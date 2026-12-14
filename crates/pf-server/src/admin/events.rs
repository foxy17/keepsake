//! Events: list, create, read, patch, delete, plus the admin photo grid and its thumbnails.

use std::path::{Path, PathBuf};

use axum::extract::{Json, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use pf_core::api::{
    AdminPhoto, AdminPhotoPage, EventAdmin, EventCreate, EventFeatures, EventFeaturesPatch,
    EventPatch, Highlights, PhotoFilter,
};
use pf_core::config::{
    BG_FACE_RATIO_MAX, BG_FACE_RATIO_MIN, PAGE_DEFAULT, PAGE_MAX, THRESHOLD_MAX, THRESHOLD_MIN,
    UPLOAD_MAX_COUNT_LIMIT, UPLOAD_MAX_MB_LIMIT,
};
use pf_core::types::{EventId, PhotoId};
use pf_store::{EventRow, EventUpdate, NewEvent, PhotoRow};
use serde::Deserialize;

use super::cleanup::fill_unhidden;
use super::exclusion::check_folder_param;
use super::{ApiJson, ApiPath, ApiQuery, drop_event_op_lock, event_op_lock, invalid, load_event};
use crate::auth::{AdminSession, hash_password};
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

pub(crate) async fn highlight_photos(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(mut q): ApiJson<pf_core::api::HighlightSearch>,
) -> ApiResult<Json<pf_core::api::HighlightPage>> {
    let event = load_event(&state, id).await?;
    q.limit = q.limit.clamp(1, PAGE_MAX);
    if q.search.chars().count() > 256 {
        return Err(invalid("Use a shorter search."));
    }
    db(&state, move |s| {
        s.search_highlights(id, &q, event.features.people_enabled)
    })
    .await
    .map(Json)
}

pub(crate) async fn highlights(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<Highlights>> {
    load_event(&state, id).await?;
    db(&state, move |s| s.highlights(id)).await.map(Json)
}

pub(crate) async fn save_highlights(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(picks): ApiJson<Highlights>,
) -> ApiResult<Json<Highlights>> {
    load_event(&state, id).await?;
    if !db(&state, move |s| s.save_highlights(id, &picks)).await? {
        return Err(invalid("Choose at least one photo shared in All photos."));
    }
    db(&state, move |s| s.highlights(id)).await.map(Json)
}

/// Longest event name, in characters.
const MAX_NAME_CHARS: usize = 120;
/// How many `-2`, `-3`, … suffixes to try before giving up on a slug.
const MAX_SLUG_TRIES: u32 = 10_000;
/// Refusal of an excluded photo as the cover.
const COVER_EXCLUDED: &str =
    "That photo is not shared with guests. Share it again to use it as the cover.";

async fn to_admin(state: &AppState, ev: EventRow) -> ApiResult<EventAdmin> {
    let id = ev.id;
    let (counts, highlights) = db(state, move |s| {
        Ok((s.event_counts(id)?, s.has_highlights(id)?))
    })
    .await?;
    Ok(EventAdmin {
        highlights: highlights.then_some(true),
        id: ev.id,
        slug: ev.slug,
        name: ev.name,
        photo_dir: ev.photo_dir,
        status: ev.status,
        cover_photo_id: ev.cover_photo_id,
        match_threshold: ev.match_threshold,
        allow_all_photos: ev.allow_all_photos,
        download_mode: ev.download_mode,
        require_contact: ev.require_contact,
        theme: ev.theme,
        passwordless: (ev.password_hash == crate::auth::PASSWORDLESS).then_some(true),
        created_at: ev.created_at,
        photo_count: counts.photos,
        face_count: counts.faces,
        guest_count: counts.guests,
        excluded_count: counts.excluded,
        features: ev.features,
        pending_uploads: Some(counts.pending_uploads),
        unanalysed_count: Some(counts.unanalysed),
    })
}

/// Trimmed name of 1–120 characters (`name_required` when empty, `invalid` when too long).
fn check_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "name_required",
            "Give the event a name.",
        ));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid(format!(
            "Keep the name to {MAX_NAME_CHARS} characters."
        )));
    }
    Ok(name.to_string())
}

fn check_guest_password(pw: &str) -> ApiResult<()> {
    if pw.is_empty() {
        return Err(invalid("Set a guest password."));
    }
    Ok(())
}

/// Checks a settings patch against the stored `current` settings: each value in its range, each
/// time above 0, and, as they will be once the patch is applied, downloads and uploads closing
/// no later than the link. A time in the past is allowed (it closes at once).
fn check_features(current: &EventFeatures, p: &EventFeaturesPatch) -> ApiResult<()> {
    if let Some(r) = p.bg_face_ratio
        && !(BG_FACE_RATIO_MIN..=BG_FACE_RATIO_MAX).contains(&r)
    {
        return Err(invalid("Background faces must be between 10% and 60%."));
    }
    if let Some(n) = p.upload_max_count
        && !(1..=UPLOAD_MAX_COUNT_LIMIT).contains(&n)
    {
        return Err(invalid("Uploads per guest must be between 1 and 500."));
    }
    if let Some(n) = p.upload_max_mb
        && !(1..=UPLOAD_MAX_MB_LIMIT).contains(&n)
    {
        return Err(invalid("Max upload size must be between 1 and 90 MB."));
    }
    let times = [p.expires_at, p.downloads_until, p.uploads_until];
    if times.iter().any(|t| matches!(t, Some(Some(t)) if *t <= 0)) {
        return Err(invalid("That date is not valid."));
    }
    let expires_at = p.expires_at.unwrap_or(current.expires_at);
    let downloads_until = p.downloads_until.unwrap_or(current.downloads_until);
    let uploads_until = p.uploads_until.unwrap_or(current.uploads_until);
    if let Some(end) = expires_at {
        if downloads_until.is_some_and(|t| t > end) {
            return Err(invalid("Downloads can't close after the link does."));
        }
        if uploads_until.is_some_and(|t| t > end) {
            return Err(invalid("Uploads can't stay open after the link closes."));
        }
    }
    Ok(())
}

/// Whether the patch changes a setting that people are grouped by: people on or off, the
/// grouping strictness, or the background ratio (which decides the main subjects).
fn changes_grouping(current: &EventFeatures, p: &EventFeaturesPatch) -> bool {
    p.people_enabled
        .is_some_and(|v| v != current.people_enabled)
        || p.people_strictness
            .is_some_and(|s| s != current.people_strictness)
        || p.bg_face_ratio.is_some_and(|r| r != current.bg_face_ratio)
}

/// Whether the patch changes a setting that bursts and hidden flags are computed from.
fn changes_cleanup(current: &EventFeatures, p: &EventFeaturesPatch) -> bool {
    p.bg_face_ratio.is_some_and(|r| r != current.bg_face_ratio)
        || p.cleanup_strictness
            .is_some_and(|s| s != current.cleanup_strictness)
}

fn folder_not_found() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "folder_not_found",
        "That folder doesn't exist on this computer.",
    )
}

/// The trimmed, absolute form of `dir` if it is an existing directory, else 422
/// `folder_not_found`. Runs on the blocking pool (the path may be on a slow drive).
pub(crate) async fn check_folder(dir: &str) -> ApiResult<String> {
    let dir = dir.trim().to_string();
    if dir.is_empty() {
        return Err(folder_not_found());
    }
    let found = tokio::task::spawn_blocking(move || -> Option<PathBuf> {
        let abs = std::path::absolute(Path::new(&dir)).ok()?;
        abs.is_dir().then_some(abs)
    })
    .await
    .map_err(ApiError::internal)?;
    found
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(folder_not_found)
}

/// `GET /events`: newest first.
pub(crate) async fn list(
    _: AdminSession,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<EventAdmin>>> {
    let rows = db(&state, |s| s.list_events()).await?;
    let mut out = Vec::with_capacity(rows.len());
    for ev in rows {
        out.push(to_admin(&state, ev).await?);
    }
    Ok(Json(out))
}

/// `POST /events`: slug from the name, `-2`, `-3`, … when taken.
pub(crate) async fn create(
    _: AdminSession,
    State(state): State<AppState>,
    ApiJson(body): ApiJson<EventCreate>,
) -> ApiResult<Json<EventAdmin>> {
    let name = check_name(&body.name)?;
    let photo_dir = check_folder(&body.photo_dir).await?;
    let password_hash = if body.password.is_empty() {
        crate::auth::PASSWORDLESS.to_owned()
    } else {
        hash_password(body.password).await?
    };
    let base = pf_services::slugify(&name);
    for n in 1..=MAX_SLUG_TRIES {
        let slug = if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let new = NewEvent {
            slug,
            name: name.clone(),
            photo_dir: photo_dir.clone(),
            password_hash: password_hash.clone(),
            created_at: now(),
        };
        match db(&state, move |s| s.create_event(new)).await {
            Ok(ev) => return Ok(Json(to_admin(&state, ev).await?)),
            Err(e) if e.code() == "slug_taken" => continue,
            Err(e) => return Err(e),
        }
    }
    Err(invalid("Too many events with this name."))
}

/// `GET /events/{id}`.
pub(crate) async fn get_one(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<EventAdmin>> {
    let ev = load_event(&state, id).await?;
    Ok(Json(to_admin(&state, ev).await?))
}

/// `PATCH /events/{id}`: everything is validated before anything is written. Holds the event's
/// operation lock from the read to the write (and the cleanup recompute), so two patches can't
/// each pass the time-order check against a row the other is about to change.
pub(crate) async fn patch(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(p): ApiJson<EventPatch>,
) -> ApiResult<Json<EventAdmin>> {
    let op = event_op_lock(&state, id).await;
    let current = load_event(&state, id).await?.features;
    let (recompute, regroup) = match &p.features {
        Some(f) => {
            check_features(&current, f)?;
            if changes_cleanup(&current, f)
                || f.people_strictness
                    .is_some_and(|v| v != current.people_strictness)
            {
                state.require_processing()?;
            }
            (changes_cleanup(&current, f), changes_grouping(&current, f))
        }
        None => (false, false),
    };
    let name = p.name.as_deref().map(check_name).transpose()?;
    let photo_dir = match p.photo_dir.as_deref() {
        Some(d) => Some(check_folder(d).await?),
        None => None,
    };
    if let Some(Some(photo)) = p.cover_photo_id {
        // pf-store does not check that the cover belongs to the event.
        match db(&state, move |s| s.get_photo(id, photo)).await? {
            None => return Err(invalid("That photo is not part of this event.")),
            Some(p) if p.excluded || p.all_hidden => return Err(invalid(COVER_EXCLUDED)),
            Some(_) => {}
        }
    }
    let match_threshold = match p.match_threshold {
        Some(t) if !t.is_finite() => return Err(invalid("The threshold must be a number.")),
        Some(t) => Some(t.clamp(THRESHOLD_MIN, THRESHOLD_MAX)),
        None => None,
    };
    let password_hash = match (p.clear_password.unwrap_or(false), p.password) {
        (true, Some(_)) => {
            return Err(invalid(
                "Choose either a new password or clear the password.",
            ));
        }
        (true, None) => Some(crate::auth::PASSWORDLESS.to_owned()),
        (false, Some(pw)) => {
            check_guest_password(&pw)?;
            Some(hash_password(pw).await?)
        }
        (false, None) => None,
    };
    let password_changed = password_hash.is_some();
    let update = EventUpdate {
        name,
        photo_dir,
        password_hash,
        cover_photo_id: p.cover_photo_id,
        status: p.status,
        match_threshold,
        allow_all_photos: p.allow_all_photos,
        download_mode: p.download_mode,
        require_contact: p.require_contact,
        theme: p.theme,
        features: p.features,
    };
    // The store re-checks the cover inside its transaction, in case it was excluded meanwhile.
    let ev = db(&state, move |s| s.update_event(id, update))
        .await
        .map_err(|e| match e.code() {
            "cover_excluded" => invalid(COVER_EXCLUDED),
            _ => e,
        })?;
    if recompute {
        // Bursts and hidden flags follow the new settings before the reply; a failure leaves
        // the old ones in place and does not undo the save. Once they are in place, open guest
        // pages reload their lists on their next heartbeat (the store already bumped the
        // revision for a strictness change, but a page may have reloaded before the recompute).
        let recomputed = db(&state, move |s| {
            pf_indexer::recompute_cleanup(s, id)?;
            s.bump_exclusion_rev(id)
        })
        .await;
        if let Err(e) = recomputed {
            tracing::warn!("event {id}: could not recompute cleanup: {e}");
        }
    }
    drop(op);
    if regroup && !state.cfg.gallery_only {
        // People follow the new settings in the background (the People tab shows
        // `regrouping` meanwhile).
        state.indexer.regroup(id);
    }
    if password_changed {
        // The version bump already ends old guest sessions; drop them from Live too, and
        // forget their selfie embeddings (as delete and revoke do).
        state.presence.remove_event(id);
        let version = ev.password_version;
        let guests = db(&state, move |s| s.list_guests(Some(id))).await?;
        for g in guests {
            if g.guest.password_version != version {
                state.guest_mem.forget(g.guest.id);
            }
        }
    }
    Ok(Json(to_admin(&state, ev).await?))
}

/// `DELETE /events/{id}`: removes the index (rows, cache, loaded search index), the event's
/// guest uploads (`<data>/uploads/<id>`), guests and log. Nothing under the photo folder is
/// touched.
pub(crate) async fn delete(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<StatusCode> {
    // Held throughout, so no `start` can recreate the indexing job in between.
    let _op = event_op_lock(&state, id).await;
    load_event(&state, id).await?;
    state.indexer.forget(id).await;
    let guests = db(&state, move |s| s.list_guests(Some(id))).await?;
    db(&state, move |s| s.delete_event(id)).await?;
    let cache = state.cache_dir().join(id.to_string());
    let uploads = state.uploads_dir().join(id.to_string());
    for dir in [cache, uploads] {
        match tokio::fs::remove_dir_all(&dir).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("could not remove {}: {e}", dir.display()),
        }
    }
    state.registry.remove(id);
    state.presence.remove_event(id);
    for g in guests {
        state.guest_mem.forget(g.guest.id);
    }
    drop_event_op_lock(&state, id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct PageQuery {
    offset: Option<u32>,
    limit: Option<u32>,
    filter: Option<PhotoFilter>,
    folder: Option<String>,
}

/// `GET /events/{id}/photos?offset&limit&filter&folder`: ordered by `rel_path`. `filter` is
/// `all` (default), `shared` or `excluded`; `folder` keeps the photos under that subfolder (at
/// any depth). `total` counts the filtered set. `unhidden` marks hidden shots the owner shows
/// again ([`fill_unhidden`]).
pub(crate) async fn photos(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiQuery(q): ApiQuery<PageQuery>,
) -> ApiResult<Json<AdminPhotoPage>> {
    load_event(&state, id).await?;
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX);
    let filter = q.filter.unwrap_or(PhotoFilter::All);
    let folder = q.folder.as_deref().map(check_folder_param).transpose()?;
    let (rows, total) = db(&state, move |s| {
        let folder = folder.as_deref();
        Ok((
            s.list_photos_filtered(id, filter, folder, offset, limit)?,
            s.count_photos_filtered(id, filter, folder)?,
        ))
    })
    .await?;
    let end = offset.saturating_add(rows.len() as u32);
    let mut items: Vec<AdminPhoto> = rows.into_iter().map(admin_photo).collect();
    fill_unhidden(&state, id, &mut items).await?;
    Ok(Json(AdminPhotoPage {
        items,
        total,
        next_offset: (end < total).then_some(end),
    }))
}

/// A photo row as the owner's photo lists show it; `unhidden` is left to [`fill_unhidden`].
pub(crate) fn admin_photo(p: PhotoRow) -> AdminPhoto {
    AdminPhoto {
        id: p.id,
        rel_path: p.rel_path,
        face_count: p.face_count,
        excluded: p.excluded,
        burst_id: p.burst_id,
        hidden: p.auto_hidden.then_some(true),
        unhidden: None,
        all_hidden: p.all_hidden.then_some(true),
    }
}

/// `GET /events/{id}/photos/{pid}/thumb`: the cached thumbnail (only photos of this event).
pub(crate) async fn thumb(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, pid)): ApiPath<(EventId, PhotoId)>,
) -> ApiResult<Response> {
    db(&state, move |s| s.get_photo(id, pid))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (path, _) = pf_indexer::cache_paths(&state.cache_dir(), id, pid);
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "file_missing",
                "The thumbnail is missing. Rescan the event.",
            ));
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            // Not immutable: ids are never reused (migration 002), but the dashboard is cheap to
            // revalidate and stays correct even for a database restored from a backup.
            (header::CACHE_CONTROL, "private, no-cache"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};

    use pf_core::api::EventFeatures;
    use serde_json::{Value, json};

    use crate::testing::{SeedPhoto, TestApp, body_json, call, test_app};

    /// `PATCH /events/{id}` with `{"features": features}`; the status and the JSON body.
    async fn patch_features(
        app: &TestApp,
        cookie: &str,
        id: i64,
        features: Value,
    ) -> (StatusCode, Value) {
        let req = Request::patch(format!("/admin/api/events/{id}"))
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "features": features }).to_string()))
            .unwrap();
        let resp = call(&app.local, req).await;
        let status = resp.status();
        (status, body_json(resp).await)
    }

    fn stored(app: &TestApp, id: i64) -> EventFeatures {
        app.state.store.get_event(id).unwrap().unwrap().features
    }

    async fn assert_refused(app: &TestApp, cookie: &str, id: i64, features: Value, message: &str) {
        let before = stored(app, id);
        let (status, body) = patch_features(app, cookie, id, features.clone()).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{features}: {body}"
        );
        assert_eq!(body["error"], "invalid", "{features}: {body}");
        assert_eq!(body["message"], message, "{features}: {body}");
        assert_eq!(stored(app, id), before, "{features} stored something");
    }

    async fn assert_accepted(app: &TestApp, cookie: &str, id: i64, features: Value) -> Value {
        let (status, body) = patch_features(app, cookie, id, features.clone()).await;
        assert_eq!(status, StatusCode::OK, "{features}: {body}");
        body
    }

    #[tokio::test]
    async fn feature_patch_is_validated() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app.seed_event("Alpha", "pw", &[]).await;
        let id = ev.id;

        const RATIO: &str = "Background faces must be between 10% and 60%.";
        const COUNT: &str = "Uploads per guest must be between 1 and 500.";
        const MB: &str = "Max upload size must be between 1 and 90 MB.";
        const DATE: &str = "That date is not valid.";
        let refused = [
            (json!({"bg_face_ratio": 0.09}), RATIO),
            (json!({"bg_face_ratio": 0.61}), RATIO),
            (json!({"bg_face_ratio": -1.0}), RATIO),
            (json!({"upload_max_count": 0}), COUNT),
            (json!({"upload_max_count": 501}), COUNT),
            (json!({"upload_max_mb": 0}), MB),
            (json!({"upload_max_mb": 91}), MB),
            (json!({"expires_at": 0}), DATE),
            (json!({"expires_at": -5}), DATE),
            (json!({"downloads_until": 0}), DATE),
            (json!({"uploads_until": -1}), DATE),
            // A refused field keeps the valid ones in the same patch from being stored.
            (json!({"uploads_enabled": true, "upload_max_mb": 91}), MB),
        ];
        for (features, message) in refused {
            assert_refused(&app, &cookie, id, features, message).await;
        }

        for (features, field) in [
            (json!({"bg_face_ratio": 0.10}), "bg_face_ratio"),
            (json!({"bg_face_ratio": 0.60}), "bg_face_ratio"),
            (json!({"upload_max_count": 1}), "upload_max_count"),
            (json!({"upload_max_count": 500}), "upload_max_count"),
            (json!({"upload_max_mb": 1}), "upload_max_mb"),
            (json!({"upload_max_mb": 90}), "upload_max_mb"),
        ] {
            let body = assert_accepted(&app, &cookie, id, features.clone()).await;
            let sent = features[field].as_f64().unwrap();
            let got = body["features"][field].as_f64().unwrap();
            assert!((sent - got).abs() < 1e-6, "{features}: {body}");
        }
        let f = stored(&app, id);
        assert!((f.bg_face_ratio - 0.60).abs() < 1e-6);
        assert_eq!((f.upload_max_count, f.upload_max_mb), (500, 90));

        // A time in the past is allowed: the link closes at once.
        assert_accepted(&app, &cookie, id, json!({"expires_at": 1})).await;
        assert_eq!(stored(&app, id).expires_at, Some(1));
    }

    #[tokio::test]
    async fn times_are_checked_against_each_other_after_the_patch() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "pw", &[]).await.id;
        const DOWNLOADS: &str = "Downloads can't close after the link does.";
        const UPLOADS: &str = "Uploads can't stay open after the link closes.";

        assert_accepted(&app, &cookie, id, json!({"expires_at": 100})).await;
        assert_refused(
            &app,
            &cookie,
            id,
            json!({"downloads_until": 150}),
            DOWNLOADS,
        )
        .await;
        assert_refused(&app, &cookie, id, json!({"uploads_until": 150}), UPLOADS).await;
        // Equal to the link's end is fine.
        assert_accepted(&app, &cookie, id, json!({"downloads_until": 100})).await;
        // Both in one patch are checked against each other.
        assert_refused(
            &app,
            &cookie,
            id,
            json!({"expires_at": 200, "downloads_until": 250}),
            DOWNLOADS,
        )
        .await;
        assert_accepted(
            &app,
            &cookie,
            id,
            json!({"expires_at": 300, "downloads_until": 250}),
        )
        .await;

        // With no link end, any later time is fine.
        assert_accepted(&app, &cookie, id, json!({"expires_at": null})).await;
        assert_accepted(&app, &cookie, id, json!({"downloads_until": 150})).await;
        assert_accepted(&app, &cookie, id, json!({"uploads_until": 150})).await;
        let f = stored(&app, id);
        assert_eq!(
            (f.expires_at, f.downloads_until, f.uploads_until),
            (None, Some(150), Some(150))
        );

        // Moving the link's end before a stored time is refused.
        assert_accepted(&app, &cookie, id, json!({"downloads_until": null})).await;
        assert_refused(&app, &cookie, id, json!({"expires_at": 100}), UPLOADS).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_time_patches_never_store_downloads_after_the_link() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "pw", &[]).await.id;
        for round in 0..30 {
            let clear = json!({"expires_at": null, "downloads_until": null});
            assert_accepted(&app, &cookie, id, clear).await;
            // Each is fine on its own; together they would put downloads after the link.
            let (a, b) = tokio::join!(
                patch_features(&app, &cookie, id, json!({"expires_at": 100})),
                patch_features(&app, &cookie, id, json!({"downloads_until": 150})),
            );
            let ok = [a.0, b.0].iter().filter(|s| **s == StatusCode::OK).count();
            assert_eq!(ok, 1, "round {round}: {a:?} {b:?}");
            let f = stored(&app, id);
            assert!(
                !(f.expires_at.is_some() && f.downloads_until.is_some()),
                "round {round}: stored {f:?}"
            );
        }
    }

    #[tokio::test]
    async fn clearing_a_time_with_null() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "pw", &[]).await.id;
        let all = json!({
            "expires_at": 5000, "downloads_until": 4000, "uploads_until": 3000,
            "people_enabled": false, "people_strictness": "loose", "bg_face_ratio": 0.5,
            "guest_family": false, "person_links": false, "cleanup": "collapse_hide",
            "cleanup_strictness": "strict", "uploads_enabled": true,
            "upload_max_count": 7, "upload_max_mb": 9
        });
        assert_accepted(&app, &cookie, id, all).await;
        let before = stored(&app, id);

        let body = assert_accepted(&app, &cookie, id, json!({"expires_at": null})).await;
        assert!(body["features"]["expires_at"].is_null(), "{body}");
        let after = stored(&app, id);
        assert_eq!(
            after,
            EventFeatures {
                expires_at: None,
                ..before
            }
        );
        assert_eq!(after.downloads_until, Some(4000));

        // An empty patch keeps everything.
        assert_accepted(&app, &cookie, id, json!({})).await;
        assert_eq!(stored(&app, id), after);
    }

    /// Guests' open pages reload their lists when `exclusion_rev` moves (`X-Exclusion-Rev`).
    #[tokio::test]
    async fn changing_the_background_ratio_bumps_the_list_revision() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "pw", &[]).await.id;
        let rev = || app.state.store.exclusion_rev(id).unwrap();
        let start = rev();
        assert_accepted(&app, &cookie, id, json!({"bg_face_ratio": 0.5})).await;
        assert_eq!(rev(), start + 1, "the ratio changed");
        assert_accepted(&app, &cookie, id, json!({"bg_face_ratio": 0.5})).await;
        assert_eq!(rev(), start + 1, "the same ratio again");
        let others = json!({"uploads_enabled": true, "people_strictness": "loose"});
        assert_accepted(&app, &cookie, id, others).await;
        assert_eq!(rev(), start + 1, "other features");
        // Once with the saved setting (the store) and once more when the recomputed hidden
        // flags are in place, so a page that reloaded in between reloads again.
        assert_accepted(&app, &cookie, id, json!({"cleanup_strictness": "loose"})).await;
        assert_eq!(rev(), start + 3, "the cleanup strictness changed");
    }

    #[test]
    fn grouping_settings_are_people_enabled_strictness_and_the_background_ratio() {
        use pf_core::api::{EventFeaturesPatch, Strictness};
        let current = EventFeatures::default();
        let grouping = |p: EventFeaturesPatch| super::changes_grouping(&current, &p);
        assert!(grouping(EventFeaturesPatch {
            people_enabled: Some(!current.people_enabled),
            ..Default::default()
        }));
        assert!(grouping(EventFeaturesPatch {
            people_strictness: Some(Strictness::Loose),
            ..Default::default()
        }));
        assert!(grouping(EventFeaturesPatch {
            bg_face_ratio: Some(0.5),
            ..Default::default()
        }));
        // The same values again, or other settings, change nothing.
        assert!(!grouping(EventFeaturesPatch {
            people_enabled: Some(current.people_enabled),
            people_strictness: Some(current.people_strictness),
            bg_face_ratio: Some(current.bg_face_ratio),
            ..Default::default()
        }));
        assert!(!grouping(EventFeaturesPatch {
            cleanup_strictness: Some(Strictness::Loose),
            person_links: Some(false),
            guest_family: Some(false),
            ..Default::default()
        }));
    }

    /// Saving a setting that people are grouped by starts a regroup in the background, and the
    /// people list is rebuilt from the faces. The fixture's people were written by hand; its
    /// faces have no analysis signals, so none of them can start a person, and a regroup that
    /// really ran leaves the list empty. Every other setting leaves the people alone.
    #[tokio::test]
    async fn changing_grouping_settings_asks_for_a_regroup() {
        use super::super::people::tests::{
            BLUE, GREEN, RED, fixture, group_by_colour, set_features,
        };
        use pf_core::api::EventFeaturesPatch;

        let f = fixture().await;
        let (app, cookie, id) = (&f.app, f.cookie.as_str(), f.ev.id);
        let people = || async { f.people().await["people"].as_array().unwrap().len() };
        let regroup_by_hand = || group_by_colour(app, id, &[RED, GREEN, BLUE], &[], &[]);
        assert_eq!(people().await, 3);

        // Not a grouping setting: no regroup is asked for, the people stay.
        let runs = app.state.indexer.regroup_runs();
        assert_accepted(
            app,
            cookie,
            id,
            json!({"uploads_enabled": true, "cleanup": "collapse_hide"}),
        )
        .await;
        assert!(!app.state.indexer.regrouping(id));
        assert_eq!(app.state.indexer.regroup_runs(), runs);
        assert_eq!(people().await, 3);

        // People grouping turned on (it was off, set straight in the store).
        set_features(
            app,
            id,
            EventFeaturesPatch {
                people_enabled: Some(false),
                ..Default::default()
            },
        );
        let changes = [
            json!({"people_enabled": true}),
            json!({"people_strictness": "loose"}),
            json!({"bg_face_ratio": 0.5}),
        ];
        for change in changes {
            regroup_by_hand();
            assert_eq!(people().await, 3, "{change}: before");
            let runs = app.state.indexer.regroup_runs();
            assert_accepted(app, cookie, id, change.clone()).await;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while app.state.indexer.regroup_runs() == runs || app.state.indexer.regrouping(id) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{change}: no regroup ran"
                );
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            assert_eq!(
                people().await,
                0,
                "{change}: the people list was not rebuilt"
            );
        }
    }

    async fn delete_event(app: &TestApp, cookie: &str, id: i64) -> StatusCode {
        let req = Request::delete(format!("/admin/api/events/{id}"))
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        call(&app.local, req).await.status()
    }

    #[tokio::test]
    async fn deleting_an_event_removes_its_uploads() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let photo = SeedPhoto {
            rel_path: "a.png",
            left: [255, 0, 0],
            right: [0, 255, 0],
        };
        let ev = app.seed_event("Alpha", "pw", &[photo]).await;
        let other = app.seed_event("Beta", "pw", &[]).await;
        let uploads = app.state.uploads_dir();
        let mine = uploads.join(ev.id.to_string());
        let theirs = uploads.join(other.id.to_string()).join("pending");
        std::fs::create_dir_all(mine.join("pending")).unwrap();
        std::fs::write(mine.join("pending").join("x"), b"x").unwrap();
        std::fs::create_dir_all(&theirs).unwrap();
        let original = std::path::Path::new(&ev.photo_dir).join("a.png");
        let bytes = std::fs::read(&original).unwrap();

        assert_eq!(
            delete_event(&app, &cookie, ev.id).await,
            StatusCode::NO_CONTENT
        );
        assert!(!mine.exists());
        assert!(theirs.is_dir());
        assert_eq!(std::fs::read(&original).unwrap(), bytes);

        // An event that never had uploads is deleted all the same.
        std::fs::remove_dir_all(uploads.join(other.id.to_string())).unwrap();
        assert_eq!(
            delete_event(&app, &cookie, other.id).await,
            StatusCode::NO_CONTENT
        );
        assert!(app.state.store.get_event(other.id).unwrap().is_none());
    }
}
