//! Bursts, best frames and hidden frames.

use pf_analysis::{BurstFace, BurstPhoto, CleanupRow, photo_score, plan_cleanup, pose};
use pf_core::api::Strictness;
use pf_core::types::{BBox, FaceExtras, FaceSignals, PhotoId};

/// InsightFace `arcface_dst` on a 112x112 crop: left eye, right eye, nose tip, mouth corners.
const TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

const LEFT: BBox = BBox {
    x: 0.10,
    y: 0.20,
    w: 0.20,
    h: 0.30,
};
const LEFT_MOVED: BBox = BBox {
    x: 0.12,
    y: 0.21,
    w: 0.20,
    h: 0.30,
};
const RIGHT: BBox = BBox {
    x: 0.60,
    y: 0.20,
    w: 0.20,
    h: 0.30,
};
const RIGHT_MOVED: BBox = BBox {
    x: 0.61,
    y: 0.19,
    w: 0.20,
    h: 0.30,
};
/// 40 bits apart from 0: over every strictness's dHash limit.
const FAR_HASH: u64 = (1 << 40) - 1;

fn face(
    blur: f32,
    eye_ratio: Option<f32>,
    smile: Option<f32>,
    quality: Option<f32>,
    rel_size: f32,
) -> FaceSignals {
    let p = pose(&TEMPLATE);
    FaceSignals {
        landmarks: TEMPLATE,
        norm: 20.0,
        rel_size,
        blur,
        roll: p.roll,
        yaw: p.yaw,
        pitch: p.pitch,
        extras: FaceExtras {
            eye_ratio,
            quality,
            smile,
        },
    }
}

fn sharp() -> FaceSignals {
    face(120.0, None, None, None, 1.0)
}

/// A unit embedding that is orthogonal to every other person's.
fn person(n: usize) -> Vec<f32> {
    let mut e = vec![0.0; 8];
    e[n] = 1.0;
    e
}

fn someone(n: usize, bbox: BBox) -> BurstFace {
    BurstFace {
        bbox,
        embedding: person(n),
        signals: sharp(),
    }
}

/// A face whose identity and place do not matter (the frames are linked by their hash).
fn with(signals: FaceSignals) -> BurstFace {
    BurstFace {
        bbox: LEFT,
        embedding: person(0),
        signals,
    }
}

fn photo(id: PhotoId, at: Option<i64>, dhash: Option<u64>, faces: Vec<BurstFace>) -> BurstPhoto {
    BurstPhoto {
        id,
        rel_path: format!("IMG_{id:04}.jpg"),
        taken_at: at,
        taken_exif: true,
        dhash,
        faces,
    }
}

fn row(rows: &[CleanupRow], id: PhotoId) -> CleanupRow {
    *rows.iter().find(|r| r.id == id).expect("a row per photo")
}

fn bursts(rows: &[CleanupRow]) -> Vec<Option<PhotoId>> {
    rows.iter().map(|r| r.burst_id).collect()
}

#[test]
fn a_burst_needs_time_and_likeness() {
    let photos = [
        photo(7, Some(100), Some(0), vec![]),
        photo(3, Some(101), Some(0), vec![]),
        photo(5, Some(102), Some(0), vec![]),
        photo(2, Some(108), Some(0), vec![]),
    ];
    let rows = plan_cleanup(&photos, Strictness::Normal);
    assert_eq!(bursts(&rows), [Some(3), Some(3), Some(3), None]);

    // Within the gap, and the hash within each strictness's limit.
    for (s, bits) in [
        (Strictness::Strict, 6),
        (Strictness::Normal, 10),
        (Strictness::Loose, 14),
    ] {
        let near = (1u64 << bits) - 1;
        let pair = [
            photo(1, Some(0), Some(0), vec![]),
            photo(2, Some(5), Some(near), vec![]),
        ];
        assert_eq!(bursts(&plan_cleanup(&pair, s)), [Some(1), Some(1)], "{s:?}");
        let over = (1u64 << (bits + 1)) - 1;
        let pair = [
            photo(1, Some(0), Some(0), vec![]),
            photo(2, Some(5), Some(over), vec![]),
        ];
        assert_eq!(bursts(&plan_cleanup(&pair, s)), [None, None], "{s:?}");
    }
    // A missing hash never links on its own.
    let pair = [
        photo(1, Some(0), None, vec![]),
        photo(2, Some(1), None, vec![]),
    ];
    assert_eq!(
        bursts(&plan_cleanup(&pair, Strictness::Loose)),
        [None, None]
    );
}

