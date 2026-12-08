//! `POST /not-me`: a guest takes a photo out of their own matches, or puts it back. Stored per
//! guest as photo ids (nothing biometric), so the choice outlives a new selfie and a restart.
//! It shapes only the guest's own views (`mine`, `family`, `together`); `all` and `link` list
//! the photo as before, and it still opens by id.

use std::collections::HashSet;

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use pf_core::api::NotMeRequest;
use pf_core::types::PhotoId;
use pf_search::PhotoMatch;

use super::{accessible_photo, invalid};
use crate::auth::GuestSession;
use crate::error::{ApiResult, db};
use crate::state::AppState;

/// `POST /not-me` (`NotMeRequest`): 204. 404 `not_found` for a photo the guest may not open.
pub(super) async fn set(
    State(state): State<AppState>,
    session: GuestSession,
    body: Result<Json<NotMeRequest>, JsonRejection>,
) -> ApiResult<StatusCode> {
    let Json(req) = body.map_err(|_| invalid("Send a photo id and whether it is you."))?;
    let photo = accessible_photo(&state, &session, req.photo_id).await?;
    let guest = session.guest.id;
    db(&state, move |s| s.set_not_me(guest, photo.id, req.not_me)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The guest's "Not me" photos.
pub(super) async fn not_me_ids(
    state: &AppState,
    session: &GuestSession,
) -> ApiResult<HashSet<PhotoId>> {
    let guest = session.guest.id;
    db(state, move |s| s.not_me_ids(guest)).await
}

/// `matches` without the guest's "Not me" photos.
pub(super) async fn without_not_me(
    state: &AppState,
    session: &GuestSession,
    matches: Vec<PhotoMatch>,
) -> ApiResult<Vec<PhotoMatch>> {
    let gone = not_me_ids(state, session).await?;
    Ok(matches
        .into_iter()
        .filter(|m| !gone.contains(&m.photo_id))
        .collect())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};

    use crate::testing::{SeedPhoto, body_json, call, test_app};

    #[tokio::test]
    async fn people_routes_need_a_session() {
        let app = test_app().await;
        let photo = SeedPhoto {
            rel_path: "a.png",
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Alpha", "pw", &[photo]).await;
        let base = format!("/e/{}/api", ev.slug);
        for router in [&app.local, &app.public] {
            let requests = [
                Request::get(format!("{base}/family"))
                    .body(Body::empty())
                    .unwrap(),
                Request::post(format!("{base}/family/clear"))
                    .body(Body::empty())
                    .unwrap(),
                Request::post(format!("{base}/not-me"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"photo_id":1,"not_me":true}"#))
                    .unwrap(),
            ];
            for req in requests {
                let what = format!("{} {}", req.method(), req.uri());
                let resp = call(router, req).await;
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{what}");
                assert_eq!(body_json(resp).await["error"], "unauthorized", "{what}");
            }
        }
    }

    use std::collections::HashSet;

    use pf_core::api::LinkKind;
    use serde_json::json;

    use super::super::people_fx::{GREEN, Px, RED, fixture};

    async fn not_me(px: &Px, cookie: &str, id: i64, on: bool) -> StatusCode {
        px.post(cookie, "not-me", json!({"photo_id": id, "not_me": on}))
            .await
            .status()
    }

    #[tokio::test]
    async fn not_me_removes_a_photo_from_my_views_only() {
        let px = fixture().await;
        px.allow_all(true);
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        px.selfie(&cookie, GREEN, GREEN, true).await;
        let r2 = px.id("r2.png");
        let before = px.page(&cookie, "scope=mine&limit=200").await.total;
        assert_eq!(not_me(&px, &cookie, r2, true).await, StatusCode::NO_CONTENT);
        assert_eq!(
            not_me(&px, &cookie, r2, true).await,
            StatusCode::NO_CONTENT,
            "twice"
        );
        for scope in ["mine", "family"] {
            assert!(!px.listed(&cookie, scope).await.contains(&r2), "{scope}");
            assert!(!px.photo_ids(&cookie, scope).await.contains(&r2), "{scope}");
        }
        assert_eq!(
            px.page(&cookie, "scope=mine&limit=200").await.total,
            before - 1
        );
        assert_eq!(
            px.listed_set(&cookie, "mine").await,
            px.ids(&["r1.png", "rg.png"])
        );
        // `together` too: take out the one photo with both.
        let rg = px.id("rg.png");
        assert_eq!(px.listed(&cookie, "together").await, vec![rg]);
        not_me(&px, &cookie, rg, true).await;
        assert!(px.listed(&cookie, "together").await.is_empty());
        assert!(px.photo_ids(&cookie, "together").await.is_empty());
        // Still in `all`, and still opens.
        assert!(px.listed(&cookie, "all").await.contains(&r2));
        assert_eq!(px.routes(&cookie, r2).await, [StatusCode::OK; 3]);
        px.allow_all(false);
        assert_eq!(px.routes(&cookie, r2).await, [StatusCode::OK; 3]);
        assert_eq!(px.zip_count(&cookie, &[r2]).await, 1);
    }

    #[tokio::test]
    async fn not_me_survives_a_new_selfie() {
        let px = fixture().await;
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        let r2 = px.id("r2.png");
        not_me(&px, &cookie, r2, true).await;
        px.selfie(&cookie, RED, RED, false).await;
        assert!(!px.listed(&cookie, "mine").await.contains(&r2));
        // A restart forgets the selfie, not the choice.
        px.app.state.guest_mem.forget(px.guest_id("Ann"));
        px.selfie(&cookie, RED, RED, false).await;
        assert!(!px.listed(&cookie, "mine").await.contains(&r2));
        assert_eq!(
            not_me(&px, &cookie, r2, false).await,
            StatusCode::NO_CONTENT
        );
        assert!(px.listed(&cookie, "mine").await.contains(&r2));
        assert!(px.photo_ids(&cookie, "mine").await.contains(&r2));
    }

    #[tokio::test]
    async fn not_me_on_a_photo_i_cannot_open_is_404() {
        let px = fixture().await;
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        let guest = px.guest_id("Ann");
        for id in [px.id("g1.png"), 999_999] {
            assert_eq!(not_me(&px, &cookie, id, true).await, StatusCode::NOT_FOUND);
        }
        assert!(px.app.state.store.not_me_ids(guest).unwrap().is_empty());
        // A malformed body is refused.
        let resp = px.post(&cookie, "not-me", json!({"photo_id": "x"})).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn another_guest_is_not_affected() {
        let px = fixture().await;
        let ann = px.enter("Ann", None).await;
        let bob = px.enter("Bob", None).await;
        for cookie in [&ann, &bob] {
            px.selfie(cookie, RED, RED, false).await;
        }
        let r2 = px.id("r2.png");
        not_me(&px, &ann, r2, true).await;
        assert!(!px.listed(&ann, "mine").await.contains(&r2));
        assert!(px.listed(&bob, "mine").await.contains(&r2));
        assert_eq!(
            px.app.state.store.not_me_ids(px.guest_id("Ann")).unwrap(),
            HashSet::from([r2])
        );
    }

    #[tokio::test]
    async fn not_me_leaves_link_photos_alone() {
        let px = fixture().await;
        let green = px.people(&[GREEN])[0];
        let (link, token) = px.link(LinkKind::Person, green);
        let cookie = px.enter("Lena", Some(&token)).await;
        let g1 = px.id("g1.png");
        assert_eq!(not_me(&px, &cookie, g1, true).await, StatusCode::NO_CONTENT);
        assert_eq!(px.listed(&cookie, "link").await, px.link_photos(link));
    }
}
