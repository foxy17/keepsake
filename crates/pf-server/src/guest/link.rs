//! Person and family links (`/e/{slug}/?k=<token>`). A visitor enters through one with the
//! event password like anyone else and becomes an ordinary guest row that remembers the link
//! (`guests.link_id`). While the link is live, its photos (the shared photos where the person,
//! or any member of the family, is a main subject) are listed under `scope=link` and may be
//! opened without a selfie.
//!
//! A link is live when the store says so (not revoked; its person exists, or its family exists
//! and is accepted), it belongs to the event and "Person links allowed" is on. Expiry and Closed
//! are checked for every guest request and every entry anyway. A link that is not live grants
//! nothing from the next request on: `scope=link` is 410 `link_gone` and the link's photos are
//! dropped from the guest's memory.
//!
//! The guest's memory holds the link's photo set with what it was computed from
//! ([`LinkStamp`]). A photo opened on the strength of that set alone is checked against the
//! link in the same database call that reads it ([`check`]): a dead link grants nothing, and a
//! set computed before an owner correction, a regroup that wrote people, a sharing change or a
//! new background-face ratio is computed again first.

use std::collections::HashSet;

use axum::http::StatusCode;
use pf_core::types::GuestId;
use pf_core::types::PhotoId;
use pf_store::{EventRow, LinkRow, Store};

use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult, db};
use crate::guest_mem::LinkStamp;
use crate::state::AppState;

/// 410 `link_gone`.
pub(super) fn link_gone() -> ApiError {
    ApiError::new(
        StatusCode::GONE,
        "link_gone",
        "This link is no longer active. Ask the hosts for a new one.",
    )
}

/// The event lets links work at all: "Person links allowed" and "People grouping" are both on.
/// With grouping off the People tab is hidden, so the owner could not see or revoke a link.
pub(super) fn links_on(event: &EventRow) -> bool {
    event.features.person_links && event.features.people_enabled
}

/// Blocking: whether the link `link` of `event` is live.
pub(super) fn live(store: &Store, event: &EventRow, link: i64) -> pf_core::Result<bool> {
    Ok(links_on(event) && store.link_live(link)?)
}

/// Blocking: the event's live link with this token, if there is one.
pub(super) fn live_by_token(
    store: &Store,
    event: &EventRow,
    token: &str,
) -> pf_core::Result<Option<LinkRow>> {
    if !links_on(event) {
        return Ok(None);
    }
    match store.link_by_token(event.id, token)? {
        Some(link) if store.link_live(link.id)? => Ok(Some(link)),
        _ => Ok(None),
    }
}

/// Blocking: the label of the guest's link while it is live.
pub(super) fn live_label(
    store: &Store,
    event: &EventRow,
    link: Option<i64>,
) -> pf_core::Result<Option<String>> {
    match link {
        Some(link) if live(store, event, link)? => store.link_label(link),
        _ => Ok(None),
    }
}

/// Blocking: what a link's photo set computed now would be computed from, read afresh (not
/// from the row the request loaded) in the database call that computes or checks the set. The
/// regroup count is read first and the whole stamp before the set, so a change landing in
/// between makes the stored stamp stale rather than the set.
fn stamp_now(store: &Store, event: &EventRow, link: i64) -> pf_core::Result<LinkStamp> {
    let people_generation = pf_indexer::people_generation(event.id);
    let row = store.get_event(event.id)?.ok_or(pf_core::Error::NotFound)?;
    Ok(LinkStamp {
        link_id: link,
        people_rev: row.people_rev,
        people_generation,
        exclusion_rev: store.exclusion_rev(event.id)?,
        bg_face_ratio: row.features.bg_face_ratio,
    })
}

