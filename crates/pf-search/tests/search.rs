use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pf_core::config::EMBED_DIM;
use pf_core::types::PhotoId;
use pf_search::{EventIndex, PhotoMatch, SearchRegistry};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

/// 512-d one-hot vector at `i`.
fn u(i: usize) -> Vec<f32> {
    let mut v = vec![0.0; EMBED_DIM];
    v[i] = 1.0;
    v
}

/// `a·x + b·y`.
fn mix(a: f32, x: &[f32], b: f32, y: &[f32]) -> Vec<f32> {
    x.iter().zip(y).map(|(x, y)| a * x + b * y).collect()
}

/// A unit vector with cosine `c` to `u(0)`, the rest along `u(other)`.
fn at_cos(c: f32, other: usize) -> Vec<f32> {
    mix(c, &u(0), (1.0 - c * c).sqrt(), &u(other))
}

fn normalize(v: &[f32]) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter().map(|x| x / n).collect()
}

fn ids(m: &[PhotoMatch]) -> Vec<PhotoId> {
    m.iter().map(|m| m.photo_id).collect()
}

fn assert_close(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!((x - y).abs() < 1e-5, "component {i}: {x} vs {y}");
    }
}

#[test]
fn groups_faces_by_photo_with_best_score() {
    let idx = EventIndex::from_faces([(1, 1, at_cos(0.9, 1)), (2, 1, at_cos(0.5, 2))]);
    let m = idx.search(&u(0), 0.40);
    assert_eq!(ids(&m), [1]);
    assert!((m[0].score - 0.9).abs() < 1e-5, "score {}", m[0].score);
}

#[test]
fn threshold_is_inclusive() {
    let idx = EventIndex::from_faces([(1, 7, u(0))]);
    let m = idx.search(&u(0), 1.0);
    assert_eq!(
        m,
        [PhotoMatch {
            photo_id: 7,
            score: 1.0
        }]
    );
}

#[test]
fn sorted_by_score_then_photo_id() {
    let idx = EventIndex::from_faces([
        (1, 3, at_cos(0.7, 1)),
        (2, 1, at_cos(0.9, 2)),
        (3, 2, at_cos(0.7, 3)),
        (4, 4, at_cos(0.9, 4)),
        (5, 5, at_cos(0.1, 5)),
    ]);
    assert_eq!(ids(&idx.search(&u(0), 0.40)), [1, 4, 2, 3]);
}

#[test]
fn expansion_finds_another_angle() {
    let s = u(0);
    let a = mix(0.8, &u(0), 0.6, &u(1)); // cos(s, a) = 0.80  -> used for expansion
    let b = mix(0.3, &u(0), 0.954, &u(1)); // cos(s, b) = 0.30  -> missed by the plain search
    let idx = EventIndex::from_faces([(1, 10, a), (2, 20, b)]);
    assert_eq!(ids(&idx.search(&s, 0.40)), [10]);
    let expanded = idx.search_expanded(&s, 0.40);
    assert_eq!(ids(&expanded), [10, 20]); // cos(expanded, b) ≈ 0.586
    assert!(
        (expanded[1].score - 0.586).abs() < 1e-3,
        "score {}",
        expanded[1].score
    );
}

#[test]
fn expansion_ignores_faces_below_0_55() {
    let s = u(0);
    let idx = EventIndex::from_faces([(1, 10, at_cos(0.5, 1))]);
    assert_eq!(idx.expand_query(&s), s);
}

#[test]
fn expansion_threshold_0_55_is_inclusive() {
    let s = u(0);
    let f = at_cos(0.55, 1);
    let idx = EventIndex::from_faces([(1, 10, f.clone())]);
    let want = normalize(&mix(1.0, &s, 1.0, &f));
    assert_close(&idx.expand_query(&s), &want);
}

