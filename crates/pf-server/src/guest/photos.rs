//! `GET /photos` (one page) and `GET /photo-ids` (every id, same order, for "select all").
//!
//! `scope=mine`: the guest's matches, best score first; recomputing them also refreshes the
//! guest's allowed set. `scope=family` and `together`: the matches of the guest and the family
//! members they added, any or all of them ([`super::family`]). `scope=all`: the whole event by
//! `rel_path`, only when the owner allows it. `scope=link`: the photos of the person or family
//! link the guest came in through, by `rel_path` ([`super::link`]). Every scope lists only
//! photos shared with guests, and the guest's own views (`mine`, `family`, `together`) leave out
//! the photos they marked "Not me".
//!
//! The event's `features.cleanup` shapes both lists ([`collapse`]): a burst becomes one tile
//! with its other frames under `similar`, and with `collapse_hide` hidden shots leave `all`
//! unless `show_hidden` (then they are listed, marked). A guest's own matches never hide a
//! frame. Pages are cut over tiles: `total` and `next_offset` count tiles, `all_count` every
//! frame. None of this changes which photos a guest may open. The guest's own views collapse
//! like `mine` and never hide; `link` collapses and hides like `all`.

use std::collections::HashMap;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use pf_core::api::{CleanupMode, PhotoIds, PhotoItem, PhotoPage, PhotosQuery, Scope};
use pf_core::config::{PAGE_DEFAULT, PAGE_MAX};
use pf_core::types::PhotoId;
use pf_search::PhotoMatch;

use super::collapse::{Collapsed, collapse, to_item};
use super::family::family_matches;
use super::link::link_photos;
use super::not_me::without_not_me;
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

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The guest's own matches for `scope` (`mine`, `family` or `together`), without their "Not me"
/// photos, best score first.
async fn own_matches(
    state: &AppState,
    session: &GuestSession,
    scope: Scope,
    adjust: Option<i8>,
) -> ApiResult<Vec<PhotoMatch>> {
    let matches = match scope {
        Scope::Family => family_matches(state, session, adjust, false).await?,
        Scope::Together => family_matches(state, session, adjust, true).await?,
        _ => guest_matches(state, session, adjust).await?,
    };
    without_not_me(state, session, matches).await
}

