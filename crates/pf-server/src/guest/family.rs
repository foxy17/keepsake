//! Family members a guest adds with another selfie (`POST /selfie?member=1`), and the two views
//! they open: `scope=family` (photos with the guest or any member) and `scope=together` (photos
//! with all of them). The members' embeddings live only in `GuestMemory`, like the guest's own
//! selfie; nothing about them is written to disk. `GET /family` and `POST /family/clear` report
//! and forget them. Clearing narrows the guest's allowed set to their own matches at once.

use std::collections::HashMap;

use axum::extract::{Json, State};
use axum::http::StatusCode;
use pf_core::api::FamilyInfo;
use pf_core::config::FAMILY_MEMBERS_MAX;
use pf_core::types::PhotoId;
use pf_search::PhotoMatch;

use super::{no_selfie, refresh_matches, search_all};
use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// 403 `family_off`.
pub(super) fn family_off() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "family_off",
        "Adding family members is turned off for this event.",
    )
}

/// 409 `no_family`.
fn no_family() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "no_family",
        "Add a family member to see these photos.",
    )
}

/// 409 `family_full`.
pub(super) fn family_full() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "family_full",
        format!("You can add up to {FAMILY_MEMBERS_MAX} family members."),
    )
}

fn info_of(state: &AppState, session: &GuestSession) -> FamilyInfo {
    FamilyInfo {
        count: u32::try_from(state.guest_mem.family(session.guest.id).len()).unwrap_or(u32::MAX),
        max: u32::try_from(FAMILY_MEMBERS_MAX).unwrap_or(u32::MAX),
    }
}

/// `GET /family`: how many family members the guest added, and how many they may.
pub(super) async fn info(
    State(state): State<AppState>,
    session: GuestSession,
) -> ApiResult<Json<FamilyInfo>> {
    Ok(Json(info_of(&state, &session)))
}

/// `POST /family/clear`: forgets every family member the guest added, and narrows the guest's
/// allowed set to their own matches at once.
pub(super) async fn clear(
    State(state): State<AppState>,
    session: GuestSession,
) -> ApiResult<Json<FamilyInfo>> {
    let guest = session.guest.id;
    state.guest_mem.clear_family(guest);
    if let Some(selfie) = state.guest_mem.selfie(guest) {
        let (st, event) = (state.clone(), session.event.clone());
        tokio::task::spawn_blocking(move || refresh_matches(&st, &event, guest, &selfie, 0))
            .await
            .map_err(ApiError::internal)?
            .map_err(ApiError::from)?;
    }
    Ok(Json(info_of(&state, &session)))
}

