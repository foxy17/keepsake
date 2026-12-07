//! The analysis columns: what burst grouping reads back, and the cleanup results it writes.

use pf_core::types::{BBox, EventId, FaceExtras, FaceId, FaceSignals, PhotoId, PhotoSignals};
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

fn photo(event_id: EventId, rel_path: &str, analysis: Option<PhotoSignals>) -> NewPhoto {
    NewPhoto {
        event_id,
        rel_path: rel_path.into(),
        file_size: 10,
        mtime_ms: 5_000,
        width: 400,
        height: 300,
        indexed_at: 1,
        converted: false,
        analysis,
    }
}

fn face(x: f32, seed: f32, signals: Option<FaceSignals>) -> NewFace {
    NewFace {
        bbox: BBox {
            x,
            y: 20.0,
            w: 100.0,
            h: 120.0,
        },
        det_score: 0.9,
        embedding: (0..512).map(|i| i as f32 * 0.001 + seed).collect(),
        signals,
    }
}

fn signals(blur: f32, extras: FaceExtras) -> FaceSignals {
    FaceSignals {
        landmarks: [[1.5, 2.5], [3.5, 4.5], [5.5, 6.5], [7.5, 8.5], [9.5, 10.5]],
        norm: 21.25,
        rel_size: 0.75,
        blur,
        roll: -3.5,
        yaw: 0.125,
        pitch: 0.5,
        extras,
    }
}

fn add(s: &Store, p: NewPhoto, faces: &[NewFace]) -> (PhotoId, Vec<i64>) {
    s.insert_photo(p, faces).unwrap()
}

#[test]
fn cleanup_inputs_carry_only_analysed_faces() {
    let s = store();
    let a = event(&s, "a");
    let b = event(&s, "b");
    let analysed = signals(
        88.0,
        FaceExtras {
            eye_ratio: Some(0.25),
            quality: None,
            smile: Some(0.75),
        },
    );
    let analysis = PhotoSignals {
        taken_at: 1_700_000_000,
        taken_exif: true,
        // The top bit set: stored as a negative i64, read back bit for bit.
        dhash: u64::MAX - 5,
        graded: true,
    };
    let (p1, f1) = add(
        &s,
        photo(a, "one.jpg", Some(analysis)),
        &[face(10.0, 0.0, Some(analysed)), face(200.0, 1.0, None)],
    );
    let (p2, _) = add(&s, photo(a, "two.jpg", None), &[face(10.0, 2.0, None)]);
    add(
        &s,
        photo(b, "other.jpg", Some(analysis)),
        &[face(10.0, 3.0, Some(analysed))],
    );

    let inputs = s.cleanup_inputs(a).unwrap();
    assert_eq!(inputs.len(), 2, "only event a's photos");
    let one = inputs.iter().find(|p| p.id == p1).unwrap();
    assert_eq!(one.rel_path, "one.jpg");
    assert_eq!((one.width, one.height), (400, 300));
    assert_eq!(one.taken_at, Some(1_700_000_000));
    assert!(one.taken_exif);
    assert_eq!(one.dhash, Some(u64::MAX - 5));
    assert_eq!(
        one.faces,
        vec![CleanupFace {
            face_id: f1[0],
            bbox: face(10.0, 0.0, None).bbox,
            embedding: face(10.0, 0.0, None).embedding,
            signals: analysed,
        }],
        "the face without signals is left out"
    );

    let two = inputs.iter().find(|p| p.id == p2).unwrap();
    assert_eq!(two.taken_at, None);
    assert!(!two.taken_exif);
    assert_eq!(two.dhash, None);
    assert!(two.faces.is_empty());
}