#[test]
fn time_alone_never_makes_a_burst() {
    let photos = [
        photo(1, Some(10), Some(0), vec![someone(0, LEFT)]),
        photo(2, Some(11), Some(FAR_HASH), vec![someone(1, LEFT)]),
    ];
    for s in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
        assert_eq!(bursts(&plan_cleanup(&photos, s)), [None, None]);
    }
}

#[test]
fn same_people_same_places_is_a_burst_even_when_the_hash_differs() {
    let first = photo(
        1,
        Some(10),
        Some(0),
        vec![someone(0, LEFT), someone(1, RIGHT)],
    );
    let same = photo(
        2,
        Some(11),
        Some(FAR_HASH),
        vec![someone(1, RIGHT_MOVED), someone(0, LEFT_MOVED)],
    );
    let rows = plan_cleanup(&[first.clone(), same], Strictness::Normal);
    assert_eq!(bursts(&rows), [Some(1), Some(1)]);

    let swapped = photo(
        2,
        Some(11),
        Some(FAR_HASH),
        vec![someone(0, RIGHT), someone(1, LEFT)],
    );
    let rows = plan_cleanup(&[first.clone(), swapped], Strictness::Normal);
    assert_eq!(bursts(&rows), [None, None]);

    let fewer = photo(2, Some(11), Some(FAR_HASH), vec![someone(0, LEFT)]);
    let rows = plan_cleanup(&[first, fewer], Strictness::Normal);
    assert_eq!(bursts(&rows), [None, None]);

    // Two photos without faces are not "the same people".
    let rows = plan_cleanup(
        &[
            photo(1, Some(10), Some(0), vec![]),
            photo(2, Some(11), Some(FAR_HASH), vec![]),
        ],
        Strictness::Loose,
    );
    assert_eq!(bursts(&rows), [None, None]);
}

#[test]
fn exif_and_file_times_do_not_mix() {
    let exif = photo(1, Some(10), Some(0), vec![]);
    let mut file = photo(2, Some(10), Some(0), vec![]);
    file.taken_exif = false;
    let rows = plan_cleanup(&[exif, file], Strictness::Loose);
    assert_eq!(bursts(&rows), [None, None]);

    let mut both_file = [
        photo(1, Some(10), Some(0), vec![]),
        photo(2, Some(11), Some(0), vec![]),
    ];
    for p in &mut both_file {
        p.taken_exif = false;
    }
    assert_eq!(
        bursts(&plan_cleanup(&both_file, Strictness::Normal)),
        [Some(1), Some(1)]
    );

    let photos = [
        photo(1, None, Some(0), vec![]),
        photo(2, None, Some(0), vec![]),
        photo(3, Some(10), Some(0), vec![]),
        photo(4, Some(10), Some(0), vec![]),
    ];
    let rows = plan_cleanup(&photos, Strictness::Loose);
    assert_eq!(bursts(&rows), [None, None, Some(3), Some(3)]);
}

/// `photo` with a file time (no EXIF time).
fn file_photo(id: PhotoId, at: i64, dhash: u64, faces: Vec<BurstFace>) -> BurstPhoto {
    BurstPhoto {
        taken_exif: false,
        ..photo(id, Some(at), Some(dhash), faces)
    }
}

#[test]
fn file_time_photos_link_by_hash_only() {
    let faces = || vec![someone(0, LEFT), someone(1, RIGHT)];
    let moved = || vec![someone(1, RIGHT_MOVED), someone(0, LEFT_MOVED)];
    for s in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
        // Same people in the same places, hashes far apart: a burst with EXIF times only.
        let exif = [
            photo(1, Some(10), Some(0), faces()),
            photo(2, Some(11), Some(FAR_HASH), moved()),
        ];
        assert_eq!(bursts(&plan_cleanup(&exif, s)), [Some(1), Some(1)], "{s:?}");
        let file = [
            file_photo(1, 10, 0, faces()),
            file_photo(2, 11, FAR_HASH, moved()),
        ];
        assert_eq!(bursts(&plan_cleanup(&file, s)), [None, None], "{s:?}");
        // Copies a second apart still make a burst, faces or not.
        let copies = [
            file_photo(1, 10, 0, faces()),
            file_photo(2, 11, 0, faces()),
            file_photo(3, 12, 0, vec![]),
        ];
        assert_eq!(bursts(&plan_cleanup(&copies, s)), [Some(1); 3], "{s:?}");
    }
}