#[test]
fn expansion_uses_at_most_five_faces() {
    let s = u(0);
    let cosines = [0.90, 0.91, 0.92, 0.93, 0.94, 0.95, 0.96, 0.97];
    let faces: Vec<Vec<f32>> = cosines
        .iter()
        .enumerate()
        .map(|(k, &c)| at_cos(c, k + 1))
        .collect();
    // Insert in a scrambled order so position does not decide the pick.
    let order = [3usize, 7, 0, 5, 1, 6, 2, 4];
    let idx = EventIndex::from_faces(
        order
            .iter()
            .map(|&k| (k as i64 + 1, k as i64 + 100, faces[k].clone())),
    );
    let mut sum = s.clone();
    for f in &faces[3..] {
        sum = mix(1.0, &sum, 1.0, f);
    }
    assert_close(&idx.expand_query(&s), &normalize(&sum));
}

#[test]
fn expanded_never_loses_plain_matches() {
    let s = u(0);
    // Six faces pull the expanded query toward u(1); photo 99 sits along u(2) and
    // drops below the threshold for the expanded query alone.
    let mut rows: Vec<(i64, i64, Vec<f32>)> =
        (0..6).map(|k| (k + 1, k + 10, at_cos(0.6, 1))).collect();
    rows.push((50, 99, at_cos(0.45, 2)));
    let idx = EventIndex::from_faces(rows);

    let q = idx.expand_query(&s);
    let c: f32 = q.iter().zip(&at_cos(0.45, 2)).map(|(a, b)| a * b).sum();
    assert!(
        c < 0.40,
        "setup: expanded query should miss photo 99 (cos {c})"
    );

    let plain = idx.search(&s, 0.40);
    let expanded = idx.search_expanded(&s, 0.40);
    for p in &plain {
        let e = expanded
            .iter()
            .find(|e| e.photo_id == p.photo_id)
            .unwrap_or_else(|| panic!("photo {} lost by expansion", p.photo_id));
        assert!(e.score >= p.score);
    }
    assert!(ids(&expanded).contains(&99));
}

#[test]
fn remove_photos_drops_all_their_faces() {
    let mut idx = EventIndex::from_faces([
        (1, 10, at_cos(0.9, 1)),
        (2, 20, at_cos(0.8, 2)),
        (3, 10, at_cos(0.7, 3)),
        (4, 30, at_cos(0.6, 4)),
    ]);
    assert_eq!(idx.len(), 4);
    idx.remove_photos(&HashSet::from([10, 30]));
    assert_eq!(idx.len(), 1);
    let m = idx.search(&u(0), 0.0);
    assert_eq!(ids(&m), [20]);
    assert!((m[0].score - 0.8).abs() < 1e-5);

    idx.push(5, 40, &at_cos(0.95, 5));
    assert_eq!(idx.len(), 2);
    assert_eq!(ids(&idx.search(&u(0), 0.0)), [40, 20]);
}

#[test]
fn empty_index_returns_nothing() {
    let idx = EventIndex::new();
    assert_eq!(idx.len(), 0);
    assert!(idx.is_empty());
    assert!(idx.search(&u(0), 0.0).is_empty());
    assert!(idx.search_expanded(&u(0), 0.0).is_empty());
    assert_eq!(idx.expand_query(&u(0)), u(0));
    assert_eq!(EventIndex::default().len(), 0);
}

#[test]
fn registry_insert_get_remove() {
    let reg = SearchRegistry::new();
    assert!(reg.get(1).is_none());

    let first = reg.insert(1, EventIndex::from_faces([(1, 10, u(0))]));
    let second = reg.insert(1, EventIndex::from_faces([(2, 20, u(1)), (3, 30, u(2))]));
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(second.read().len(), 1);

    let got = reg.get(1).expect("event 1 present");
    assert!(Arc::ptr_eq(&first, &got));
    assert!(reg.get(2).is_none());

    reg.remove(1);
    assert!(reg.get(1).is_none());
    reg.remove(1); // removing a missing event is a no-op

    let fresh = reg.insert(1, EventIndex::new());
    assert!(!Arc::ptr_eq(&first, &fresh));
}

