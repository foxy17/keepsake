//! Person and family links: `/e/{slug}/?k=<token>` opens that person's or family's photos after
//! the event password. The token is stored in clear so the owner can copy the link again.

use axum::extract::{Json, State};
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use pf_core::api::{LinkCreate, LinkKind, ShareLink};
use pf_core::config::LINK_TOKEN_BYTES;
use pf_core::types::EventId;
use pf_store::LinkRow;

use super::{ApiJson, ApiPath, invalid, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

/// A fresh link token: [`LINK_TOKEN_BYTES`] random bytes, URL-safe base64 without padding.
fn new_link_token() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; LINK_TOKEN_BYTES]>())
}

/// The link's address on the event, without the host: `/e/{slug}/?k={token}`.
fn link_path(slug: &str, token: &str) -> String {
    format!("/e/{slug}/?k={token}")
}

/// One link of the event as the store lists it: the row, its label, its visits, and whether
/// it still works ([`pf_store::Store::link_live`]).
type Listed = (LinkRow, String, u32, bool);

/// The event's links in creation order, each with whether it still works.
async fn links_of(state: &AppState, event: EventId) -> ApiResult<Vec<Listed>> {
    db(state, move |s| {
        s.list_links(event)?
            .into_iter()
            .map(|(row, label, visits)| {
                let live = s.link_live(row.id)?;
                Ok((row, label, visits, live))
            })
            .collect()
    })
    .await
}

/// The link as the dashboard shows it.
///
/// `ShareLink` has no separate live field, so `revoked` here means "no longer works": the owner
/// revoked it, or the store no longer calls it live (its family was dismissed or set back to
/// suggested). A family link comes back to life if the family is accepted again.
fn share_link(slug: &str, (row, label, visits, live): Listed) -> ShareLink {
    let (kind, target_id) = match (row.person_id, row.family_id) {
        (Some(person), _) => (LinkKind::Person, person),
        (None, family) => (LinkKind::Family, family.unwrap_or_default()),
    };
    ShareLink {
        id: row.id,
        kind,
        target_id,
        label,
        path: link_path(slug, &row.token),
        created_at: row.created_at,
        revoked: row.revoked_at.is_some() || !live,
        visits,
    }
}

/// The event's link `link` as the list shows it, or 404.
async fn one(state: &AppState, event: EventId, slug: &str, link: i64) -> ApiResult<ShareLink> {
    links_of(state, event)
        .await?
        .into_iter()
        .find(|(row, ..)| row.id == link)
        .map(|listed| share_link(slug, listed))
        .ok_or_else(ApiError::not_found)
}

/// `GET /events/{id}/links`: in creation order, revoked and dead ones included.
pub(crate) async fn list(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<Vec<ShareLink>>> {
    let ev = load_event(&state, id).await?;
    let links = links_of(&state, id).await?;
    Ok(Json(
        links
            .into_iter()
            .map(|listed| share_link(&ev.slug, listed))
            .collect(),
    ))
}

/// `POST /events/{id}/links` (`LinkCreate`): shares a person, or an accepted family. 409
/// `links_off` while person links are turned off, 409 `family_not_accepted` for a family that
/// is suggested or dismissed, 422 `invalid` for a target that is not the event's.
pub(crate) async fn create(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(req): ApiJson<LinkCreate>,
) -> ApiResult<Json<ShareLink>> {
    let ev = load_event(&state, id).await?;
    if !ev.features.person_links {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "links_off",
            "Person links are turned off for this event.",
        ));
    }
    let token = new_link_token();
    let row = db(&state, move |s| {
        s.create_link(id, req.kind, req.target_id, &token, now())
    })
    .await
    .map_err(|e| match (e.status(), e.code()) {
        (_, "family_not_accepted") => ApiError::new(
            StatusCode::CONFLICT,
            "family_not_accepted",
            "Accept this family before sharing it.",
        ),
        (StatusCode::NOT_FOUND, _) => invalid("Choose a person or family of this event."),
        _ => e,
    })?;
    Ok(Json(one(&state, id, &ev.slug, row.id).await?))
}

