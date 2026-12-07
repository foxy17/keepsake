//! `GET /photos` (one page) and `GET /photo-ids` (every id, same order, for "select all").
//!
//! `scope=mine`: the guest's matches, best score first; recomputing them also refreshes the
//! guest's allowed set. `scope=all`: the whole event by `rel_path`, only when the owner allows it.
//! Both list only photos shared with guests; the totals count only those. `scope=family`,
//! `together` and `link` are not built yet (501); `show_hidden` is accepted and not used yet.

use std::collections::HashMap;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use pf_core::api::{PhotoIds, PhotoItem, PhotoPage, PhotosQuery, Scope};
use pf_core::config::{PAGE_DEFAULT, PAGE_MAX};
use serde::Deserialize;

use super::{guest_matches, invalid};
use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

fn all_photos_disabled() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "all_photos_disabled",
        "Only your own photos are shared for this event.",
    )
}

fn bad_query(_: QueryRejection) -> ApiError {
    invalid("Unrecognised query.")
}

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub(super) async fn photos(
    State(state): State<AppState>,
    session: GuestSession,
    query: Result<Query<PhotosQuery>, QueryRejection>,
) -> ApiResult<Json<PhotoPage>> {
    let Query(q) = query.map_err(bad_query)?;
    let _show_hidden = q.show_hidden;
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX);
    let event = session.event.id;
    let (items, total, end) = match q.scope {
        Scope::All => {
            if !session.event.allow_all_photos {
                return Err(all_photos_disabled());
            }
            let (rows, total) = db(&state, move |s| {
                Ok((
                    s.list_shared_photos(event, offset, limit)?,
                    s.count_shared_photos(event)?,
                ))
            })
            .await?;
            let end = offset.saturating_add(to_u32(rows.len()));
            let items = rows
                .into_iter()
                .map(|p| PhotoItem {
                    id: p.id,
                    width: p.width,
                    height: p.height,
                    score: None,
                    similar: None,
                    hidden: None,
                })
                .collect();
            (items, total, end)
        }
        Scope::Mine => {
            let matches = guest_matches(&state, &session, q.adjust).await?;
            let total = to_u32(matches.len());
            let page: Vec<_> = matches
                .iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect();
            let end = offset.saturating_add(to_u32(page.len()));
            let scores: HashMap<i64, f32> = page.iter().map(|m| (m.photo_id, m.score)).collect();
            let ids: Vec<i64> = page.iter().map(|m| m.photo_id).collect();
            let rows = db(&state, move |s| s.get_shared_photos_by_ids(event, &ids)).await?;
            let items = rows
                .into_iter()
                .map(|p| PhotoItem {
                    score: scores.get(&p.id).copied(),
                    id: p.id,
                    width: p.width,
                    height: p.height,
                    similar: None,
                    hidden: None,
                })
                .collect();
            (items, total, end)
        }
        Scope::Family | Scope::Together | Scope::Link => return Err(not_built()),
    };
    Ok(Json(PhotoPage {
        items,
        total,
        next_offset: (end < total).then_some(end),
        hidden_count: None,
        all_count: None,
    }))
}

#[derive(Deserialize)]
pub(super) struct IdsQuery {
    scope: Scope,
    adjust: Option<i8>,
    show_hidden: Option<bool>,
}

pub(super) async fn photo_ids(
    State(state): State<AppState>,
    session: GuestSession,
    query: Result<Query<IdsQuery>, QueryRejection>,
) -> ApiResult<Json<PhotoIds>> {
    let Query(q) = query.map_err(bad_query)?;
    let _show_hidden = q.show_hidden;
    let ids = match q.scope {
        Scope::All => {
            if !session.event.allow_all_photos {
                return Err(all_photos_disabled());
            }
            let event = session.event.id;
            db(&state, move |s| s.list_shared_photo_ids(event)).await?
        }
        Scope::Mine => guest_matches(&state, &session, q.adjust)
            .await?
            .into_iter()
            .map(|m| m.photo_id)
            .collect(),
        Scope::Family | Scope::Together | Scope::Link => return Err(not_built()),
    };
    Ok(Json(PhotoIds { ids }))
}