#[test]
fn file_time_photos_use_the_strict_hash_limit() {
    // 8 bits apart: over Strict's limit (6), within Normal's (10) and Loose's (14).
    let between = (1u64 << 8) - 1;
    let exif = [
        photo(1, Some(10), Some(0), vec![]),
        photo(2, Some(11), Some(between), vec![]),
    ];
    assert_eq!(
        bursts(&plan_cleanup(&exif, Strictness::Normal)),
        [Some(1), Some(1)]
    );
    let strict = (1u64 << 6) - 1;
    for s in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
        let file = [
            file_photo(1, 10, 0, vec![]),
            file_photo(2, 11, between, vec![]),
        ];
        assert_eq!(bursts(&plan_cleanup(&file, s)), [None, None], "{s:?}");
        // Within Strict's limit links at every strictness.
        let file = [
            file_photo(1, 10, 0, vec![]),
            file_photo(2, 11, strict, vec![]),
        ];
        assert_eq!(bursts(&plan_cleanup(&file, s)), [Some(1), Some(1)], "{s:?}");
    }
}

#[test]
fn the_best_frame_is_the_highest_score_then_the_earliest() {
    // Without the extra models a face scores blur / 120: 0.6, 0.9, 0.9.
    let photos = [
        photo(
            9,
            Some(12),
            Some(0),
            vec![with(face(108.0, None, None, None, 1.0))],
        ),
        photo(
            4,
            Some(10),
            Some(0),
            vec![with(face(72.0, None, None, None, 1.0))],
        ),
        photo(
            6,
            Some(11),
            Some(0),
            vec![with(face(108.0, None, None, None, 1.0))],
        ),
        photo(2, Some(9), Some(0), vec![]),
    ];
    let rows = plan_cleanup(&photos, Strictness::Normal);
    assert_eq!(bursts(&rows), [Some(2); 4]);
    let best: Vec<PhotoId> = rows.iter().filter(|r| r.burst_best).map(|r| r.id).collect();
    assert_eq!(best, [6]);
    assert!((row(&rows, 4).score.unwrap() - 0.6).abs() < 1e-6);
    assert_eq!(row(&rows, 2).score, None);
    assert!(rows.iter().all(|r| !r.auto_hidden));
}

#[test]
fn photos_without_faces_form_bursts_and_keep_the_first_as_best() {
    let photos = [
        photo(8, Some(21), Some(0), vec![]),
        photo(5, Some(20), Some(1), vec![]),
        photo(3, Some(22), Some(3), vec![]),
    ];
    let rows = plan_cleanup(&photos, Strictness::Normal);
    assert_eq!(bursts(&rows), [Some(3); 3]);
    let best: Vec<PhotoId> = rows.iter().filter(|r| r.burst_best).map(|r| r.id).collect();
    assert_eq!(best, [5]);
    assert!(rows.iter().all(|r| r.score.is_none() && !r.auto_hidden));
}

/// Two frames one second apart with equal hashes: `best` first, then `other`.
fn pair(best: FaceSignals, other: FaceSignals, s: Strictness) -> (CleanupRow, CleanupRow) {
    let photos = [
        photo(1, Some(10), Some(0), vec![with(best)]),
        photo(2, Some(11), Some(0), vec![with(other)]),
    ];
    let rows = plan_cleanup(&photos, s);
    assert_eq!(bursts(&rows), [Some(1), Some(1)]);
    (rows[0], rows[1])
}

