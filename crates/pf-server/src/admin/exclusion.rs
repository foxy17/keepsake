//! Photo exclusions: the event's subfolders with their counts, and marking photos (by id or by
//! subfolder) as not shared or shared again. Not logged: the access log has no admin actions.

use axum::extract::{Json, State};
use pf_core::api::{ExclusionRequest, ExclusionResult, PhotoFolder};
use pf_core::types::EventId;

use super::{ApiJson, ApiPath, invalid, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiResult, db, now};
use crate::state::AppState;

/// Most photo ids one request may name.
const MAX_EXCLUSION_IDS: usize = 1000;

/// `folder` if it is a forward-slash path relative to the photo folder: not empty, no leading or
/// trailing `/`, no `\`, and no empty, `.` or `..` segment. Else 422 `invalid`.
pub(crate) fn check_folder_param(folder: &str) -> ApiResult<String> {
    let ok = !folder.contains('\\')
        && folder
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..");
    if ok {
        Ok(folder.to_string())
    } else {
        Err(invalid("That is not a folder of this event."))
    }
}

/// `GET /events/{id}/photo-folders`: every subfolder holding photos at any depth, ascending by
/// path.
pub(crate) async fn folders(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<Vec<PhotoFolder>>> {
    load_event(&state, id).await?;
    let rows = db(&state, move |s| s.list_photo_folders(id)).await?;
    Ok(Json(
        rows.into_iter()
            .map(|f| PhotoFolder {
                path: f.path,
                photo_count: f.photos,
                excluded_count: f.excluded,
            })
            .collect(),
    ))
}

/// What one exclusion request acts on.
enum Target {
    Photos(Vec<i64>),
    Folder(String),
}

/// Exactly one of a non-empty `photo_ids` (at most [`MAX_EXCLUSION_IDS`]) or a valid `folder`.
fn target(req: ExclusionRequest) -> ApiResult<Target> {
    match (req.photo_ids.is_empty(), req.folder) {
        (false, Some(_)) => Err(invalid("Choose photos or a folder, not both.")),
        (true, None) => Err(invalid("Choose photos or a folder.")),
        (true, Some(folder)) => Ok(Target::Folder(check_folder_param(&folder)?)),
        (false, None) if req.photo_ids.len() > MAX_EXCLUSION_IDS => Err(invalid(format!(
            "Choose at most {MAX_EXCLUSION_IDS} photos at a time."
        ))),
        (false, None) => Ok(Target::Photos(req.photo_ids)),
    }
}

/// `POST /events/{id}/photos/exclusion`: excludes (`excluded: true`) or shares again the given
/// photos or everything under a subfolder. Ids that are not photos of this event are ignored.
pub(crate) async fn set(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<ExclusionRequest>,
) -> ApiResult<Json<ExclusionResult>> {
    load_event(&state, id).await?;
    let all_only = req.all_only.unwrap_or(false);
    if all_only && req.folder.is_some() {
        return Err(invalid(
            "Select individual photos to change All photos visibility.",
        ));
    }
    let excluded = req.excluded;
    let target = target(req)?;
    let (change, counts) = db(&state, move |s| {
        let change = match &target {
            Target::Photos(ids) if all_only => s.set_all_hidden(id, ids, excluded)?,
            Target::Photos(ids) => s.set_photos_excluded(id, ids, excluded, now())?,
            Target::Folder(folder) => s.set_folder_excluded(id, folder, excluded, now())?,
        };
        Ok((change, s.event_counts(id)?))
    })
    .await?;
    Ok(Json(ExclusionResult {
        changed: change.changed,
        excluded_count: counts.excluded,
        cover_cleared: change.cover_cleared,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_param_rules() {
        for ok in [
            "sub dir",
            "sub dir/deep",
            "a/b/c",
            "100%_x",
            "fête",
            ".hidden",
            "a..b",
        ] {
            assert_eq!(check_folder_param(ok).unwrap(), ok, "{ok}");
        }
        for bad in [
            "", "/a", "a/", "/", "a//b", ".", "..", "a/./b", "a/../b", "a\\b", "\\a",
        ] {
            assert!(check_folder_param(bad).is_err(), "{bad:?}");
        }
    }
}