/// Blocking: the link's photo set now, with its stamp.
pub(super) fn photo_set(
    store: &Store,
    event: &EventRow,
    link: i64,
) -> pf_core::Result<(HashSet<PhotoId>, LinkStamp)> {
    let stamp = stamp_now(store, event, link)?;
    let ids = store.link_photo_ids(link, stamp.bg_face_ratio)?;
    Ok((ids.into_iter().collect(), stamp))
}

/// What the database says about the guest's link, for a photo the guest's memory says the link
/// grants.
pub(super) enum LinkCheck {
    /// Not live: grants nothing.
    Dead,
    /// Live, and the memory's set is current.
    Current,
    /// Live, but the memory's set was stale: the set now.
    Recomputed(HashSet<PhotoId>, LinkStamp),
}

impl LinkCheck {
    /// Whether the link grants `photo` (which the memory's set holds).
    pub(super) fn grants(&self, photo: PhotoId) -> bool {
        match self {
            LinkCheck::Dead => false,
            LinkCheck::Current => true,
            LinkCheck::Recomputed(ids, _) => ids.contains(&photo),
        }
    }

    /// Brings the guest's memory in line: forgets a dead link's set, stores a recomputed one.
    pub(super) fn remember(self, state: &AppState, guest: GuestId) {
        match self {
            LinkCheck::Dead => state.guest_mem.clear_link_allowed(guest),
            LinkCheck::Current => {}
            LinkCheck::Recomputed(ids, stamp) => {
                state.guest_mem.set_link_allowed_at(guest, ids, stamp);
            }
        }
    }
}

/// Blocking: checks the link (`held` is the stamp of the guest's set) before the set grants a
/// photo: live, and computed from the current people, sharing and background-face ratio.
pub(super) fn check(
    store: &Store,
    event: &EventRow,
    link: i64,
    held: Option<LinkStamp>,
) -> pf_core::Result<LinkCheck> {
    if !live(store, event, link)? {
        return Ok(LinkCheck::Dead);
    }
    let stamp = stamp_now(store, event, link)?;
    if held == Some(stamp) {
        return Ok(LinkCheck::Current);
    }
    let ids = store.link_photo_ids(link, stamp.bg_face_ratio)?;
    Ok(LinkCheck::Recomputed(ids.into_iter().collect(), stamp))
}