/// The photos of `scope=family` (`together` false: any of the guest and their members, scored
/// by the highest) or `scope=together` (all of them, scored by the lowest), best score first.
/// Refreshes the guest's allowed set like a search of their own. 403 `family_off`, 409
/// `no_selfie`, 409 `no_family`.
pub(super) async fn family_matches(
    state: &AppState,
    session: &GuestSession,
    adjust: Option<i8>,
    together: bool,
) -> ApiResult<Vec<PhotoMatch>> {
    if !session.event.features.guest_family {
        return Err(family_off());
    }
    let guest = session.guest.id;
    let selfie = state.guest_mem.selfie(guest).ok_or_else(no_selfie)?;
    let members = state.guest_mem.family(guest);
    if members.is_empty() {
        return Err(no_family());
    }
    let (state, event) = (state.clone(), session.event.clone());
    let searched = tokio::task::spawn_blocking(move || {
        let mut embeddings: Vec<&[f32]> = vec![selfie.as_slice()];
        embeddings.extend(members.iter().map(|m| m.as_slice()));
        let searched = search_all(&state, &event, &embeddings, adjust.unwrap_or(0))?;
        state
            .guest_mem
            .set_allowed_with_family(guest, searched.allowed, searched.family_allowed);
        Ok::<_, pf_core::Error>(searched.matches)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::from)?;
    Ok(combine(&searched, together))
}

/// One list from each embedding's matches: any (highest score) or all (lowest score), best
/// first, then by id.
fn combine(lists: &[Vec<PhotoMatch>], together: bool) -> Vec<PhotoMatch> {
    let mut found: HashMap<PhotoId, (f32, usize)> = HashMap::new();
    for list in lists {
        let mut best: HashMap<PhotoId, f32> = HashMap::new();
        for m in list {
            let s = best.entry(m.photo_id).or_insert(m.score);
            *s = s.max(m.score);
        }
        for (id, score) in best {
            found
                .entry(id)
                .and_modify(|(s, n)| {
                    *s = if together { s.min(score) } else { s.max(score) };
                    *n += 1;
                })
                .or_insert((score, 1));
        }
    }
    let mut out: Vec<PhotoMatch> = found
        .into_iter()
        .filter(|(_, (_, n))| !together || *n == lists.len())
        .map(|(photo_id, (score, _))| PhotoMatch { photo_id, score })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.photo_id.cmp(&b.photo_id))
    });
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use axum::http::StatusCode;
    use pf_core::api::{EventFeaturesPatch, FamilyInfo, SelfieStatus};
    use pf_core::config::FAMILY_MEMBERS_MAX;
    use serde_json::json;

    use super::super::people_fx::{BLUE, GREEN, Px, RED, embedding, fixture};
    use super::*;
    use crate::testing::body_json;

    fn m(photo_id: i64, score: f32) -> PhotoMatch {
        PhotoMatch { photo_id, score }
    }

    #[test]
    fn views_combine_by_highest_and_lowest_score() {
        let me = vec![m(1, 0.9), m(2, 0.5)];
        let kid = vec![m(2, 0.8), m(3, 0.7)];
        let lists = [me, kid];
        assert_eq!(combine(&lists, false), [m(1, 0.9), m(2, 0.8), m(3, 0.7)]);
        assert_eq!(combine(&lists, true), [m(2, 0.5)]);
        assert!(combine(&[vec![m(1, 0.9)], vec![]], true).is_empty());
    }

    async fn family_info(px: &Px, cookie: &str) -> FamilyInfo {
        let resp = px.get(cookie, "family").await;
        assert_eq!(resp.status(), StatusCode::OK);
        serde_json::from_value(body_json(resp).await).unwrap()
    }

    #[tokio::test]
    async fn a_member_adds_two_views() {
        let px = fixture().await;
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        let red = px.ids(&["r1.png", "r2.png", "rg.png"]);
        let green = px.ids(&["rg.png", "g1.png", "gb.png"]);
        assert_eq!(px.listed_set(&cookie, "mine").await, red);

        let done = px.selfie(&cookie, GREEN, GREEN, true).await;
        assert_eq!(
            done,
            SelfieStatus::Done { match_count: 3 },
            "the member's own count"
        );
        assert_eq!(
            family_info(&px, &cookie).await,
            FamilyInfo { count: 1, max: 6 }
        );

        let family = px.listed_set(&cookie, "family").await;
        assert_eq!(family, red.union(&green).copied().collect::<HashSet<_>>());
        assert_eq!(px.listed(&cookie, "together").await, vec![px.id("rg.png")]);
        assert_eq!(
            px.listed_set(&cookie, "mine").await,
            red,
            "mine is still mine"
        );
        for scope in ["family", "together"] {
            let page = px.page(&cookie, &format!("scope={scope}&limit=200")).await;
            assert!(page.items.iter().all(|i| i.score.is_some()), "{scope}");
            let ids: HashSet<i64> = px.photo_ids(&cookie, scope).await.into_iter().collect();
            assert_eq!(ids, px.listed_set(&cookie, scope).await, "{scope}");
        }
        // Best first: the together photo's score is its lowest, the family view's its highest.
        let family = px.page(&cookie, "scope=family&limit=200").await;
        let scores: Vec<f32> = family.items.iter().map(|i| i.score.unwrap()).collect();
        assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");

        let info = body_json(px.get(&cookie, "event").await).await;
        assert_eq!(info["session"]["family_count"], 1);
    }

    #[tokio::test]
    async fn members_need_an_own_selfie_and_the_setting() {
        let px = fixture().await;
        let cookie = px.enter("Ann", None).await;
        let resp = px.post_selfie(&cookie, GREEN, GREEN, true).await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        assert_eq!(body_json(resp).await["error"], "no_selfie");
        for scope in ["family", "together"] {
            assert_eq!(
                px.refused(&cookie, &format!("photos?scope={scope}")).await,
                (StatusCode::CONFLICT, "no_selfie".into())
            );
        }
        px.selfie(&cookie, RED, RED, false).await;
        for scope in ["family", "together"] {
            for uri in [
                format!("photos?scope={scope}"),
                format!("photo-ids?scope={scope}"),
            ] {
                assert_eq!(
                    px.refused(&cookie, &uri).await,
                    (StatusCode::CONFLICT, "no_family".into()),
                    "{uri}"
                );
            }
        }
        px.selfie(&cookie, GREEN, GREEN, true).await;
        let g1 = px.id("g1.png");
        assert!(px.opens(&cookie, g1).await, "the member's photo opens");
        px.features(EventFeaturesPatch {
            guest_family: Some(false),
            ..Default::default()
        });
        assert!(
            !px.opens(&cookie, g1).await,
            "off closes the member's photos at once, without a list call"
        );
        assert!(px.opens(&cookie, px.id("r1.png")).await, "own matches stay");
        px.features(EventFeaturesPatch {
            guest_family: Some(true),
            ..Default::default()
        });
        assert!(px.opens(&cookie, g1).await, "on again opens them again");
        px.features(EventFeaturesPatch {
            guest_family: Some(false),
            ..Default::default()
        });
        let resp = px.post_selfie(&cookie, BLUE, BLUE, true).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(body_json(resp).await["error"], "family_off");
        for scope in ["family", "together"] {
            assert_eq!(
                px.refused(&cookie, &format!("photos?scope={scope}")).await,
                (StatusCode::FORBIDDEN, "family_off".into())
            );
        }
        let info = body_json(px.get(&cookie, "event").await).await;
        assert_eq!(info["guest_family"], false);
        assert!(info["session"].get("family_count").is_none());
        // Off, a member already added stops widening what the guest may open.
        px.listed(&cookie, "mine").await;
        assert!(!px.opens(&cookie, g1).await);
    }

    #[tokio::test]
    async fn seven_members_is_one_too_many() {
        let px = fixture().await;
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        let guest = px.guest_id("Ann");
        for _ in 1..FAMILY_MEMBERS_MAX {
            px.app
                .state
                .guest_mem
                .add_family(guest, embedding(BLUE))
                .unwrap();
        }
        // The sixth through the route, the seventh refused before any work.
        assert!(matches!(
            px.selfie(&cookie, GREEN, GREEN, true).await,
            SelfieStatus::Done { .. }
        ));
        assert_eq!(family_info(&px, &cookie).await.count, 6);
        let resp = px.post_selfie(&cookie, GREEN, GREEN, true).await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        assert_eq!(body_json(resp).await["error"], "family_full");
        assert_eq!(
            px.app.state.guest_mem.family(guest).len(),
            FAMILY_MEMBERS_MAX
        );
    }

    #[tokio::test]
    async fn clearing_members_removes_the_views() {
        let px = fixture().await;
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        px.selfie(&cookie, GREEN, GREEN, true).await;
        let resp = px.post(&cookie, "family/clear", json!(null)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let info: FamilyInfo = serde_json::from_value(body_json(resp).await).unwrap();
        assert_eq!(info, FamilyInfo { count: 0, max: 6 });
        assert_eq!(family_info(&px, &cookie).await.count, 0);
        assert_eq!(
            px.refused(&cookie, "photos?scope=family").await,
            (StatusCode::CONFLICT, "no_family".into())
        );
        assert!(px.app.state.guest_mem.selfie(px.guest_id("Ann")).is_some());
    }

    #[tokio::test]
    async fn member_photos_open_when_all_photos_is_off_and_close_on_clear() {
        let px = fixture().await;
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        let b1 = px.id("b1.png");
        assert!(!px.opens(&cookie, b1).await);
        px.selfie(&cookie, BLUE, BLUE, true).await;
        assert_eq!(px.routes(&cookie, b1).await, [StatusCode::OK; 3]);
        assert_eq!(px.zip_count(&cookie, &[b1]).await, 1);
        // Retaking the own selfie keeps the members' photos open.
        px.selfie(&cookie, RED, RED, false).await;
        assert!(px.opens(&cookie, b1).await);

        // Clearing narrows the allowed set at once, without a list call.
        px.post(&cookie, "family/clear", json!(null)).await;
        assert_eq!(px.routes(&cookie, b1).await, [StatusCode::NOT_FOUND; 3]);
        assert!(px.opens(&cookie, px.id("r1.png")).await);
    }

    /// Row counts (and, where nothing may change, the rows) of every table a guest action could
    /// reach through the store's public reads.
    fn snapshot(px: &Px, guest: i64) -> Vec<String> {
        let s = &px.app.state.store;
        let ev = px.ev.id;
        let inputs = s.people_inputs(ev).unwrap();
        let families = s.list_families(ev).unwrap();
        vec![
            format!("events {:?}", s.list_events().unwrap()),
            format!("photos {:?}", s.list_photo_files(ev).unwrap()),
            format!("faces {:?}", inputs.faces),
            format!("persons {:?}", inputs.people),
            format!("person_pins {:?}", inputs.pins),
            format!("person_distinct {:?}", inputs.distinct),
            format!(
                "merge_suggestions {:?}",
                s.list_merge_suggestions(ev).unwrap()
            ),
            format!("families {families:?}"),
            format!("share_links {:?}", s.list_links(ev).unwrap()),
            format!("guests {}", s.list_guests(Some(ev)).unwrap().len()),
            format!("guest_not_me {:?}", s.not_me_ids(guest).unwrap()),
            format!(
                "photo_exclusions {:?}",
                s.list_excluded_photo_ids(ev).unwrap()
            ),
            format!("index_errors {:?}", s.list_index_errors(ev).unwrap()),
            format!("cleanup {:?}", s.list_shared_cleanup(ev).unwrap()),
            format!(
                "uploads {:?}",
                [
                    pf_core::api::UploadStatus::Pending,
                    pf_core::api::UploadStatus::Approved,
                    pf_core::api::UploadStatus::Rejected,
                ]
                .map(|st| s.count_uploads(ev, st).unwrap())
            ),
        ]
    }

    #[tokio::test]
    async fn family_selfies_never_touch_the_database() {
        let px = fixture().await;
        px.people(&[RED, GREEN]);
        let cookie = px.enter("Ann", None).await;
        px.selfie(&cookie, RED, RED, false).await;
        let guest = px.guest_id("Ann");
        let before = snapshot(&px, guest);
        px.selfie(&cookie, GREEN, GREEN, true).await;
        px.listed(&cookie, "family").await;
        px.listed(&cookie, "together").await;
        family_info(&px, &cookie).await;
        assert_eq!(snapshot(&px, guest), before);
        px.post(&cookie, "family/clear", json!(null)).await;
        assert_eq!(snapshot(&px, guest), before);
    }
}