#[test]
fn apply_cleanup_sets_and_clears() {
    let s = store();
    let a = event(&s, "a");
    let b = event(&s, "b");
    let (p1, _) = add(&s, photo(a, "one.jpg", None), &[]);
    let (p2, _) = add(&s, photo(a, "two.jpg", None), &[]);
    let (q, _) = add(&s, photo(b, "other.jpg", None), &[]);
    let row = |id, burst_id, burst_best, score, auto_hidden| CleanupUpdate {
        id,
        burst_id,
        burst_best,
        score,
        auto_hidden,
    };

    s.apply_cleanup(
        a,
        &[
            row(p1, Some(3), true, Some(0.75), false),
            row(p2, Some(3), false, Some(0.25), true),
            // Another event's photo listed under `a` is not touched.
            row(q, Some(3), true, Some(0.5), true),
        ],
    )
    .unwrap();
    let state = |id| s.analysis_state(id).unwrap().unwrap();
    assert_eq!(
        (
            state(p1).burst_id,
            state(p1).burst_best,
            state(p1).score,
            state(p1).auto_hidden
        ),
        (Some(3), true, Some(0.75), false)
    );
    assert_eq!(
        (
            state(p2).burst_id,
            state(p2).burst_best,
            state(p2).score,
            state(p2).auto_hidden
        ),
        (Some(3), false, Some(0.25), true)
    );
    let untouched = state(q);
    assert_eq!(
        (
            untouched.burst_id,
            untouched.burst_best,
            untouched.score,
            untouched.auto_hidden
        ),
        (None, false, None, false)
    );
    // The photo list sees the same columns.
    let listed = s.get_photo(a, p2).unwrap().unwrap();
    assert_eq!((listed.burst_id, listed.auto_hidden), (Some(3), true));

    s.apply_cleanup(
        a,
        &[
            row(p1, None, false, None, false),
            row(p2, None, false, None, false),
        ],
    )
    .unwrap();
    for id in [p1, p2] {
        let st = state(id);
        assert_eq!(
            (st.burst_id, st.burst_best, st.score, st.auto_hidden),
            (None, false, None, false)
        );
    }
    assert_eq!(s.get_photo(a, p1).unwrap().unwrap().burst_id, None);
}

#[test]
fn analysis_state_reports_version_and_grading() {
    let s = store();
    let a = event(&s, "a");
    let analysis = PhotoSignals {
        taken_at: 7,
        taken_exif: false,
        dhash: 1,
        graded: true,
    };
    let (done, _) = add(&s, photo(a, "done.jpg", Some(analysis)), &[]);
    let (old, _) = add(&s, photo(a, "old.jpg", None), &[]);
    let st = s.analysis_state(done).unwrap().unwrap();
    assert_eq!(
        (st.analysis_ver, st.graded),
        (pf_core::config::ANALYSIS_VERSION, true)
    );
    let st = s.analysis_state(old).unwrap().unwrap();
    assert_eq!((st.analysis_ver, st.graded), (0, false));
    assert!(s.analysis_state(old + 1000).unwrap().is_none());
}

#[test]
fn photos_to_analyse_lists_old_and_ungraded() {
    let s = store();
    let a = event(&s, "a");
    let b = event(&s, "b");
    let signals = |graded| PhotoSignals {
        taken_at: 7,
        taken_exif: false,
        dhash: 1,
        graded,
    };
    let (old, _) = add(&s, photo(a, "old.jpg", None), &[]);
    let (ungraded, _) = add(&s, photo(a, "ungraded.jpg", Some(signals(false))), &[]);
    let (graded, _) = add(&s, photo(a, "graded.jpg", Some(signals(true))), &[]);
    add(&s, photo(b, "other.jpg", None), &[]);

    let ids = |want_graded| -> Vec<PhotoId> {
        s.photos_to_analyse(a, want_graded)
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect()
    };
    assert_eq!(ids(false), vec![old], "only the never-analysed photo");
    assert_eq!(ids(true), vec![old, ungraded], "and the ungraded one");
    assert!(!ids(true).contains(&graded));

    // The listed file carries what the backfill compares against the disk.
    let listed = s.photos_to_analyse(a, false).unwrap().remove(0);
    assert_eq!(
        (listed.rel_path.as_str(), listed.file_size, listed.mtime_ms),
        ("old.jpg", 10, 5_000)
    );
}

/// Everything about a photo and its faces except the signal columns.
#[derive(Debug, PartialEq)]
struct Snapshot {
    photo: PhotoRow,
    faces: Vec<(FaceId, PhotoId, Vec<f32>)>,
    boxes: Vec<(FaceId, BBox, f32)>,
}

fn snapshot(s: &Store, event: EventId, id: PhotoId) -> Snapshot {
    let row = s.photo_analysis(event, id).unwrap().expect("photo");
    Snapshot {
        photo: row.photo,
        faces: s
            .load_faces(event)
            .unwrap()
            .into_iter()
            .map(|f| (f.face_id, f.photo_id, f.embedding))
            .collect(),
        boxes: row.faces.iter().map(|f| (f.0, f.1, f.2)).collect(),
    }
}