/// The photos the session's link grants, by `rel_path`; they replace the guest's link set.
/// 404 `not_found` for a guest who did not come in through a link; 410 `link_gone`, and the
/// link set is dropped, when the link is no longer live.
pub(super) async fn link_photos(
    state: &AppState,
    session: &GuestSession,
) -> ApiResult<Vec<PhotoId>> {
    let link = session.guest.link_id.ok_or_else(ApiError::not_found)?;
    let event = session.event.clone();
    let found = db(state, move |s| {
        if live(s, &event, link)? {
            let stamp = stamp_now(s, &event, link)?;
            Ok(Some((s.link_photo_ids(link, stamp.bg_face_ratio)?, stamp)))
        } else {
            Ok(None)
        }
    })
    .await?;
    let guest = session.guest.id;
    match found {
        Some((ids, stamp)) => {
            state.guest_mem.set_link_allowed_at(
                guest,
                ids.iter().copied().collect::<HashSet<_>>(),
                stamp,
            );
            Ok(ids)
        }
        None => {
            state.guest_mem.clear_link_allowed(guest);
            Err(link_gone())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use axum::http::StatusCode;
    use pf_core::api::{
        DownloadMode, EventFeaturesPatch, FamilyStatus, GuestSessionInfo, LinkKind, LogKind,
    };
    use pf_store::{EventUpdate, LogFilter};
    use serde_json::json;

    use super::super::people_fx::{BLUE, GREEN, Px, RED, fixture};
    use crate::error::now;
    use crate::expiry::test_times::set_expiry;
    use crate::testing::body_json;

    const ALL: [&str; 7] = [
        "r1.png", "r2.png", "rg.png", "g1.png", "gb.png", "b1.png", "k.png",
    ];

    /// A link to the GREEN person and a visitor who came in through it.
    async fn green_visitor(px: &Px) -> (i64, String, String) {
        let green = px.people(&[GREEN])[0];
        let (link, token) = px.link(LinkKind::Person, green);
        let cookie = px.enter("Lena", Some(&token)).await;
        (link, token, cookie)
    }

    #[tokio::test]
    async fn a_link_visitor_sees_the_persons_photos_without_a_selfie() {
        let px = fixture().await;
        let (link, _, cookie) = green_visitor(&px).await;
        let want = px.link_photos(link);
        assert_eq!(
            want.iter().copied().collect::<HashSet<_>>(),
            px.ids(&["rg.png", "g1.png", "gb.png"])
        );
        assert_eq!(px.listed(&cookie, "link").await, want);
        assert_eq!(px.photo_ids(&cookie, "link").await, want);
        let page = px.page(&cookie, "scope=link&limit=200").await;
        assert_eq!(page.total, 3);
        assert!(page.items.iter().all(|i| i.score.is_none()));
        for id in &want {
            assert_eq!(px.routes(&cookie, *id).await, [StatusCode::OK; 3], "{id}");
        }
        assert_eq!(
            px.refused(&cookie, "photos?scope=mine").await,
            (StatusCode::CONFLICT, "no_selfie".into())
        );
        // They may still take a selfie, and it adds their own matches.
        px.selfie(&cookie, RED, RED, false).await;
        assert_eq!(
            px.listed_set(&cookie, "mine").await,
            px.ids(&["r1.png", "r2.png", "rg.png"])
        );
        assert_eq!(px.listed(&cookie, "link").await, want);
    }

    /// `POST /link` with `token` for the session `cookie`.
    async fn attach(px: &Px, cookie: &str, token: &str) -> axum::response::Response {
        px.post(cookie, "link", json!({ "link": token })).await
    }

    #[tokio::test]
    async fn a_signed_in_guest_takes_a_live_link() {
        // "Grandma" came in through the general link and never took a selfie; later the hosts
        // send her a link of her own and she opens it on the same phone.
        let px = fixture().await;
        let people = px.people(&[GREEN, BLUE]);
        let (green, blue) = (people[0], people[1]);
        px.name(green, "Greta Green");
        let (link, token) = px.link(LinkKind::Person, green);
        let cookie = px.enter("Grandma", None).await;
        let guest = px.guest_id("Grandma");
        let g1 = px.id("g1.png");
        assert!(!px.opens(&cookie, g1).await);

        let resp = attach(&px, &cookie, &token).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let info: GuestSessionInfo = serde_json::from_value(body_json(resp).await).unwrap();
        assert_eq!(info.name, "Grandma");
        assert_eq!(info.link_label.as_deref(), Some("Greta Green"));
        assert_eq!(px.guest("Grandma").link_id, Some(link));
        assert!(px.opens(&cookie, g1).await, "at once, without a list call");
        assert_eq!(px.listed(&cookie, "link").await, px.link_photos(link));
        let info = body_json(px.get(&cookie, "event").await).await;
        assert_eq!(info["session"]["link_label"], "Greta Green");
        let rows = |px: &Px| {
            px.app
                .state
                .store
                .query_log(&LogFilter {
                    event_id: Some(px.ev.id),
                    ..Default::default()
                })
                .unwrap()
                .into_iter()
                .filter(|r| r.kind == LogKind::Enter && r.guest_id == Some(guest))
                .map(|r| r.detail)
                .collect::<Vec<_>>()
        };
        // Newest first: the link's row after the plain entry.
        assert_eq!(rows(&px), [json!({ "link_id": link }), json!({})]);
        // The same link again changes nothing and writes no second row.
        assert_eq!(attach(&px, &cookie, &token).await.status(), StatusCode::OK);
        assert_eq!(rows(&px).len(), 2);

        // A shared tablet: another live link replaces the first.
        let (blue_link, blue_token) = px.link(LinkKind::Person, blue);
        let resp = attach(&px, &cookie, &blue_token).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(px.guest("Grandma").link_id, Some(blue_link));
        assert_eq!(px.listed(&cookie, "link").await, px.link_photos(blue_link));
        assert!(
            !px.opens(&cookie, g1).await,
            "the first link's photos are gone"
        );

        // A dead link or an unknown token: 410, and the guest keeps the link they have.
        px.revoke(link);
        for t in [token.as_str(), "nope"] {
            let resp = attach(&px, &cookie, t).await;
            assert_eq!(resp.status(), StatusCode::GONE, "{t}");
            assert_eq!(body_json(resp).await["error"], "link_gone");
        }
        assert_eq!(px.guest("Grandma").link_id, Some(blue_link));

        // No session: 401, nothing changes.
        let resp = attach(&px, "", &blue_token).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        // An empty token is not a link.
        let resp = px.post(&cookie, "link", json!({ "link": " " })).await;
        assert_eq!(resp.status(), StatusCode::GONE);
    }

    #[tokio::test]
    async fn a_link_visitor_is_an_ordinary_guest() {
        let px = fixture().await;
        let green = px.people(&[GREEN])[0];
        px.name(green, "Greta Green");
        let (link, token) = px.link(LinkKind::Person, green);
        let resp = px.enter_with("Lena", "alpha", Some(&token)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let info: GuestSessionInfo = serde_json::from_value(body_json(resp).await).unwrap();
        assert_eq!(info.link_label.as_deref(), Some("Greta Green"));
        assert!(!info.has_selfie);
        let guest = px.guest("Lena");
        assert_eq!(guest.link_id, Some(link));
        assert_eq!(guest.event_id, px.ev.id);
        let log = px
            .app
            .state
            .store
            .query_log(&LogFilter {
                event_id: Some(px.ev.id),
                ..Default::default()
            })
            .unwrap();
        let enter = log
            .iter()
            .find(|r| r.kind == LogKind::Enter && r.guest_id == Some(guest.id))
            .expect("an enter row");
        assert_eq!(enter.detail, json!({ "link_id": link }));
        // A plain guest's enter row is unchanged.
        px.enter("Plain", None).await;
        let plain = px.guest("Plain");
        assert_eq!(plain.link_id, None);

        let cookie = px.enter("Lena again", Some(&token)).await;
        let g1 = px.id("g1.png");
        px.listed(&cookie, "link").await;
        px.update(EventUpdate {
            download_mode: Some(DownloadMode::None),
            ..Default::default()
        });
        let (status, code) = px.refused(&cookie, &format!("photos/{g1}/download")).await;
        assert_eq!(
            (status, code.as_str()),
            (StatusCode::FORBIDDEN, "downloads_disabled")
        );
        px.update(EventUpdate {
            download_mode: Some(DownloadMode::Originals),
            ..Default::default()
        });
        assert_eq!(px.routes(&cookie, g1).await, [StatusCode::OK; 3]);
    }

    #[tokio::test]
    async fn a_link_grants_its_photos_when_all_photos_is_off() {
        let px = fixture().await;
        let (link, _, cookie) = green_visitor(&px).await;
        let granted: HashSet<i64> = px.link_photos(link).into_iter().collect();
        // Entering filled the set: nothing to list first.
        for rel in ALL {
            let id = px.id(rel);
            let want = if granted.contains(&id) {
                [StatusCode::OK; 3]
            } else {
                [StatusCode::NOT_FOUND; 3]
            };
            assert_eq!(px.routes(&cookie, id).await, want, "{rel}");
        }
        let every: Vec<i64> = ALL.iter().map(|r| px.id(r)).collect();
        assert_eq!(px.batch(&cookie, &every).await, granted);
        assert_eq!(px.zip_count(&cookie, &every).await, granted.len());
        assert_eq!(
            px.refused(&cookie, "photos?scope=all").await,
            (StatusCode::FORBIDDEN, "all_photos_disabled".into())
        );
        // With "All photos" on they browse everything, as any guest.
        px.allow_all(true);
        assert_eq!(px.listed(&cookie, "all").await.len(), ALL.len());
    }

    #[tokio::test]
    async fn idle_link_rebuilds_only_live_grants_without_listing_again() {
        use std::time::{Duration, Instant};
        let px = fixture().await;
        let (link, _, cookie) = green_visitor(&px).await;
        let guest = px.guest_id("Lena");
        let g1 = px.id("g1.png");
        let unrelated = px.id("r1.png");
        let mem = &px.app.state.guest_mem;
        let expire = || {
            let now = Instant::now();
            mem.touch(guest, now);
            mem.expire(now + Duration::from_secs(3601));
            assert!(mem.link_snapshot(guest).is_none());
        };
        expire();
        assert_eq!(px.routes(&cookie, g1).await, [StatusCode::OK; 3]);
        assert!(mem.link_allowed(guest, g1));
        expire();
        assert_eq!(
            px.batch(&cookie, &[unrelated, g1]).await,
            HashSet::from([g1])
        );
        expire();
        assert_eq!(px.zip_count(&cookie, &[unrelated, g1]).await, 1);
        expire();
        px.revoke(link);
        assert_eq!(px.routes(&cookie, g1).await, [StatusCode::NOT_FOUND; 3]);
        assert!(px.batch(&cookie, &[g1]).await.is_empty());
        assert_eq!(px.zip_count(&cookie, &[g1]).await, 0);
    }

    #[tokio::test]
    async fn a_link_follows_a_merge() {
        let px = fixture().await;
        let ids = px.people(&[GREEN, BLUE]);
        let (green, blue) = (ids[0], ids[1]);
        let (link, token) = px.link(LinkKind::Person, green);
        let cookie = px.enter("Lena", Some(&token)).await;
        assert_eq!(
            px.listed_set(&cookie, "link").await,
            px.ids(&["rg.png", "g1.png", "gb.png"])
        );
        let b1 = px.id("b1.png");
        assert!(!px.opens(&cookie, b1).await);

        px.app
            .state
            .store
            .merge_people(px.ev.id, blue, &[green])
            .unwrap();
        let merged = px.ids(&["rg.png", "g1.png", "gb.png", "b1.png"]);
        assert_eq!(
            px.link_photos(link).into_iter().collect::<HashSet<_>>(),
            merged
        );
        assert_eq!(px.listed_set(&cookie, "link").await, merged);
        assert!(px.opens(&cookie, b1).await);
        // A new visitor through the same link gets the merged person too.
        let fresh = px.enter("Mo", Some(&token)).await;
        assert!(px.opens(&fresh, b1).await);
    }

    /// Every way a photo can be opened, for a photo only the link granted.
    async fn assert_closed(px: &Px, cookie: &str, guest: i64, id: i64) {
        let stale = |px: &Px| {
            // What the guest's memory held while the link was live.
            px.app
                .state
                .guest_mem
                .set_link_allowed(guest, HashSet::from([id]));
        };
        for route in ["thumb", "preview", "download"] {
            stale(px);
            let (status, _) = px.refused(cookie, &format!("photos/{id}/{route}")).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{route}");
            assert!(
                !px.app.state.guest_mem.link_allowed(guest, id),
                "{route} forgets the dead link's photos"
            );
        }
        stale(px);
        assert!(px.batch(cookie, &[id]).await.is_empty(), "batch");
        stale(px);
        assert_eq!(px.zip_count(cookie, &[id]).await, 0, "zip");
        assert_eq!(
            px.refused(cookie, "photos?scope=link").await,
            (StatusCode::GONE, "link_gone".into())
        );
        assert_eq!(
            px.refused(cookie, "photo-ids?scope=link").await,
            (StatusCode::GONE, "link_gone".into())
        );
        assert!(!px.app.state.guest_mem.link_allowed(guest, id));
    }

    #[tokio::test]
    async fn a_dead_link_grants_nothing() {
        let px = fixture().await;
        let green = px.people(&[GREEN])[0];
        let g1 = px.id("g1.png");

        // Revoked.
        let (link, token) = px.link(LinkKind::Person, green);
        let cookie = px.enter("Lena", Some(&token)).await;
        let guest = px.guest_id("Lena");
        assert!(px.opens(&cookie, g1).await);
        px.revoke(link);
        assert!(
            px.link_photos(link).is_empty(),
            "the store agrees it is dead"
        );
        assert!(!px.opens(&cookie, g1).await, "at once, without a list call");
        assert_closed(&px, &cookie, guest, g1).await;
        let guests = px.guest_count();
        let resp = px.enter_with("Late", "alpha", Some(&token)).await;
        assert_eq!(resp.status(), StatusCode::GONE);
        let body = body_json(resp).await;
        assert_eq!(body["error"], "link_gone");
        assert_eq!(
            body["message"],
            "This link is no longer active. Ask the hosts for a new one."
        );
        assert_eq!(px.guest_count(), guests, "no guest is made");
        // An unknown token is the same.
        let resp = px.enter_with("Late", "alpha", Some("nope")).await;
        assert_eq!(resp.status(), StatusCode::GONE);
        assert_eq!(px.guest_count(), guests);

        // "Person links allowed" off.
        let (_, token) = px.link(LinkKind::Person, green);
        let cookie = px.enter("Mo", Some(&token)).await;
        let guest = px.guest_id("Mo");
        assert!(px.opens(&cookie, g1).await);
        let links = |on| EventFeaturesPatch {
            person_links: Some(on),
            ..Default::default()
        };
        px.features(links(false));
        assert_closed(&px, &cookie, guest, g1).await;
        let guests = px.guest_count();
        assert_eq!(
            px.enter_with("Late", "alpha", Some(&token)).await.status(),
            StatusCode::GONE
        );
        assert_eq!(px.guest_count(), guests);
        // Turned back on, the same session lists it again.
        px.features(links(true));
        assert!(px.listed(&cookie, "link").await.contains(&g1));
        assert!(px.opens(&cookie, g1).await);

        // "People grouping" off: person and family links stop too (the owner cannot see them
        // in the People tab then).
        let people = |on| EventFeaturesPatch {
            people_enabled: Some(on),
            ..Default::default()
        };
        px.features(people(false));
        assert!(!px.opens(&cookie, g1).await, "at once, without a list call");
        assert_closed(&px, &cookie, guest, g1).await;
        let guests = px.guest_count();
        assert_eq!(
            px.enter_with("Late", "alpha", Some(&token)).await.status(),
            StatusCode::GONE
        );
        assert_eq!(px.guest_count(), guests);
        px.features(people(true));
        assert!(px.listed(&cookie, "link").await.contains(&g1));
        assert!(px.opens(&cookie, g1).await);
    }

    #[tokio::test]
    async fn a_correction_closes_a_photo_at_once() {
        let px = fixture().await;
        let (link, _, cookie) = green_visitor(&px).await;
        let guest = px.guest_id("Lena");
        let (g1, rg) = (px.id("g1.png"), px.id("rg.png"));
        assert_eq!(px.routes(&cookie, g1).await, [StatusCode::OK; 3]);
        assert_eq!(px.zip_count(&cookie, &[g1]).await, 1);
        let held = px
            .app
            .state
            .guest_mem
            .link_stamp(guest)
            .expect("stamped at entry");

        // The owner takes g1's face off the person: g1 leaves the link.
        let store = &px.app.state.store;
        let face = store
            .people_inputs(px.ev.id)
            .unwrap()
            .faces
            .into_iter()
            .find(|f| f.photo_id == g1)
            .unwrap()
            .id;
        store
            .split_faces(
                px.ev.id,
                &[face],
                pf_core::api::SplitTo::Nobody,
                None,
                now(),
            )
            .unwrap();
        assert!(!px.link_photos(link).contains(&g1));

        // No list call in between: every route reads the link afresh.
        for route in ["thumb", "preview", "download"] {
            px.app
                .state
                .guest_mem
                .set_link_allowed_at(guest, HashSet::from([g1, rg]), held);
            let (status, _) = px.refused(&cookie, &format!("photos/{g1}/{route}")).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{route}");
            assert!(!px.app.state.guest_mem.link_allowed(guest, g1), "{route}");
        }
        px.app
            .state
            .guest_mem
            .set_link_allowed_at(guest, HashSet::from([g1, rg]), held);
        assert!(px.batch(&cookie, &[g1]).await.is_empty(), "batch");
        px.app
            .state
            .guest_mem
            .set_link_allowed_at(guest, HashSet::from([g1, rg]), held);
        assert_eq!(
            px.zip_count(&cookie, &[g1, rg]).await,
            1,
            "zip keeps rg only"
        );
        // The rest of the link still opens, and the fresh set is used from memory.
        assert_eq!(px.routes(&cookie, rg).await, [StatusCode::OK; 3]);
        assert_ne!(px.app.state.guest_mem.link_stamp(guest), Some(held));
        assert!(!px.opens(&cookie, g1).await);
    }

    #[tokio::test]
    async fn a_regroup_closes_a_photo_at_once() {
        let px = fixture().await;
        let green = px.people(&[GREEN])[0];
        let (link, token) = px.link(LinkKind::Person, green);
        let cookie = px.enter("Lena", Some(&token)).await;
        let guest = px.guest_id("Lena");
        let (g1, rg) = (px.id("g1.png"), px.id("rg.png"));
        assert_eq!(px.routes(&cookie, g1).await, [StatusCode::OK; 3]);
        let held = px
            .app
            .state
            .guest_mem
            .link_stamp(guest)
            .expect("stamped at entry");

        // A regroup puts g1's faces in a person of their own, as the indexer writes it: the
        // grouping, then the event's regroup count. `people_rev` does not move.
        let store = &px.app.state.store;
        let inputs = store.people_inputs(px.ev.id).unwrap();
        let (moved, kept): (Vec<_>, Vec<_>) = inputs
            .faces
            .iter()
            .filter(|f| f.person_id == Some(green))
            .partition(|f| f.photo_id == g1);
        assert!(!moved.is_empty() && !kept.is_empty());
        let groups = [
            pf_store::GroupWrite {
                person: Some(green),
                faces: kept.iter().map(|f| f.id).collect(),
            },
            pf_store::GroupWrite {
                person: None,
                faces: moved.iter().map(|f| f.id).collect(),
            },
        ];
        store
            .apply_grouping(
                px.ev.id,
                inputs.rev,
                inputs.max_face_id,
                &groups,
                &[],
                &[],
                now(),
            )
            .unwrap()
            .expect("no correction in between");
        pf_indexer::note_regroup_write(px.ev.id);
        assert_eq!(store.people_inputs(px.ev.id).unwrap().rev, inputs.rev);
        assert!(!px.link_photos(link).contains(&g1));

        // No list call in between: the thumb and the download are refused.
        for route in ["thumb", "download"] {
            px.app
                .state
                .guest_mem
                .set_link_allowed_at(guest, HashSet::from([g1, rg]), held);
            let resp = px.get(&cookie, &format!("photos/{g1}/{route}")).await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{route}");
            assert!(!px.app.state.guest_mem.link_allowed(guest, g1), "{route}");
        }
        assert_eq!(px.routes(&cookie, rg).await, [StatusCode::OK; 3]);
    }

    #[tokio::test]
    async fn a_family_link_lists_the_union_while_accepted() {
        let px = fixture().await;
        px.people(&[RED, BLUE]);
        let family = px.family(&[RED, BLUE], true);
        let (link, token) = px.link(LinkKind::Family, family);
        let cookie = px.enter("Fay", Some(&token)).await;
        let guest = px.guest_id("Fay");
        let union = px.ids(&["r1.png", "r2.png", "rg.png", "gb.png", "b1.png"]);
        assert_eq!(
            px.link_photos(link).into_iter().collect::<HashSet<_>>(),
            union
        );
        assert_eq!(px.listed_set(&cookie, "link").await, union);
        let info = px.get(&cookie, "event").await;
        assert_eq!(
            body_json(info).await["session"]["link_label"],
            "Family photos"
        );

        px.set_family(family, FamilyStatus::Dismissed);
        let r1 = px.id("r1.png");
        assert_closed(&px, &cookie, guest, r1).await;
    }

    #[tokio::test]
    async fn a_wrong_password_with_a_good_link_is_still_refused() {
        let px = fixture().await;
        let green = px.people(&[GREEN])[0];
        let (_, token) = px.link(LinkKind::Person, green);
        let resp = px.enter_with("Lena", "wrong", Some(&token)).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body_json(resp).await["error"], "wrong_password");
        assert_eq!(px.guest_count(), 0);
        // A wrong password with a dead link says nothing about the link.
        let resp = px.enter_with("Lena", "wrong", Some("nope")).await;
        assert_eq!(body_json(resp).await["error"], "wrong_password");
    }

    #[tokio::test]
    async fn an_expired_event_closes_links_too() {
        let px = fixture().await;
        let (_, token, cookie) = green_visitor(&px).await;
        let g1 = px.id("g1.png");
        set_expiry(&px.app, &px.ev, Some(now() - 1));
        assert_eq!(
            px.refused(&cookie, "photos?scope=link").await,
            (StatusCode::GONE, "event_expired".into())
        );
        assert_eq!(
            px.refused(&cookie, &format!("photos/{g1}/thumb")).await,
            (StatusCode::GONE, "event_expired".into())
        );
        let resp = px.enter_with("Late", "alpha", Some(&token)).await;
        assert_eq!(resp.status(), StatusCode::GONE);
        assert_eq!(body_json(resp).await["error"], "event_expired");
    }

    #[tokio::test]
    async fn all_hidden_preserves_a_live_person_link() {
        let px = fixture().await;
        px.allow_all(true);
        let (_, _, cookie) = green_visitor(&px).await;
        let id = px.id("g1.png");
        px.app
            .state
            .store
            .set_all_hidden(px.ev.id, &[id], true)
            .unwrap();
        assert!(!px.photo_ids(&cookie, "all").await.contains(&id));
        assert!(px.photo_ids(&cookie, "link").await.contains(&id));
        assert_eq!(px.routes(&cookie, id).await, [StatusCode::OK; 3]);
        px.app
            .state
            .store
            .set_photos_excluded(px.ev.id, &[id], true, 0)
            .unwrap();
        assert_eq!(px.routes(&cookie, id).await, [StatusCode::NOT_FOUND; 3]);
    }

    #[tokio::test]
    async fn link_photos_leave_out_excluded_photos() {
        let px = fixture().await;
        let (link, _, cookie) = green_visitor(&px).await;
        let g1 = px.id("g1.png");
        px.app
            .state
            .store
            .set_photos_excluded(px.ev.id, &[g1], true, 0)
            .unwrap();
        let listed = px.listed(&cookie, "link").await;
        assert_eq!(listed, px.link_photos(link));
        assert!(!listed.contains(&g1));
        assert_eq!(listed.len(), 2);
        assert!(!px.photo_ids(&cookie, "link").await.contains(&g1));
        assert_eq!(px.routes(&cookie, g1).await, [StatusCode::NOT_FOUND; 3]);
    }
}