/// Apply the view to the complete authorised list before paging or selecting all.
async fn listing(
    state: &AppState,
    session: &GuestSession,
    q: &PhotosQuery,
) -> ApiResult<(Collapsed, HashMap<PhotoId, f32>)> {
    // Burst grouping needs the full event. Avoid simultaneous copies on small hosts.
    let _guard = if state.cfg.gallery_only {
        Some(state.listing.lock().await)
    } else {
        None
    };
    let event = session.event.id;
    if q.scope == Scope::FamilyAlbum {
        let rows = match super::album::resolve(state, session).await? {
            Some(album) => {
                db(state, move |s| {
                    s.shared_cleanup_by_ids(event, &album.photos)
                })
                .await?
            }
            None => Vec::new(),
        };
        return Ok((
            collapse(rows, CleanupMode::Off, false, false, true),
            HashMap::new(),
        ));
    }
    if let Some(folder) = session.folder_id
        && q.scope != Scope::Mine
    {
        let rows = match q.scope {
            Scope::Link => db(state, move |s| s.folder_photos(event, folder)).await?,
            Scope::Highlights => db(state, move |s| s.highlighted_photos(event)).await?,
            _ => return Err(ApiError::not_found()),
        };
        return Ok((
            collapse(rows, CleanupMode::Off, false, false, true),
            HashMap::new(),
        ));
    }
    let own = !matches!(q.scope, Scope::All | Scope::Highlights | Scope::Link);
    let mut scores = HashMap::new();
    let rows = match q.scope {
        Scope::Highlights => db(state, move |s| s.highlighted_photos(event)).await?,
        Scope::All => {
            if !session.event.allow_all_photos {
                return Err(all_photos_disabled());
            }
            db(state, move |s| s.list_shared_cleanup(event)).await?
        }
        scope => {
            let ids = if scope == Scope::Link {
                link_photos(state, session).await?
            } else {
                let matches = own_matches(state, session, scope, q.adjust).await?;
                scores.extend(matches.iter().map(|m| (m.photo_id, m.score)));
                matches.iter().map(|m| m.photo_id).collect()
            };
            db(state, move |s| s.shared_cleanup_by_ids(event, &ids)).await?
        }
    };
    if session.folder_id.is_some() || q.scope == Scope::Highlights {
        return Ok((collapse(rows, CleanupMode::Off, false, false, true), scores));
    }
    let best = q.best.unwrap_or(false);
    let mut mode = session.event.features.cleanup;
    if best && mode == CleanupMode::Off {
        mode = CleanupMode::Collapse;
    }
    let mut list = collapse(
        rows,
        mode,
        own,
        !best && q.show_hidden.unwrap_or(false),
        !best && q.ungrouped.unwrap_or(false),
    );
    if best {
        for tile in &mut list.tiles {
            tile.similar.clear();
        }
        list.tiles.sort_by(|a, b| {
            b.lead
                .score
                .partial_cmp(&a.lead.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        list.all_count = to_u32(list.tiles.len());
        list.hidden_count = 0;
    }
    Ok((list, scores))
}

pub(super) async fn photos(
    State(state): State<AppState>,
    session: GuestSession,
    query: Result<Query<PhotosQuery>, QueryRejection>,
) -> ApiResult<Json<PhotoPage>> {
    let Query(q) = query.map_err(bad_query)?;
    let offset = q.offset.unwrap_or(0);
    let limit = q.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX);
    let mode = session.event.features.cleanup;
    let (list, scores) = listing(&state, &session, &q).await?;
    let total = to_u32(list.tiles.len());
    let score_of = |id: i64| scores.get(&id).copied();
    let items: Vec<PhotoItem> = list
        .tiles
        .iter()
        .skip(offset as usize)
        .take(limit as usize)
        .map(|t| to_item(t, &score_of))
        .collect();
    let end = offset.saturating_add(to_u32(items.len()));
    let counted = session.folder_id.is_none()
        && mode != CleanupMode::Off
        && !matches!(q.scope, Scope::Highlights | Scope::FamilyAlbum);
    let family_album = if q.scope == Scope::Mine && offset == 0 {
        super::album::resolve(&state, &session)
            .await?
            .is_some()
            .then_some(true)
    } else {
        None
    };
    Ok(Json(PhotoPage {
        family_album,
        items,
        total,
        next_offset: (end < total).then_some(end),
        hidden_count: counted.then_some(list.hidden_count),
        all_count: counted.then_some(list.all_count),
    }))
}

/// A guest's ordinary match lists select every frame. Best shots select only their leads.
pub(super) async fn photo_ids(
    State(state): State<AppState>,
    session: GuestSession,
    query: Result<Query<PhotosQuery>, QueryRejection>,
) -> ApiResult<Json<PhotoIds>> {
    let Query(q) = query.map_err(bad_query)?;
    if let Some(folder) = session.folder_id
        && q.scope == Scope::Link
    {
        let event = session.event.id;
        let ids = db(&state, move |s| s.folder_photo_ids(event, folder)).await?;
        return Ok(Json(PhotoIds {
            ids,
            family_album: None,
        }));
    }
    let ids = if session.folder_id.is_none()
        && !q.best.unwrap_or(false)
        && !matches!(
            q.scope,
            Scope::All | Scope::Highlights | Scope::Link | Scope::FamilyAlbum
        ) {
        own_matches(&state, &session, q.scope, q.adjust)
            .await?
            .into_iter()
            .map(|m| m.photo_id)
            .collect()
    } else {
        listing(&state, &session, &q)
            .await?
            .0
            .tiles
            .into_iter()
            .map(|t| t.lead.photo.id)
            .collect()
    };
    let family_album = if q.scope == Scope::Mine {
        super::album::resolve(&state, &session)
            .await?
            .is_some()
            .then_some(true)
    } else {
        None
    };
    Ok(Json(PhotoIds { ids, family_album }))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::io::{Cursor, Read};

    use axum::body::Body;
    use axum::http::{Request, header};
    use axum::response::Response;
    use pf_core::api::{CleanupMode, EventFeaturesPatch};
    use pf_core::fake::FakeAnalyzer;
    use pf_core::traits::FaceAnalyzer;
    use pf_core::types::AnalyzeOpts;
    use pf_store::{CleanupUpdate, EventRow, EventUpdate};
    use serde_json::Value;

    use super::*;
    use crate::testing::{SeedPhoto, TestApp, body_bytes, body_json, call, test_app};

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];

    /// Event "alpha": burst `a1`, `a2`, `a3` (RED, best `a2`), burst `b1`, `b2` (GREEN, best
    /// `b1`) and the lone `c` (RED), in that path order. `a3` and `c` are hidden shots.
    struct Fx {
        app: TestApp,
        ev: EventRow,
    }

    const RELS: [&str; 6] = ["a1.png", "a2.png", "a3.png", "b1.png", "b2.png", "c.png"];

    async fn fixture(mode: CleanupMode) -> Fx {
        let app = test_app().await;
        let photo = |rel_path, colour| SeedPhoto {
            rel_path,
            left: colour,
            right: colour,
        };
        let ev = app
            .seed_event(
                "Alpha",
                "alpha",
                &RELS.map(|rel| photo(rel, if rel.starts_with('b') { GREEN } else { RED })),
            )
            .await;
        let fx = Fx { app, ev };
        let [a1, a2, a3, b1, b2, c] = RELS.map(|r| fx.id(r));
        let row = |id, burst, best, score, hidden| CleanupUpdate {
            id,
            burst_id: burst,
            burst_best: best,
            score: Some(score),
            auto_hidden: hidden,
        };
        fx.app
            .state
            .store
            .apply_cleanup(
                fx.ev.id,
                &[
                    row(a1, Some(a1), false, 0.6, false),
                    row(a2, Some(a1), true, 0.9, false),
                    row(a3, Some(a1), false, 0.2, true),
                    row(b1, Some(b1), true, 0.8, false),
                    row(b2, Some(b1), false, 0.7, false),
                    row(c, None, false, 0.1, true),
                ],
            )
            .unwrap();
        fx.set_mode(mode);
        fx
    }

    impl Fx {
        fn id(&self, rel: &str) -> i64 {
            self.app
                .state
                .store
                .list_photo_files(self.ev.id)
                .unwrap()
                .into_iter()
                .find(|p| p.rel_path == rel)
                .unwrap_or_else(|| panic!("no photo {rel}"))
                .id
        }

        fn update(&self, u: EventUpdate) {
            self.app.state.store.update_event(self.ev.id, u).unwrap();
        }

        fn set_mode(&self, mode: CleanupMode) {
            self.update(EventUpdate {
                features: Some(EventFeaturesPatch {
                    cleanup: Some(mode),
                    ..Default::default()
                }),
                ..Default::default()
            });
        }

        /// A guest of alpha; with `selfie`, one whose selfie is a RED face.
        async fn guest(&self, name: &str, selfie: bool) -> String {
            let cookie = self.app.guest_cookie("alpha", name).await;
            if selfie {
                let guest = self
                    .app
                    .state
                    .store
                    .list_guests(Some(self.ev.id))
                    .unwrap()
                    .into_iter()
                    .find(|g| g.guest.name == name)
                    .unwrap()
                    .guest
                    .id;
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("selfie.png");
                pf_core::testing::write_color_png(&path, 300, 200, RED, RED);
                let img = pf_imaging::load_oriented(&path).unwrap();
                let face = FakeAnalyzer
                    .analyze(&img, &AnalyzeOpts::SELFIE)
                    .unwrap()
                    .remove(0);
                self.app.state.guest_mem.set_selfie(guest, face.embedding);
            }
            cookie
        }

        async fn get(&self, cookie: &str, uri: &str) -> Response {
            let req = Request::builder()
                .uri(format!("/e/alpha/api/{uri}"))
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap();
            call(&self.app.public, req).await
        }

        async fn json(&self, cookie: &str, uri: &str) -> Value {
            let resp = self.get(cookie, uri).await;
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
            body_json(resp).await
        }

        async fn page(&self, cookie: &str, query: &str) -> PhotoPage {
            serde_json::from_value(self.json(cookie, &format!("photos?{query}")).await).unwrap()
        }

        async fn ids(&self, cookie: &str, query: &str) -> Vec<i64> {
            serde_json::from_value::<PhotoIds>(
                self.json(cookie, &format!("photo-ids?{query}")).await,
            )
            .unwrap()
            .ids
        }
    }

    /// `(lead, lead marked, [(frame, marked)])` of one item.
    type Shape = (i64, bool, Vec<(i64, bool)>);

    fn shape(items: &[PhotoItem]) -> Vec<Shape> {
        items
            .iter()
            .map(|i| {
                (
                    i.id,
                    i.hidden == Some(true),
                    i.similar
                        .iter()
                        .flatten()
                        .map(|s| (s.id, s.hidden == Some(true)))
                        .collect(),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn best_shots_page_and_select_only_authorised_leads() {
        let fx = fixture(CleanupMode::CollapseHide).await;
        let [_, a2, _, b1, _, c] = RELS.map(|r| fx.id(r));
        let cookie = fx.guest("Ann", true).await;
        let query = "scope=all&best=true&show_hidden=true&ungrouped=true";
        let page = fx.page(&cookie, &format!("{query}&limit=1&offset=1")).await;
        assert_eq!(
            (page.total, page.next_offset, page.all_count),
            (2, None, Some(2))
        );
        assert_eq!(shape(&page.items), [(b1, false, vec![])]);
        assert_eq!(fx.ids(&cookie, query).await, [a2, b1]);
        assert_eq!(fx.ids(&cookie, "scope=mine&best=true").await, [a2, c]);
    }

    #[tokio::test]
    async fn ungrouped_pages_and_ids_keep_hidden_shots_out() {
        let fx = fixture(CleanupMode::CollapseHide).await;
        let [a1, a2, _, b1, b2, _] = RELS.map(|r| fx.id(r));
        let cookie = fx.guest("Ann", false).await;
        let page = fx.page(&cookie, "scope=all&ungrouped=true&limit=2").await;
        assert_eq!((page.total, page.next_offset), (4, Some(2)));
        assert_eq!(
            shape(&page.items),
            [(a1, false, vec![]), (a2, false, vec![])]
        );
        assert_eq!(
            fx.ids(&cookie, "scope=all&ungrouped=true").await,
            [a1, a2, b1, b2]
        );
    }

    #[tokio::test]
    async fn highlights_page_the_chosen_frames_even_when_cleanup_prefers_other_shots() {
        let fx = fixture(CleanupMode::CollapseHide).await;
        let [a1, _, a3, _, b2, _] = RELS.map(|r| fx.id(r));
        let picks = pf_core::api::Highlights {
            enabled: true,
            ids: vec![b2, a3, a1],
        };
        assert!(
            fx.app
                .state
                .store
                .save_highlights(fx.ev.id, &picks)
                .unwrap()
        );
        let guest = fx.guest("Ann", false).await;
        for query in ["scope=highlights", "scope=highlights&best=true"] {
            let first = fx.page(&guest, &format!("{query}&limit=2")).await;
            assert_eq!((first.total, first.next_offset), (3, Some(2)));
            assert_eq!(
                shape(&first.items),
                [(a1, false, vec![]), (a3, false, vec![])]
            );
            let last = fx.page(&guest, &format!("{query}&offset=2&limit=2")).await;
            assert_eq!(shape(&last.items), [(b2, false, vec![])]);
            assert_eq!(last.next_offset, None);
            assert_eq!(fx.ids(&guest, query).await, [a1, a3, b2]);
        }
    }

    #[tokio::test]
    async fn all_photos_collapse_and_page_over_tiles() {
        let fx = fixture(CleanupMode::Collapse).await;
        let [a1, a2, a3, b1, b2, c] = RELS.map(|r| fx.id(r));
        let cookie = fx.guest("Ann", false).await;
        let one = fx.page(&cookie, "scope=all&limit=2").await;
        assert_eq!(
            shape(&one.items),
            [
                (a2, false, vec![(a1, false), (a3, false)]),
                (b1, false, vec![(b2, false)])
            ]
        );
        assert_eq!(
            (one.total, one.next_offset, one.hidden_count, one.all_count),
            (3, Some(2), Some(0), Some(6))
        );
        let two = fx.page(&cookie, "scope=all&limit=2&offset=2").await;
        assert_eq!(shape(&two.items), [(c, false, vec![])]);
        assert_eq!((two.total, two.next_offset), (3, None));

        let similar = one.items[0].similar.as_ref().unwrap();
        for s in similar {
            assert_eq!((s.width, s.height), (300, 200));
            assert!(s.similar.is_none(), "no nested similar");
            assert!(s.score.is_none());
        }
        let json = fx.json(&cookie, "photos?scope=all&limit=1").await;
        assert_eq!(
            json["items"][0]["similar"][0],
            serde_json::json!({"id": a1, "width": 300, "height": 200, "score": null})
        );
    }

    #[tokio::test]
    async fn show_hidden_lists_hidden_shots_marked() {
        let fx = fixture(CleanupMode::CollapseHide).await;
        let [a1, a2, a3, b1, b2, c] = RELS.map(|r| fx.id(r));
        let cookie = fx.guest("Ann", false).await;
        let p = fx.page(&cookie, "scope=all&limit=100").await;
        assert_eq!(
            shape(&p.items),
            [
                (a2, false, vec![(a1, false)]),
                (b1, false, vec![(b2, false)])
            ]
        );
        assert_eq!((p.total, p.next_offset), (2, None));
        let p = fx
            .page(&cookie, "scope=all&limit=100&show_hidden=true")
            .await;
        assert_eq!(
            shape(&p.items),
            [
                (a2, false, vec![(a1, false), (a3, true)]),
                (b1, false, vec![(b2, false)]),
                (c, true, vec![]),
            ]
        );
        assert_eq!((p.total, p.next_offset), (3, None));
        let json = fx
            .json(&cookie, "photos?scope=all&limit=100&show_hidden=true")
            .await;
        assert_eq!(json["items"][2]["hidden"], true);
        assert_eq!(json["items"][0]["similar"][1]["hidden"], true);
        assert!(json["items"][0].get("hidden").is_none());
        assert!(json["items"][0]["similar"][0].get("hidden").is_none());
    }

    #[tokio::test]
    async fn hidden_count_is_sent_either_way() {
        let fx = fixture(CleanupMode::CollapseHide).await;
        let cookie = fx.guest("Ann", false).await;
        for query in [
            "scope=all",
            "scope=all&show_hidden=false",
            "scope=all&show_hidden=true",
        ] {
            let p = fx.page(&cookie, query).await;
            assert_eq!((p.hidden_count, p.all_count), (Some(2), Some(6)), "{query}");
        }
    }

    #[tokio::test]
    async fn my_photos_never_lose_a_frame() {
        let fx = fixture(CleanupMode::CollapseHide).await;
        let [a1, a2, a3, _, _, c] = RELS.map(|r| fx.id(r));
        let mine: HashSet<i64> = [a1, a2, a3, c].into();
        let cookie = fx.guest("Ann", true).await;
        for show_hidden in [false, true] {
            let p = fx
                .page(
                    &cookie,
                    &format!("scope=mine&limit=100&show_hidden={show_hidden}"),
                )
                .await;
            let listed: Vec<Shape> = shape(&p.items);
            let every: Vec<i64> = listed
                .iter()
                .flat_map(|(lead, _, similar)| {
                    std::iter::once(*lead).chain(similar.iter().map(|s| s.0))
                })
                .collect();
            assert_eq!(every.len(), 4, "no repeats");
            assert_eq!(every.into_iter().collect::<HashSet<_>>(), mine);
            assert!(
                listed
                    .iter()
                    .all(|(_, marked, similar)| !marked && similar.iter().all(|s| !s.1)),
                "nothing marked: {listed:?}"
            );
            // The burst is one tile led by its best frame; the hidden lone photo stands alone.
            let burst = listed.iter().find(|t| t.0 == a2).expect("a2 leads a tile");
            assert_eq!(
                burst.2.iter().map(|s| s.0).collect::<HashSet<_>>(),
                [a1, a3].into()
            );
            assert!(listed.contains(&(c, false, vec![])));
            assert_eq!(
                (p.total, p.hidden_count, p.all_count),
                (2, Some(0), Some(4))
            );
            assert!(p.items.iter().all(|i| i.score.is_some()));
            assert!(
                p.items
                    .iter()
                    .flat_map(|i| i.similar.iter().flatten())
                    .all(|s| s.score.is_some())
            );
        }
        let ids = fx.ids(&cookie, "scope=mine").await;
        assert_eq!(ids.len(), 4);
        assert_eq!(ids.into_iter().collect::<HashSet<_>>(), mine);
    }

    #[tokio::test]
    async fn select_all_in_browse_is_what_is_visible() {
        let fx = fixture(CleanupMode::CollapseHide).await;
        let [_, a2, _, b1, _, c] = RELS.map(|r| fx.id(r));
        let cookie = fx.guest("Ann", false).await;
        for (query, want) in [("", vec![a2, b1]), ("&show_hidden=true", vec![a2, b1, c])] {
            let leads: Vec<i64> = fx
                .page(&cookie, &format!("scope=all&limit=100{query}"))
                .await
                .items
                .iter()
                .map(|i| i.id)
                .collect();
            assert_eq!(leads, want, "{query}");
            assert_eq!(fx.ids(&cookie, &format!("scope=all{query}")).await, want);
        }
        // Collapsing without hiding: the leads, every tile.
        fx.set_mode(CleanupMode::Collapse);
        assert_eq!(fx.ids(&cookie, "scope=all").await, [a2, b1, c]);
        // Off: every photo, as today.
        fx.set_mode(CleanupMode::Off);
        assert_eq!(fx.ids(&cookie, "scope=all").await, RELS.map(|r| fx.id(r)));
    }

    /// `(status, cache-control, content-type, body)` of a guest GET.
    async fn answer(fx: &Fx, cookie: &str, uri: &str) -> (StatusCode, Vec<String>, Vec<u8>) {
        let resp = fx.get(cookie, uri).await;
        let headers = [
            header::CACHE_CONTROL,
            header::CONTENT_TYPE,
            header::CONTENT_DISPOSITION,
        ]
        .map(|h| {
            resp.headers()
                .get(h)
                .map(|v| v.to_str().unwrap().to_string())
                .unwrap_or_default()
        })
        .to_vec();
        (resp.status(), headers, body_bytes(resp).await.to_vec())
    }

    /// `(name, bytes)` of every entry of the zip of `ids`.
    async fn zip_of(fx: &Fx, cookie: &str, ids: &[i64]) -> Vec<(String, Vec<u8>)> {
        let csv = ids
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("%2C");
        let req = Request::builder()
            .method("POST")
            .uri("/e/alpha/api/zip")
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!("ids={csv}")))
            .unwrap();
        let resp = call(&fx.app.public, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = body_bytes(resp).await;
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..archive.len())
            .map(|i| {
                let mut f = archive.by_index(i).unwrap();
                let name = f.name().unwrap().to_string();
                let mut data = Vec::new();
                f.read_to_end(&mut data).unwrap();
                (name, data)
            })
            .collect()
    }

    #[tokio::test]
    async fn hidden_photos_still_open_by_id() {
        let fx = fixture(CleanupMode::Off).await;
        let (a3, c) = (fx.id("a3.png"), fx.id("c.png"));
        let browse = fx.guest("Ann", false).await;
        // A guest of an event without "All photos" who may open them through their matches.
        let own = fx.guest("Bob", true).await;
        let routes = ["thumb", "preview", "download"];

        let mut before = Vec::new();
        for id in [a3, c] {
            for route in routes {
                before.push(answer(&fx, &browse, &format!("photos/{id}/{route}")).await);
            }
        }
        let zip_before = zip_of(&fx, &browse, &[a3, c]).await;
        assert_eq!(zip_before.len(), 2);
        assert!(before.iter().all(|a| a.0 == StatusCode::OK));

        fx.set_mode(CleanupMode::CollapseHide);
        let listed: Vec<i64> = fx
            .page(&browse, "scope=all&limit=100")
            .await
            .items
            .iter()
            .flat_map(|i| std::iter::once(i.id).chain(i.similar.iter().flatten().map(|s| s.id)))
            .collect();
        assert!(!listed.contains(&a3) && !listed.contains(&c), "both hidden");

        let mut after = Vec::new();
        for id in [a3, c] {
            for route in routes {
                after.push(answer(&fx, &browse, &format!("photos/{id}/{route}")).await);
            }
        }
        assert_eq!(after, before);
        assert_eq!(zip_of(&fx, &browse, &[a3, c]).await, zip_before);

        fx.update(EventUpdate {
            allow_all_photos: Some(false),
            ..Default::default()
        });
        fx.page(&own, "scope=mine&limit=1").await; // fills Bob's allowed set
        let mut own_after = Vec::new();
        for id in [a3, c] {
            for route in routes {
                own_after.push(answer(&fx, &own, &format!("photos/{id}/{route}")).await);
            }
        }
        assert_eq!(own_after, before);
        assert_eq!(zip_of(&fx, &own, &[a3, c]).await, zip_before);
    }

    #[tokio::test]
    async fn cleanup_off_is_todays_payload() {
        let fx = fixture(CleanupMode::Off).await;
        let browse = fx.guest("Ann", false).await;
        let own = fx.guest("Bob", true).await;
        let keys = |v: &Value| {
            let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        for (cookie, query, n) in [
            (&browse, "scope=all&limit=100", 6),
            (&browse, "scope=all&limit=100&show_hidden=true", 6),
            (&own, "scope=mine&limit=100", 4),
        ] {
            let json = fx.json(cookie, &format!("photos?{query}")).await;
            assert_eq!(keys(&json), ["items", "next_offset", "total"], "{query}");
            assert_eq!(json["total"], n, "{query}");
            let items = json["items"].as_array().unwrap();
            assert_eq!(items.len(), n, "{query}");
            for item in items {
                assert_eq!(keys(item), ["height", "id", "score", "width"], "{query}");
            }
        }
        assert_eq!(
            fx.ids(&browse, "scope=all&show_hidden=false").await,
            RELS.map(|r| fx.id(r))
        );
    }
}
