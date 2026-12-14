use super::{ApiJson, ApiPath, invalid, load_event};
use crate::{
    auth::{AdminSession, new_token},
    error::{ApiResult, db},
    state::AppState,
};
use axum::{Json, extract::State};
use pf_core::api::{ShareFolder, ShareFolderChange};

pub(super) async fn list(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<Json<Vec<ShareFolder>>> {
    load_event(&state, id).await?;
    db(&state, move |s| s.share_folders(id)).await.map(Json)
}

pub(super) async fn edit(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(mut change): ApiJson<ShareFolderChange>,
) -> ApiResult<Json<Vec<ShareFolder>>> {
    use ShareFolderChange::*;
    load_event(&state, id).await?;
    if let Create { name, .. } | Rename { name, .. } = &mut change {
        *name = name.trim().to_string();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(invalid("Enter a folder name up to 80 characters."));
        }
    }
    if matches!(&change, Create { ids, .. } | Add { ids, .. } if ids.is_empty()) {
        return Err(invalid("Select at least one photo."));
    }
    db(&state, move |s| {
        s.edit_share_folder(id, change, &new_token().0)
    })
    .await
    .map(Json)
}
