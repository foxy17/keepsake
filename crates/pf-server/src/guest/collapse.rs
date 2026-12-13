//! Bursts in guest lists: collapsing a burst into one tile with "+N similar", and leaving out
//! (or marking) hidden shots, driven by the event's `features.cleanup`. Pure.
//!
//! Hiding is presentation only: it never changes which photos a guest may open. A guest's own
//! matches may collapse but never hide.

use std::collections::HashMap;

use pf_core::api::{CleanupMode, PhotoItem};
use pf_core::types::PhotoId;
use pf_store::ListRow;

/// One top-level entry of a guest list.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tile {
    pub lead: ListRow,
    /// The other frames of the lead's burst, in list order. A frame here with `hidden` set is
    /// a hidden shot being shown.
    pub similar: Vec<ListRow>,
    /// `lead` is a hidden shot being shown.
    pub lead_hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Collapsed {
    pub tiles: Vec<Tile>,
    /// Hidden shots in the list, whether or not they are being shown.
    pub hidden_count: u32,
    /// Every row of the list, collapsed and hidden ones included.
    pub all_count: u32,
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The index in `idx` (indices into `rows`) of the highest score; the first on a tie, and a
/// missing score ranks below any score.
fn highest_score(rows: &[ListRow], idx: impl IntoIterator<Item = usize>) -> Option<usize> {
    let mut best: Option<usize> = None;
    for i in idx {
        let better = match best {
            None => true,
            Some(b) => match (rows[i].score, rows[b].score) {
                (Some(s), Some(t)) => s > t,
                (Some(_), None) => true,
                (None, _) => false,
            },
        };
        if better {
            best = Some(i);
        }
    }
    best
}

/// A tile from one burst's remaining frames (or one lone photo), in list order. The lead is the
/// best frame, else the highest score, else the first; a marked hidden frame leads only when
/// the tile has no other frame, so the leads do not depend on `show_hidden`.
fn tile(mut frames: Vec<ListRow>) -> Tile {
    let shown: Vec<usize> = (0..frames.len()).filter(|&i| !frames[i].hidden).collect();
    let pool = if shown.is_empty() {
        (0..frames.len()).collect()
    } else {
        shown
    };
    let lead = pool
        .iter()
        .copied()
        .find(|&i| frames[i].burst_best)
        .or_else(|| highest_score(&frames, pool.iter().copied()))
        .unwrap_or(0);
    let lead = frames.remove(lead);
    Tile {
        lead_hidden: lead.hidden,
        lead,
        similar: frames,
    }
}

/// `rows` in list order. `own` = the guest's own matches.
///
/// - `Off`: one tile per row, nothing hidden.
/// - Hiding applies only with `CollapseHide` and not `own`: hidden rows are counted, and left
///   out unless `show_hidden` (then they stay, marked). A burst whose listed frames are all
///   hidden keeps its highest-scored one as a normal frame, not counted.
/// - Collapsing (any mode but `Off`): the remaining rows of one burst become one tile at the
///   place of the first of them.
pub(super) fn collapse(
    mut rows: Vec<ListRow>,
    mode: CleanupMode,
    own: bool,
    show_hidden: bool,
    ungrouped: bool,
) -> Collapsed {
    let all_count = to_u32(rows.len());
    let hiding = mode == CleanupMode::CollapseHide && !own;
    if hiding {
        let mut bursts: HashMap<PhotoId, Vec<usize>> = HashMap::new();
        for (i, r) in rows.iter().enumerate() {
            if let Some(b) = r.burst_id {
                bursts.entry(b).or_default().push(i);
            }
        }
        for frames in bursts.values() {
            if frames.iter().all(|&i| rows[i].hidden)
                && let Some(keep) = highest_score(&rows, frames.iter().copied())
            {
                rows[keep].hidden = false;
            }
        }
    } else {
        for r in &mut rows {
            r.hidden = false;
        }
    }
    let hidden_count = to_u32(rows.iter().filter(|r| r.hidden).count());
    if !show_hidden {
        rows.retain(|r| !r.hidden);
    }
    if ungrouped || mode == CleanupMode::Off {
        return Collapsed {
            tiles: rows.into_iter().map(|r| tile(vec![r])).collect(),
            hidden_count,
            all_count,
        };
    }
    let mut groups: Vec<Vec<ListRow>> = Vec::new();
    let mut slot: HashMap<PhotoId, usize> = HashMap::new();
    for r in rows {
        match r.burst_id {
            Some(b) => match slot.get(&b) {
                Some(&i) => groups[i].push(r),
                None => {
                    slot.insert(b, groups.len());
                    groups.push(vec![r]);
                }
            },
            None => groups.push(vec![r]),
        }
    }
    Collapsed {
        tiles: groups.into_iter().map(tile).collect(),
        hidden_count,
        all_count,
    }
}

/// The tile as a list item: the lead, with the other frames under `similar` (absent for a
/// tile of one frame). `score_of` gives each frame's match score.
pub(super) fn to_item(tile: &Tile, score_of: &dyn Fn(PhotoId) -> Option<f32>) -> PhotoItem {
    let item = |r: &ListRow, hidden: bool| PhotoItem {
        id: r.photo.id,
        width: r.photo.width,
        height: r.photo.height,
        score: score_of(r.photo.id),
        similar: None,
        hidden: hidden.then_some(true),
    };
    PhotoItem {
        similar: (!tile.similar.is_empty())
            .then(|| tile.similar.iter().map(|r| item(r, r.hidden)).collect()),
        ..item(&tile.lead, tile.lead_hidden)
    }
}

#[cfg(test)]
mod tests {
    use pf_store::PhotoRow;

    use super::*;

    fn row(id: PhotoId, burst: Option<PhotoId>, best: bool, score: f32, hidden: bool) -> ListRow {
        ListRow {
            photo: PhotoRow {
                id,
                event_id: 1,
                rel_path: format!("{id}.jpg"),
                file_size: 1,
                width: 30,
                height: 20,
                face_count: 0,
                converted: false,
                excluded: false,
                all_hidden: false,
                burst_id: burst,
                auto_hidden: hidden,
            },
            burst_id: burst,
            burst_best: best,
            score: Some(score),
            hidden,
        }
    }

    /// `(lead, lead marked, [(frame, marked)])` of one tile.
    type Shape = (PhotoId, bool, Vec<(PhotoId, bool)>);

    fn shape(c: &Collapsed) -> Vec<Shape> {
        c.tiles
            .iter()
            .map(|t| {
                (
                    t.lead.photo.id,
                    t.lead_hidden,
                    t.similar.iter().map(|r| (r.photo.id, r.hidden)).collect(),
                )
            })
            .collect()
    }

    /// 1..=5 with 2, 3, 4 in burst 2 and 3 its best frame.
    fn burst_rows(hidden: &[PhotoId]) -> Vec<ListRow> {
        (1..=5)
            .map(|id| {
                let burst = (2..=4).contains(&id).then_some(2);
                row(id, burst, id == 3, 0.5, hidden.contains(&id))
            })
            .collect()
    }

    const MODES: [CleanupMode; 3] = [
        CleanupMode::Off,
        CleanupMode::Collapse,
        CleanupMode::CollapseHide,
    ];

    #[test]
    fn off_changes_nothing() {
        for own in [false, true] {
            for show_hidden in [false, true] {
                let c = collapse(
                    burst_rows(&[4, 5]),
                    CleanupMode::Off,
                    own,
                    show_hidden,
                    false,
                );
                assert_eq!(
                    shape(&c),
                    (1..=5).map(|id| (id, false, vec![])).collect::<Vec<_>>(),
                    "own {own}, show_hidden {show_hidden}"
                );
                assert_eq!((c.hidden_count, c.all_count), (0, 5));
            }
        }
    }

    #[test]
    fn a_burst_becomes_one_tile_led_by_its_best_frame() {
        for mode in [CleanupMode::Collapse, CleanupMode::CollapseHide] {
            let c = collapse(burst_rows(&[]), mode, false, false, false);
            assert_eq!(
                shape(&c),
                [
                    (1, false, vec![]),
                    (3, false, vec![(2, false), (4, false)]),
                    (5, false, vec![]),
                ],
                "{mode:?}"
            );
            assert_eq!((c.hidden_count, c.all_count), (0, 5));
        }
    }

    #[test]
    fn hidden_shots_leave_and_are_counted() {
        let c = collapse(
            burst_rows(&[4, 5]),
            CleanupMode::CollapseHide,
            false,
            false,
            false,
        );
        assert_eq!(
            shape(&c),
            [(1, false, vec![]), (3, false, vec![(2, false)])]
        );
        assert_eq!((c.hidden_count, c.all_count), (2, 5));

        let c = collapse(
            burst_rows(&[4, 5]),
            CleanupMode::CollapseHide,
            false,
            true,
            false,
        );
        assert_eq!(
            shape(&c),
            [
                (1, false, vec![]),
                (3, false, vec![(2, false), (4, true)]),
                (5, true, vec![]),
            ]
        );
        assert_eq!((c.hidden_count, c.all_count), (2, 5));
    }

    #[test]
    fn own_matches_collapse_but_never_hide() {
        for mode in [CleanupMode::Collapse, CleanupMode::CollapseHide] {
            for show_hidden in [false, true] {
                let c = collapse(burst_rows(&[4, 5]), mode, true, show_hidden, false);
                assert_eq!(
                    shape(&c),
                    [
                        (1, false, vec![]),
                        (3, false, vec![(2, false), (4, false)]),
                        (5, false, vec![]),
                    ],
                    "{mode:?}, show_hidden {show_hidden}"
                );
                assert_eq!((c.hidden_count, c.all_count), (0, 5));
            }
        }
    }

    #[test]
    fn collapse_mode_never_hides() {
        for show_hidden in [false, true] {
            let c = collapse(
                burst_rows(&[4, 5]),
                CleanupMode::Collapse,
                false,
                show_hidden,
                false,
            );
            assert_eq!(
                shape(&c),
                [
                    (1, false, vec![]),
                    (3, false, vec![(2, false), (4, false)]),
                    (5, false, vec![]),
                ]
            );
            assert_eq!((c.hidden_count, c.all_count), (0, 5));
        }
    }

    #[test]
    fn a_burst_never_disappears_whole() {
        // Burst 10's best frame (10) is not in the list; every listed frame is hidden.
        let rows = || {
            vec![
                row(1, None, false, 0.5, false),
                row(2, Some(10), false, 0.3, true),
                row(4, Some(10), false, 0.6, true),
                row(5, Some(10), false, 0.4, true),
                row(6, None, false, 0.5, false),
            ]
        };
        let c = collapse(rows(), CleanupMode::CollapseHide, false, false, false);
        assert_eq!(
            shape(&c),
            [(1, false, vec![]), (4, false, vec![]), (6, false, vec![])]
        );
        assert_eq!((c.hidden_count, c.all_count), (2, 5));

        let c = collapse(rows(), CleanupMode::CollapseHide, false, true, false);
        assert_eq!(
            shape(&c),
            [
                (1, false, vec![]),
                (4, false, vec![(2, true), (5, true)]),
                (6, false, vec![]),
            ]
        );
        assert_eq!(c.hidden_count, 2);

        // A tie in score keeps the first in list order.
        let tied = vec![
            row(2, Some(10), false, 0.5, true),
            row(4, Some(10), false, 0.5, true),
        ];
        let c = collapse(tied, CleanupMode::CollapseHide, false, false, false);
        assert_eq!(shape(&c), [(2, false, vec![])]);
        assert_eq!(c.hidden_count, 1);
    }

    #[test]
    fn a_burst_split_by_the_list_keeps_its_place() {
        // A match list: frames 1 and 4 of one burst at positions 1 and 4, 4 the best.
        let rows = vec![
            row(1, Some(1), false, 0.9, false),
            row(2, None, false, 0.8, false),
            row(3, None, false, 0.7, false),
            row(4, Some(1), true, 0.6, false),
            row(5, None, false, 0.5, false),
        ];
        for mode in [CleanupMode::Collapse, CleanupMode::CollapseHide] {
            let c = collapse(rows.clone(), mode, true, false, false);
            assert_eq!(
                shape(&c),
                [
                    (4, false, vec![(1, false)]),
                    (2, false, vec![]),
                    (3, false, vec![]),
                    (5, false, vec![]),
                ],
                "{mode:?}"
            );
        }
    }

    #[test]
    fn without_a_best_frame_the_highest_score_leads() {
        let rows = vec![
            row(1, Some(1), false, 0.2, false),
            row(2, Some(1), false, 0.7, false),
            row(3, Some(1), false, 0.4, false),
        ];
        let c = collapse(rows, CleanupMode::Collapse, false, false, false);
        assert_eq!(shape(&c), [(2, false, vec![(1, false), (3, false)])]);
        let unscored: Vec<ListRow> = (1..=2)
            .map(|id| ListRow {
                score: None,
                ..row(id, Some(1), false, 0.0, false)
            })
            .collect();
        let c = collapse(unscored, CleanupMode::Collapse, false, false, false);
        assert_eq!(shape(&c), [(1, false, vec![(2, false)])]);
    }

    #[test]
    fn leads_do_not_depend_on_show_hidden() {
        for mode in MODES {
            for own in [false, true] {
                let leads = |show_hidden| {
                    collapse(burst_rows(&[3, 5]), mode, own, show_hidden, false)
                        .tiles
                        .iter()
                        .filter(|t| !t.lead_hidden)
                        .map(|t| t.lead.photo.id)
                        .collect::<Vec<_>>()
                };
                assert_eq!(leads(false), leads(true), "{mode:?}, own {own}");
            }
        }
    }

    #[test]
    fn items_nest_one_level_with_scores_and_marks() {
        let c = collapse(
            burst_rows(&[4, 5]),
            CleanupMode::CollapseHide,
            false,
            true,
            false,
        );
        let score_of = |id: PhotoId| (id != 2).then_some(id as f32);
        let items: Vec<PhotoItem> = c.tiles.iter().map(|t| to_item(t, &score_of)).collect();
        assert_eq!(
            serde_json::to_value(&items).unwrap(),
            serde_json::json!([
                {"id": 1, "width": 30, "height": 20, "score": 1.0},
                {"id": 3, "width": 30, "height": 20, "score": 3.0, "similar": [
                    {"id": 2, "width": 30, "height": 20, "score": null},
                    {"id": 4, "width": 30, "height": 20, "score": 4.0, "hidden": true},
                ]},
                {"id": 5, "width": 30, "height": 20, "score": 5.0, "hidden": true},
            ])
        );
    }
}