fn random_unit(rng: &mut StdRng) -> Vec<f32> {
    let v: Vec<f32> = (0..EMBED_DIM)
        .map(|_| rng.random::<f32>() * 2.0 - 1.0)
        .collect();
    normalize(&v)
}

#[test]
#[ignore = "run with --release"]
fn sixty_thousand_faces_under_50_ms() {
    let mut rng = StdRng::seed_from_u64(7);
    let selfie = random_unit(&mut rng);
    let mut idx = EventIndex::new();
    for i in 0..60_000i64 {
        let e = if i % 6000 == 0 {
            // A handful of near-duplicates so the expansion path does real work.
            let noise = random_unit(&mut rng);
            normalize(&mix(1.0, &selfie, 0.5, &noise))
        } else {
            random_unit(&mut rng)
        };
        idx.push(i, i / 3, &e);
    }
    assert_eq!(idx.len(), 60_000);

    let _ = idx.search_expanded(&selfie, 0.40); // warm up
    let mut times = Vec::new();
    let mut found = 0;
    for _ in 0..5 {
        let t = Instant::now();
        let m = idx.search_expanded(&selfie, 0.40);
        times.push(t.elapsed());
        found = m.len();
    }
    times.sort();
    let median = times[times.len() / 2];
    assert!(
        found >= 10,
        "planted near-duplicates should match (got {found})"
    );
    assert!(
        median < Duration::from_millis(50),
        "search_expanded took {times:?}"
    );
    eprintln!("search_expanded over 60k faces: median {median:?}, all {times:?}");
}

#[test]
fn excluded_photos_never_match() {
    let index = EventIndex::from_faces([(1, 10, u(0)), (2, 11, u(0)), (3, 12, u(1))]);
    assert_eq!(
        ids(&index.search_expanded_excluding(&u(0), 0.5, &HashSet::from([11]))),
        [10]
    );
    assert_eq!(
        index.search_expanded_excluding(&u(0), 0.5, &HashSet::new()),
        index.search_expanded(&u(0), 0.5)
    );
}

#[test]
fn excluded_faces_do_not_feed_expansion() {
    let s = u(0);
    let a = mix(0.8, &u(0), 0.6, &u(1)); // photo 10: confident match, drives the expansion
    let b = mix(0.3, &u(0), 0.954, &u(1)); // photo 20: reached only through the expanded query
    let idx = EventIndex::from_faces([(1, 10, a), (2, 20, b)]);
    assert_eq!(ids(&idx.search_expanded(&s, 0.40)), [10, 20]);
    assert!(
        idx.search_expanded_excluding(&s, 0.40, &HashSet::from([10]))
            .is_empty()
    );
    assert_eq!(
        ids(&idx.search_expanded_excluding(&s, 0.40, &HashSet::from([20]))),
        [10]
    );
}

#[test]
fn nearest_faces_are_best_first_and_capped() {
    let idx = EventIndex::from_faces([
        (1, 10, at_cos(0.3, 1)),
        (2, 10, at_cos(0.9, 2)),
        (3, 11, at_cos(0.6, 3)),
        (4, 12, at_cos(0.9, 4)),
        (5, 13, at_cos(-0.5, 5)),
    ]);
    let near = idx.nearest_faces(&u(0), 3);
    let got: Vec<(i64, PhotoId)> = near.iter().map(|&(f, p, _)| (f, p)).collect();
    // Equal cosines go to the lower face id.
    assert_eq!(got, [(2, 10), (4, 12), (3, 11)]);
    assert!((near[0].2 - 0.9).abs() < 1e-5, "cosine {}", near[0].2);
    assert!((near[2].2 - 0.6).abs() < 1e-5, "cosine {}", near[2].2);
    // Fewer faces than asked for: all of them, the negative one last.
    let all = idx.nearest_faces(&u(0), 10);
    assert_eq!(all.iter().map(|n| n.0).collect::<Vec<_>>(), [2, 4, 3, 1, 5]);
    assert!(idx.nearest_faces(&u(0), 0).is_empty());
    assert!(EventIndex::new().nearest_faces(&u(0), 3).is_empty());
}