/// `POST /events/{id}/links/{lid}/revoke`: the link stops working at once. Revoking twice keeps
/// the first time.
pub(crate) async fn revoke(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, lid)): ApiPath<(EventId, i64)>,
) -> ApiResult<Json<ShareLink>> {
    let ev = load_event(&state, id).await?;
    db(&state, move |s| s.revoke_link(id, lid, now()))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(one(&state, id, &ev.slug, lid).await?))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use axum::http::StatusCode;
    use pf_core::api::{EventFeaturesPatch, FamilyPatch, FamilyStatus};
    use serde_json::{Value, json};

    use super::super::people::tests::{
        GREEN, RED, fixture, group_by_colour, ok, refused, seed, set_features,
    };

    fn token(link: &Value, slug: &str) -> String {
        let path = link["path"].as_str().unwrap();
        let prefix = format!("/e/{slug}/?k=");
        assert!(path.starts_with(&prefix), "{path}");
        path[prefix.len()..].to_string()
    }

    #[tokio::test]
    async fn a_person_link_is_created_listed_and_revoked() {
        let f = fixture().await;
        let links = format!("{}/links", f.base());
        let link = ok(
            &f.app,
            "POST",
            &links,
            &f.cookie,
            Some(json!({"kind": "person", "target_id": f.red})),
        )
        .await;
        let token = token(&link, &f.ev.slug);
        assert!(token.len() >= 32, "{token}");
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "{token}"
        );
        assert_eq!(
            (&link["kind"], &link["target_id"]),
            (&json!("person"), &json!(f.red))
        );
        assert_eq!(link["label"], "Photos picked for you");
        assert_eq!(
            (&link["revoked"], &link["visits"]),
            (&json!(false), &json!(0))
        );
        assert!(link["created_at"].as_i64().unwrap() > 1_700_000_000);
        // The token is stored as sent, so the owner can copy the link again.
        let row = f
            .app
            .state
            .store
            .link_by_token(f.ev.id, &token)
            .unwrap()
            .unwrap();
        assert_eq!(row.id, link["id"].as_i64().unwrap());
        // Sharing a person pins it.
        assert_eq!(
            super::super::people::tests::Fixture::person(&f.people().await, f.red)["pinned"],
            true
        );

        let list = ok(&f.app, "GET", &links, &f.cookie, None).await;
        assert_eq!(list, json!([link.clone()]));

        // A name becomes the label.
        ok(
            &f.app,
            "PATCH",
            &format!("{}/people/{}", f.base(), f.red),
            &f.cookie,
            Some(json!({"name": "Asha"})),
        )
        .await;
        let list = ok(&f.app, "GET", &links, &f.cookie, None).await;
        assert_eq!(list[0]["label"], "Asha");

        let revoke = format!("{links}/{}/revoke", link["id"]);
        let revoked = ok(&f.app, "POST", &revoke, &f.cookie, None).await;
        assert_eq!(
            (&revoked["revoked"], &revoked["path"]),
            (&json!(true), &link["path"])
        );
        assert_eq!(
            ok(&f.app, "POST", &revoke, &f.cookie, None).await,
            revoked,
            "revoking twice is one revocation"
        );
        let list = ok(&f.app, "GET", &links, &f.cookie, None).await;
        assert_eq!(list, json!([revoked]));

        let (status, _) = refused(
            &f.app,
            "POST",
            &format!("{links}/999999/revoke"),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        for body in [
            json!({"kind": "person", "target_id": 999_999}),
            json!({"kind": "family", "target_id": 999_999}),
            json!({"kind": "photo", "target_id": f.red}),
        ] {
            let (status, code) =
                refused(&f.app, "POST", &links, &f.cookie, Some(body.clone())).await;
            assert_eq!(
                (status, code.as_str()),
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
                "{body}"
            );
        }
        // Another event's link can't be revoked through this one.
        let beta = f.app.seed_event("Beta", "pw", &[]).await;
        let (status, _) = refused(
            &f.app,
            "POST",
            &format!("/events/{}/links/{}/revoke", beta.id, link["id"]),
            &f.cookie,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            ok(
                &f.app,
                "GET",
                &format!("/events/{}/links", beta.id),
                &f.cookie,
                None
            )
            .await,
            json!([])
        );
    }

    #[tokio::test]
    async fn links_off_refuses_new_links() {
        let f = fixture().await;
        set_features(
            &f.app,
            f.ev.id,
            EventFeaturesPatch {
                person_links: Some(false),
                ..Default::default()
            },
        );
        let resp = super::super::people::tests::send(
            &f.app,
            "POST",
            &format!("{}/links", f.base()),
            &f.cookie,
            Some(json!({"kind": "person", "target_id": f.red})),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        let body = crate::testing::body_json(resp).await;
        assert_eq!(body["error"], "links_off");
        assert_eq!(
            body["message"],
            "Person links are turned off for this event."
        );
        assert!(f.app.state.store.list_links(f.ev.id).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_suggested_family_cannot_be_shared() {
        let f = fixture().await;
        let links = format!("{}/links", f.base());
        let body = json!({"kind": "family", "target_id": f.family});
        let (status, code) = refused(&f.app, "POST", &links, &f.cookie, Some(body.clone())).await;
        assert_eq!(
            (status, code.as_str()),
            (StatusCode::CONFLICT, "family_not_accepted")
        );
        assert!(f.app.state.store.list_links(f.ev.id).unwrap().is_empty());

        let family = format!("{}/families/{}", f.base(), f.family);
        ok(
            &f.app,
            "PATCH",
            &family,
            &f.cookie,
            Some(json!({"status": "accepted"})),
        )
        .await;
        let link = ok(&f.app, "POST", &links, &f.cookie, Some(body.clone())).await;
        assert_eq!(
            (&link["kind"], &link["target_id"]),
            (&json!("family"), &json!(f.family))
        );
        assert_eq!(link["label"], "Family photos");

        // Dismissed again: no new link.
        ok(
            &f.app,
            "PATCH",
            &family,
            &f.cookie,
            Some(json!({"status": "dismissed"})),
        )
        .await;
        let (status, code) = refused(&f.app, "POST", &links, &f.cookie, Some(body)).await;
        assert_eq!(
            (status, code.as_str()),
            (StatusCode::CONFLICT, "family_not_accepted")
        );
    }

    /// A dismissed family's link no longer works, so it is listed as revoked; accepting the
    /// family again brings it back. Revoking it for real keeps it revoked.
    #[tokio::test]
    async fn a_dismissed_familys_link_shows_as_revoked() {
        let f = fixture().await;
        let links = format!("{}/links", f.base());
        let family = format!("{}/families/{}", f.base(), f.family);
        ok(
            &f.app,
            "PATCH",
            &family,
            &f.cookie,
            Some(json!({"status": "accepted"})),
        )
        .await;
        let body = json!({"kind": "family", "target_id": f.family});
        let link = ok(&f.app, "POST", &links, &f.cookie, Some(body)).await;
        let person = ok(
            &f.app,
            "POST",
            &links,
            &f.cookie,
            Some(json!({"kind": "person", "target_id": f.red})),
        )
        .await;
        assert_eq!(link["revoked"], false);

        let revoked_flags = |list: &Value| -> Vec<bool> {
            list.as_array()
                .unwrap()
                .iter()
                .map(|l| l["revoked"].as_bool().unwrap())
                .collect()
        };
        ok(
            &f.app,
            "PATCH",
            &family,
            &f.cookie,
            Some(json!({"status": "dismissed"})),
        )
        .await;
        let list = ok(&f.app, "GET", &links, &f.cookie, None).await;
        assert_eq!(revoked_flags(&list), [true, false], "{list}");
        assert!(
            !f.app
                .state
                .store
                .link_live(link["id"].as_i64().unwrap())
                .unwrap()
        );
        assert_eq!(list[1], person, "the person link is untouched");

        ok(
            &f.app,
            "PATCH",
            &family,
            &f.cookie,
            Some(json!({"status": "accepted"})),
        )
        .await;
        let list = ok(&f.app, "GET", &links, &f.cookie, None).await;
        assert_eq!(revoked_flags(&list), [false, false], "{list}");

        // Revoked for real: it stays revoked whatever the family's status.
        let revoke = format!("{links}/{}/revoke", link["id"]);
        assert_eq!(
            ok(&f.app, "POST", &revoke, &f.cookie, None).await["revoked"],
            true
        );
        ok(
            &f.app,
            "PATCH",
            &family,
            &f.cookie,
            Some(json!({"status": "accepted"})),
        )
        .await;
        let list = ok(&f.app, "GET", &links, &f.cookie, None).await;
        assert_eq!(revoked_flags(&list), [true, false], "{list}");
    }

    /// Beta's real person and accepted family can't be shared through Alpha.
    #[tokio::test]
    async fn another_events_person_or_family_cannot_be_shared() {
        let f = fixture().await;
        let beta = f
            .app
            .seed_event("Beta", "pw", &[seed("x.png", RED, GREEN)])
            .await;
        let theirs = group_by_colour(&f.app, beta.id, &[RED, GREEN], &[], &[vec![0, 1]]);
        let store = &f.app.state.store;
        let their_family = store.list_families(beta.id).unwrap()[0].id;
        let accept = FamilyPatch {
            status: Some(FamilyStatus::Accepted),
            ..Default::default()
        };
        store.patch_family(beta.id, their_family, &accept).unwrap();
        let before = (
            store.list_people(beta.id, 0.33).unwrap(),
            store.people_inputs(beta.id).unwrap().rev,
        );

        let links = format!("{}/links", f.base());
        for body in [
            json!({"kind": "person", "target_id": theirs[0]}),
            json!({"kind": "family", "target_id": their_family}),
        ] {
            let (status, code) =
                refused(&f.app, "POST", &links, &f.cookie, Some(body.clone())).await;
            assert_eq!(
                (status, code.as_str()),
                (StatusCode::UNPROCESSABLE_ENTITY, "invalid"),
                "{body}"
            );
        }
        assert!(store.list_links(f.ev.id).unwrap().is_empty());
        assert!(store.list_links(beta.id).unwrap().is_empty());
        let after = (
            store.list_people(beta.id, 0.33).unwrap(),
            store.people_inputs(beta.id).unwrap().rev,
        );
        assert_eq!(after, before, "Beta unchanged (nobody pinned, no revision)");
    }

    #[tokio::test]
    async fn tokens_are_unique() {
        let f = fixture().await;
        let links = format!("{}/links", f.base());
        let mut tokens = HashSet::new();
        for _ in 0..100 {
            let link = ok(
                &f.app,
                "POST",
                &links,
                &f.cookie,
                Some(json!({"kind": "person", "target_id": f.blue})),
            )
            .await;
            tokens.insert(token(&link, &f.ev.slug));
        }
        assert_eq!(tokens.len(), 100);
        assert_eq!(
            ok(&f.app, "GET", &links, &f.cookie, None)
                .await
                .as_array()
                .unwrap()
                .len(),
            100
        );
    }
}
