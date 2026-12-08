//! Guest lists with their cleanup columns, and hidden shots the owner shows again.

use pf_core::types::{EventId, PhotoId};
use pf_store::*;

fn store() -> Store {
    Store::open_in_memory().expect("open in-memory store")
}

fn event(s: &Store, slug: &str) -> EventId {
    s.create_event(NewEvent {
        slug: slug.into(),
        name: slug.into(),
        photo_dir: format!("C:/photos/{slug}"),
        password_hash: "x".into(),
        created_at: 1,
    })
    .unwrap()
    .id
}

fn add(s: &Store, event_id: EventId, rel_path: &str) -> PhotoId {
    s.insert_photo(
        NewPhoto {
            event_id,
            rel_path: rel_path.into(),
            file_size: 10,
            mtime_ms: 5_000,
            width: 400,
            height: 300,
            indexed_at: 1,
            converted: false,
            analysis: None,
        },
        &[],
    )
    .unwrap()
    .0
}

fn update(
    id: PhotoId,
    burst_id: Option<PhotoId>,
    burst_best: bool,
    score: Option<f32>,
    auto_hidden: bool,
) -> CleanupUpdate {
    CleanupUpdate {
        id,
        burst_id,
        burst_best,
        score,
        auto_hidden,
    }
}

/// `(id, burst_id, burst_best, score, hidden)` of one row.
type Summary = (PhotoId, Option<PhotoId>, bool, Option<f32>, bool);

fn summary(rows: &[ListRow]) -> Vec<Summary> {
    rows.iter()
        .map(|r| (r.photo.id, r.burst_id, r.burst_best, r.score, r.hidden))
        .collect()
}

#[test]
fn rows_carry_cleanup_columns_and_skip_excluded_photos() {
    let s = store();
    let ev = event(&s, "a");
    let other = event(&s, "b");
    // Inserted out of path order: the list is by `rel_path`.
    let c = add(&s, ev, "c.jpg");
    let a = add(&s, ev, "a.jpg");
    let b = add(&s, ev, "b.jpg");
    let d = add(&s, ev, "d.jpg");
    let foreign = add(&s, other, "a.jpg");
    s.apply_cleanup(
        ev,
        &[
            update(a, Some(a), true, Some(0.75), false),
            update(b, Some(a), false, Some(0.25), true),
            update(c, None, false, Some(0.5), false),
        ],
    )
    .unwrap();
    s.set_photos_excluded(ev, &[d], true, 1).unwrap();

    let rows = s.list_shared_cleanup(ev).unwrap();
    assert_eq!(
        summary(&rows),
        [
            (a, Some(a), true, Some(0.75), false),
            (b, Some(a), false, Some(0.25), true),
            (c, None, false, Some(0.5), false),
        ]
    );
    assert_eq!(rows[0].photo.rel_path, "a.jpg");
    assert_eq!((rows[0].photo.width, rows[0].photo.height), (400, 300));
    assert!(rows.iter().all(|r| !r.photo.excluded));

    // In the order given; excluded, unknown and foreign ids are left out.
    let rows = s
        .shared_cleanup_by_ids(ev, &[c, d, 999, foreign, b, a])
        .unwrap();
    assert_eq!(
        summary(&rows),
        [
            (c, None, false, Some(0.5), false),
            (b, Some(a), false, Some(0.25), true),
            (a, Some(a), true, Some(0.75), false),
        ]
    );
    assert!(s.list_shared_cleanup(other).unwrap()[0].burst_id.is_none());
}

#[test]
fn unhiding_is_by_path_and_survives_reindexing() {
    let s = store();
    let ev = event(&s, "a");
    let other = event(&s, "b");
    let a = add(&s, ev, "a.jpg");
    let b = add(&s, ev, "b.jpg");
    let foreign = add(&s, other, "b.jpg");
    s.apply_cleanup(ev, &[update(b, Some(a), false, Some(0.1), true)])
        .unwrap();
    s.apply_cleanup(other, &[update(foreign, None, false, Some(0.1), true)])
        .unwrap();
    let hidden = |ev, id| {
        s.shared_cleanup_by_ids(ev, &[id])
            .unwrap()
            .first()
            .map(|r| r.hidden)
    };
    assert_eq!(hidden(ev, b), Some(true));

    // A foreign id changes nothing.
    assert_eq!(s.set_unhidden(ev, &[foreign, 999], true).unwrap(), 0);
    assert_eq!(hidden(other, foreign), Some(true));

    assert_eq!(s.set_unhidden(ev, &[b, b], true).unwrap(), 1);
    assert_eq!(hidden(ev, b), Some(false));
    assert_eq!(s.unhidden_paths(ev).unwrap(), ["b.jpg".to_string()].into());
    // Still a bad shot by the numbers.
    assert!(s.get_photo(ev, b).unwrap().unwrap().auto_hidden);
    // The same path in another event is untouched.
    assert_eq!(hidden(other, foreign), Some(true));

    // Re-indexed: a new id at the same path, hidden again by the next regroup.
    let b2 = add(&s, ev, "b.jpg");
    assert_ne!(b2, b);
    s.apply_cleanup(ev, &[update(b2, Some(a), false, Some(0.1), true)])
        .unwrap();
    assert!(s.get_photo(ev, b2).unwrap().unwrap().auto_hidden);
    assert_eq!(hidden(ev, b2), Some(false));

    // Undone: hidden again.
    assert_eq!(s.set_unhidden(ev, &[b2], false).unwrap(), 1);
    assert_eq!(hidden(ev, b2), Some(true));
    assert!(s.unhidden_paths(ev).unwrap().is_empty());
}

#[test]
fn unhide_bumps_the_list_revision_once() {
    let s = store();
    let ev = event(&s, "a");
    let a = add(&s, ev, "a.jpg");
    let b = add(&s, ev, "b.jpg");
    s.apply_cleanup(
        ev,
        &[
            update(a, None, false, Some(0.1), true),
            update(b, None, false, Some(0.1), true),
        ],
    )
    .unwrap();
    assert_eq!(s.exclusion_rev(ev).unwrap(), 0);
    assert_eq!(s.set_unhidden(ev, &[a, b], true).unwrap(), 2);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 1, "one bump for two photos");
    assert_eq!(s.set_unhidden(ev, &[a, b], true).unwrap(), 0);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 1, "nothing changed");
    assert_eq!(s.set_unhidden(ev, &[a], false).unwrap(), 1);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 2);
    assert_eq!(s.set_unhidden(ev, &[a], false).unwrap(), 0);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 2);
}
