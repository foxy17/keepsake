//! Events: list, create, read, patch, delete, plus the admin photo grid and its thumbnails.

use std::path::{Path, PathBuf};

use axum::extract::{Json, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use pf_core::api::{AdminPhoto, AdminPhotoPage, EventAdmin, EventCreate, EventPatch, PhotoFilter};
use pf_core::config::{PAGE_DEFAULT, PAGE_MAX, THRESHOLD_MAX, THRESHOLD_MIN};
use pf_core::types::{EventId, PhotoId};
use pf_store::{EventRow, EventUpdate, NewEvent};
use serde::Deserialize;

use super::exclusion::check_folder_param;
use super::{ApiJson, ApiPath, ApiQuery, drop_event_op_lock, event_op_lock, invalid, load_event};
use crate::auth::{AdminSession, hash_password};
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

/// Longest event name, in characters.
const MAX_NAME_CHARS: usize = 120;
/// How many `-2`, `-3`, … suffixes to try before giving up on a slug.
const MAX_SLUG_TRIES: u32 = 10_000;
/// Refusal of an excluded photo as the cover.
const COVER_EXCLUDED: &str =
    "That photo is not shared with guests. Share it again to use it as the cover.";

async fn to_admin(state: &AppState, ev: EventRow) -> ApiResult<EventAdmin> {
    let id = ev.id;
    let counts = db(state, move |s| s.event_counts(id)).await?;
    Ok(EventAdmin {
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
    check_guest_password(&body.password)?;
    let photo_dir = check_folder(&body.photo_dir).await?;
    let password_hash = hash_password(body.password).await?;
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

/// `PATCH /events/{id}`: everything is validated before anything is written.
pub(crate) async fn patch(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(p): ApiJson<EventPatch>,
) -> ApiResult<Json<EventAdmin>> {
    load_event(&state, id).await?;
    let name = p.name.as_deref().map(check_name).transpose()?;
    let photo_dir = match p.photo_dir.as_deref() {
        Some(d) => Some(check_folder(d).await?),
        None => None,
    };
    if let Some(Some(photo)) = p.cover_photo_id {
        // pf-store does not check that the cover belongs to the event.
        match db(&state, move |s| s.get_photo(id, photo)).await? {
            None => return Err(invalid("That photo is not part of this event.")),
            Some(p) if p.excluded => return Err(invalid(COVER_EXCLUDED)),
            Some(_) => {}
        }
    }
    let match_threshold = match p.match_threshold {
        Some(t) if !t.is_finite() => return Err(invalid("The threshold must be a number.")),
        Some(t) => Some(t.clamp(THRESHOLD_MIN, THRESHOLD_MAX)),
        None => None,
    };
    let password_hash = match p.password {
        Some(pw) => {
            check_guest_password(&pw)?;
            Some(hash_password(pw).await?)
        }
        None => None,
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
        // Passed through as sent for now; checking the values is a later task.
        features: p.features,
    };
    // The store re-checks the cover inside its transaction, in case it was excluded meanwhile.
    let ev = db(&state, move |s| s.update_event(id, update))
        .await
        .map_err(|e| match e.code() {
            "cover_excluded" => invalid(COVER_EXCLUDED),
            _ => e,
        })?;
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
/// any depth). `total` counts the filtered set.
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
    Ok(Json(AdminPhotoPage {
        items: rows
            .into_iter()
            .map(|p| AdminPhoto {
                id: p.id,
                rel_path: p.rel_path,
                face_count: p.face_count,
                excluded: p.excluded,
                burst_id: p.burst_id,
                hidden: p.auto_hidden.then_some(true),
            })
            .collect(),
        total,
        next_offset: (end < total).then_some(end),
    }))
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

    use crate::testing::{SeedPhoto, TestApp, call, test_app};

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
        assert!(!uploads.join(other.id.to_string()).join("approved").exists());
        std::fs::remove_dir_all(uploads.join(other.id.to_string())).unwrap();
        assert_eq!(
            delete_event(&app, &cookie, other.id).await,
            StatusCode::NO_CONTENT
        );
        assert!(app.state.store.get_event(other.id).unwrap().is_none());
    }
}