#[test]
fn hidden_needs_a_fault_and_a_margin() {
    let perfect = face(120.0, Some(0.30), Some(1.0), Some(1.0), 1.0);
    let good = face(120.0, Some(0.30), Some(0.0), Some(0.5), 1.0);
    let fair = face(120.0, Some(0.30), Some(0.0), Some(0.0), 1.0);
    // Not smiling: a grin's narrow eyes are "can't tell", not a blink.
    let blink = face(120.0, Some(0.05), Some(0.0), Some(1.0), 1.0);
    let worse_blink = face(120.0, Some(0.05), Some(0.0), Some(0.0), 1.0);
    let score = |f: FaceSignals| photo_score(&[f]).unwrap();
    assert!((score(perfect) - 1.0).abs() < 1e-5);
    assert!((score(good) - 0.65).abs() < 1e-5);
    assert!((score(fair) - 0.45).abs() < 1e-5);
    assert!((score(blink) - 0.25).abs() < 1e-5);

    // A blink 0.4 below the best.
    let (best, other) = pair(good, blink, Strictness::Normal);
    assert!(best.burst_best && !best.auto_hidden);
    assert!(!other.burst_best && other.auto_hidden);

    // 0.55 below, but nothing wrong with it.
    for s in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
        let (_, other) = pair(perfect, fair, s);
        assert!(!other.auto_hidden, "{s:?}");
    }

    // A blink 0.2 below: only Loose hides it.
    assert!(pair(fair, blink, Strictness::Loose).1.auto_hidden);
    assert!(!pair(fair, blink, Strictness::Normal).1.auto_hidden);
    assert!(!pair(fair, blink, Strictness::Strict).1.auto_hidden);

    // The best frame stays even when it blinks; the worse blink goes.
    let (best, other) = pair(blink, worse_blink, Strictness::Normal);
    assert!(best.burst_best && !best.auto_hidden);
    assert!(other.auto_hidden);

    // A severely blurred face is a fault too.
    let blurred = face(10.0, Some(0.30), Some(1.0), Some(0.0), 1.0);
    assert!(pair(perfect, blurred, Strictness::Normal).1.auto_hidden);
}

#[test]
fn a_lone_photo_hides_only_on_severe_blur() {
    let lone = |faces: Vec<FaceSignals>, s| {
        let p = photo(1, Some(10), Some(0), faces.into_iter().map(with).collect());
        let rows = plan_cleanup(&[p], s);
        assert_eq!(rows[0].burst_id, None);
        assert!(!rows[0].burst_best);
        rows[0].auto_hidden
    };
    let blur = |b| face(b, None, None, None, 1.0);
    assert!(lone(vec![blur(10.0)], Strictness::Normal));
    assert!(!lone(vec![blur(30.0)], Strictness::Normal));
    assert!(lone(vec![blur(30.0)], Strictness::Loose));
    assert!(!lone(vec![blur(30.0)], Strictness::Strict));
    assert!(!lone(vec![blur(120.0), blur(10.0)], Strictness::Loose));
    assert!(lone(vec![blur(5.0), blur(10.0)], Strictness::Normal));
    assert!(!lone(vec![], Strictness::Loose));
    // A blink alone does not hide a photo outside a burst.
    assert!(!lone(
        vec![face(120.0, Some(0.05), None, None, 1.0)],
        Strictness::Loose
    ));
    // A photo without a time is in no burst, so the lone rule applies.
    let p = photo(1, None, Some(0), vec![with(blur(10.0))]);
    assert!(plan_cleanup(&[p], Strictness::Normal)[0].auto_hidden);
}

#[test]
fn plan_keeps_input_order_and_ids() {
    let photos = [
        photo(5, Some(40), Some(0), vec![]),
        photo(1, Some(10), Some(0), vec![]),
        photo(9, None, Some(0), vec![]),
        photo(3, Some(11), Some(0), vec![]),
        photo(
            7,
            Some(12),
            Some(FAR_HASH),
            vec![with(face(10.0, None, None, None, 1.0))],
        ),
    ];
    let rows = plan_cleanup(&photos, Strictness::Normal);
    let ids: Vec<PhotoId> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, [5, 1, 9, 3, 7]);
    assert_eq!(bursts(&rows), [None, Some(1), None, Some(1), None]);
    assert!(row(&rows, 1).burst_best);
    assert!(row(&rows, 7).auto_hidden);
    assert!(plan_cleanup(&[], Strictness::Normal).is_empty());
}