#[test]
fn set_analysis_never_touches_ids_boxes_or_embeddings() {
    let s = store();
    let a = event(&s, "a");
    let (p, f) = add(
        &s,
        photo(a, "one.jpg", None),
        &[face(10.0, 0.0, None), face(200.0, 1.0, None)],
    );
    let (other, other_faces) = add(&s, photo(a, "two.jpg", None), &[face(10.0, 2.0, None)]);
    let before = snapshot(&s, a, p);
    let other_before = snapshot(&s, a, other);
    assert_eq!(s.stored_faces(p).unwrap().len(), 2);

    let analysed = signals(
        42.0,
        FaceExtras {
            eye_ratio: Some(0.25),
            quality: Some(0.5),
            smile: None,
        },
    );
    let photo_signals = PhotoSignals {
        taken_at: 1_700_000_000,
        taken_exif: true,
        dhash: u64::MAX - 1,
        graded: true,
    };
    // Only the first face is listed; a face of another photo listed with it is left alone.
    s.set_analysis(
        p,
        photo_signals,
        &[(f[0], analysed), (other_faces[0], analysed)],
    )
    .unwrap();

    assert_eq!(snapshot(&s, a, p), before, "ids, boxes and embeddings stay");
    assert_eq!(snapshot(&s, a, other), other_before);
    let row = s.photo_analysis(a, p).unwrap().unwrap();
    assert_eq!(row.signals, Some(photo_signals));
    assert_eq!(row.faces[0].3, Some(analysed));
    assert_eq!(row.faces[1].3, None, "a face not listed keeps NULL signals");
    let st = s.analysis_state(p).unwrap().unwrap();
    assert_eq!(
        (st.analysis_ver, st.graded),
        (pf_core::config::ANALYSIS_VERSION, true)
    );
    let untouched = s.photo_analysis(a, other).unwrap().unwrap();
    assert_eq!(untouched.signals, None);
    assert_eq!(untouched.faces[0].3, None);

    // The stored boxes come back in face id order.
    assert_eq!(
        s.stored_faces(p).unwrap(),
        vec![
            (f[0], face(10.0, 0.0, None).bbox),
            (f[1], face(200.0, 1.0, None).bbox)
        ]
    );
}

#[test]
fn photo_analysis_reads_the_burst_in_capture_order() {
    let s = store();
    let a = event(&s, "a");
    let b = event(&s, "b");
    let at = |t| PhotoSignals {
        taken_at: t,
        taken_exif: false,
        dhash: 0,
        graded: false,
    };
    // Ids and capture times in different orders.
    let (late, _) = add(&s, photo(a, "late.jpg", Some(at(30))), &[]);
    let (early, _) = add(&s, photo(a, "early.jpg", Some(at(10))), &[]);
    let (mid, _) = add(&s, photo(a, "mid.jpg", Some(at(20))), &[]);
    let (alone, _) = add(&s, photo(a, "alone.jpg", Some(at(99))), &[]);
    let burst = late.min(early).min(mid);
    let row = |id, best, score, hidden| CleanupUpdate {
        id,
        burst_id: Some(burst),
        burst_best: best,
        score: Some(score),
        auto_hidden: hidden,
    };
    s.apply_cleanup(
        a,
        &[
            row(late, false, 0.25, true),
            row(early, true, 0.75, false),
            row(mid, false, 0.5, false),
        ],
    )
    .unwrap();

    let got = s.photo_analysis(a, mid).unwrap().unwrap();
    assert_eq!(
        got.burst,
        vec![
            (early, Some(0.75), true, false),
            (mid, Some(0.5), false, false),
            (late, Some(0.25), false, true),
        ]
    );
    assert_eq!((got.score, got.auto_hidden), (Some(0.5), false));
    assert_eq!(got.photo.burst_id, Some(burst));
    assert!(
        s.photo_analysis(a, alone)
            .unwrap()
            .unwrap()
            .burst
            .is_empty()
    );
    assert!(s.photo_analysis(b, mid).unwrap().is_none(), "another event");
}
