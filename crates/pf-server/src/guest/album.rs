use std::sync::Arc;

use pf_core::{config::EXPAND_MIN_SCORE, types::GuestId};
use pf_store::EventRow;

use crate::{
    auth::GuestSession,
    error::{ApiResult, db},
    guest_mem::{AlbumStamp, FamilyAlbum},
    state::AppState,
};

fn stamp(state: &AppState, event: &EventRow) -> pf_core::Result<AlbumStamp> {
    Ok(AlbumStamp {
        people_rev: event.people_rev,
        generation: pf_indexer::people_generation(event.id),
        exclusion_rev: state.store.exclusion_rev(event.id)?,
        threshold: event.match_threshold,
        bg_face_ratio: event.features.bg_face_ratio,
    })
}

pub(super) fn current(
    state: &AppState,
    event: &EventRow,
    guest: GuestId,
) -> pf_core::Result<Option<Arc<FamilyAlbum>>> {
    if !event.features.people_enabled || state.cfg.gallery_only {
        return Ok(None);
    }
    let Some(album) = state.guest_mem.album(guest) else {
        return Ok(None);
    };
    Ok((album.stamp == stamp(state, event)?).then_some(album))
}

pub(super) async fn resolve(
    state: &AppState,
    session: &GuestSession,
) -> ApiResult<Option<Arc<FamilyAlbum>>> {
    let event = session.event.clone();
    let guest = session.guest.id;
    if !event.features.people_enabled || state.cfg.gallery_only {
        return Ok(None);
    }
    let Some(selfie) = state.guest_mem.selfie(guest) else {
        return Ok(None);
    };
    let app = state.clone();
    db(state, move |store| {
        if let Some(album) = current(&app, &event, guest)? {
            return Ok(Some(album));
        }
        if !store.has_selfie_families(event.id)? {
            return Ok(None);
        }
        let stamp = stamp(&app, &event)?;
        let index = pf_indexer::ensure_index_loaded(store, &app.registry, event.id)?;
        // Never let guest adjustments or expanded photo matches grant access to relatives.
        let faces = index.read().closest_candidates(
            &selfie,
            event.match_threshold.max(EXPAND_MIN_SCORE),
            0.04,
        );
        let photos = store.matched_family_photos(event.id, &faces, event.features.bg_face_ratio)?;
        if photos.is_empty() {
            return Ok(None);
        }
        let album = Arc::new(FamilyAlbum {
            stamp,
            allowed: photos.iter().copied().collect(),
            photos,
        });
        Ok(app
            .guest_mem
            .remember_album(guest, &selfie, album.clone())
            .then_some(album))
    })
    .await
}

#[cfg(test)]
mod tests {
    use crate::guest::people_fx::{BLUE, GREEN, RED, embedding, fixture};
    use axum::http::StatusCode;

    #[tokio::test]
    async fn access_comes_from_the_matching_face_and_ends_when_membership_changes() {
        let px = fixture().await;
        let people = px.people(&[RED, GREEN, BLUE]);
        let store = &px.app.state.store;
        let save = |id, members: &[i64], enabled| {
            store
                .save_family(px.ev.id, id, "Private family", members, enabled, 1)
                .unwrap()
        };
        let family = save(None, &people[..2], false);
        let me = px.enter("Guest", None).await;
        let other = px.enter("Other", None).await;
        px.selfie(&me, RED, RED, false).await;
        px.selfie(&other, BLUE, BLUE, false).await;
        assert!(px.listed(&me, "family_album").await.is_empty());
        let path = format!("photos/{}/download", px.id("g1.png"));
        assert_eq!(px.get(&me, &path).await.status(), StatusCode::NOT_FOUND);
        save(Some(family.id), &people[..2], true);
        let mine = px.page(&me, "scope=mine").await;
        assert_eq!(mine.family_album, Some(true));
        assert!(mine.items.iter().all(|p| p.id != px.id("g1.png")));
        let photos = px.listed_set(&me, "family_album").await;
        assert_eq!(
            photos,
            px.ids(&["r1.png", "r2.png", "rg.png", "g1.png", "gb.png"])
        );
        assert_eq!(px.photo_ids(&me, "family_album").await.len(), 5);
        assert_eq!(px.get(&me, &path).await.status(), StatusCode::OK);
        // Blue appears beside Green, but isn't a member.
        assert!(px.listed(&other, "family_album").await.is_empty());
        assert_eq!(px.get(&other, &path).await.status(), StatusCode::NOT_FOUND);
        save(Some(family.id), &people[1..], true);
        assert_eq!(px.get(&me, &path).await.status(), StatusCode::NOT_FOUND);
        assert!(px.listed(&me, "family_album").await.is_empty());
        assert!(!px.listed(&other, "family_album").await.is_empty());
        save(Some(family.id), &people[1..], false);
        assert_eq!(px.get(&other, &path).await.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn changing_selfies_and_ambiguous_or_weak_faces_do_not_keep_a_family_grant() {
        let px = fixture().await;
        let people = px.people(&[RED, GREEN, BLUE]);
        px.app
            .state
            .store
            .save_family(px.ev.id, None, "Family", &people[..2], true, 1)
            .unwrap();
        let guest = px.enter("Guest", None).await;
        let id = px.guest_id("Guest");
        let memory = &px.app.state.guest_mem;
        memory.set_selfie(id, embedding(RED));
        let path = format!("photos/{}/preview", px.id("g1.png"));
        assert!(!px.listed(&guest, "family_album").await.is_empty());
        assert_eq!(px.get(&guest, &path).await.status(), StatusCode::OK);
        for score in [0.71, 0.35] {
            let ambiguous = embedding(RED)
                .iter()
                .zip(embedding(BLUE))
                .map(|(a, b)| score * (a + b))
                .collect();
            memory.set_selfie(id, ambiguous);
            assert_eq!(px.get(&guest, &path).await.status(), StatusCode::NOT_FOUND);
            assert_eq!(
                px.page(&guest, "scope=family_album&adjust=2").await.total,
                0
            );
        }
    }
}