#[test]
fn a_turned_face_with_narrow_eyes_is_not_a_fault() {
    let perfect = face(120.0, Some(0.30), Some(1.0), Some(1.0), 1.0);
    let frontal = face(120.0, Some(0.05), Some(0.0), Some(0.0), 1.0);
    let mut turned = frontal;
    turned.yaw = 0.5;
    // Control: facing the camera, the same eyes are a blink and the frame goes.
    assert!(pair(perfect, frontal, Strictness::Loose).1.auto_hidden);
    // Turned away, the eyes are "can't tell": no fault, so it stays even far below the best.
    let (best, other) = pair(perfect, turned, Strictness::Loose);
    assert!(best.burst_best);
    assert!(1.0 - other.score.unwrap() >= 0.35);
    assert!(!other.auto_hidden);
}

#[test]
fn a_grinning_face_with_narrow_eyes_is_not_a_fault() {
    let perfect = face(120.0, Some(0.30), Some(1.0), Some(1.0), 1.0);
    let grin = face(120.0, Some(0.12), Some(0.99), Some(0.0), 1.0);
    let straight = face(120.0, Some(0.12), Some(0.01), Some(0.0), 1.0);
    // Control: without a smile, the same eyes are a blink and the frame goes.
    assert!(pair(perfect, straight, Strictness::Loose).1.auto_hidden);
    // Grinning, the eyes are "can't tell": no fault, so it stays even far below the best.
    let (best, other) = pair(perfect, grin, Strictness::Loose);
    assert!(best.burst_best);
    assert!(1.0 - other.score.unwrap() >= 0.15);
    assert!(!other.auto_hidden);
}

#[test]
fn a_nan_score_ranks_lowest() {
    let broken = face(f32::NAN, None, None, None, 1.0);
    let soft = face(30.0, None, None, None, 1.0);
    let photos = [
        photo(1, Some(10), Some(0), vec![with(broken)]),
        photo(2, Some(11), Some(0), vec![with(soft)]),
    ];
    let rows = plan_cleanup(&photos, Strictness::Normal);
    assert!(rows[0].score.unwrap().is_nan());
    assert_eq!(bursts(&rows), [Some(1), Some(1)]);
    assert!(!rows[0].burst_best && rows[1].burst_best);
    // The best frame may itself be the only finite one; a NaN-only burst keeps its first frame.
    let photos = [
        photo(1, Some(10), Some(0), vec![with(broken)]),
        photo(2, Some(11), Some(0), vec![with(broken)]),
    ];
    let rows = plan_cleanup(&photos, Strictness::Normal);
    assert!(rows[0].burst_best && !rows[1].burst_best);
}

/// A face like `face(..)` but small in the photo: eyes about 18 px apart, under
/// `BLUR_MIN_EYE_PX`, so its blur reading says nothing.
fn small(blur: f32, eye_ratio: Option<f32>) -> FaceSignals {
    let mut f = face(blur, eye_ratio, None, None, 1.0);
    for p in &mut f.landmarks {
        p[0] *= 0.5;
        p[1] *= 0.5;
    }
    assert!(pf_analysis::eye_distance(&f.landmarks) < pf_core::config::BLUR_MIN_EYE_PX);
    f
}

#[test]
fn a_small_face_gives_no_blur_verdict() {
    // A sharp wide shot whose faces are small: upscaling into the crop reads as blur.
    for s in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
        let p = photo(1, Some(10), Some(0), vec![with(small(10.0, None))]);
        assert!(!plan_cleanup(&[p], s)[0].auto_hidden, "lone, {s:?}");
        let p = photo(
            1,
            Some(10),
            Some(0),
            vec![with(small(5.0, None)), with(small(10.0, None))],
        );
        assert!(
            !plan_cleanup(&[p], s)[0].auto_hidden,
            "lone, two faces, {s:?}"
        );
    }
    // A small face next to a large, severely blurred one: the small one cannot vouch either way,
    // so the photo stays.
    let p = photo(
        1,
        Some(10),
        Some(0),
        vec![
            with(face(10.0, None, None, None, 1.0)),
            with(small(10.0, None)),
        ],
    );
    assert!(!plan_cleanup(&[p], Strictness::Normal)[0].auto_hidden);

    // In a burst a small "blurred" face is no fault, whatever the margin.
    let perfect = face(120.0, Some(0.30), Some(1.0), Some(1.0), 1.0);
    let (_, other) = pair(perfect, small(10.0, Some(0.30)), Strictness::Loose);
    assert!(!other.auto_hidden);
    // Closed eyes still count on a small face.
    let (_, other) = pair(perfect, small(120.0, Some(0.05)), Strictness::Normal);
    assert!(other.auto_hidden);
}
