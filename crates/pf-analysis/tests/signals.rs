//! Per-face and per-photo signals: hash, pose, size, eyes and scores.

use image::{Rgb, RgbImage};
use pf_analysis::{
    dhash, eye_distance, eye_state, face_score, hamming, iou, is_main, photo_score, pose, rel_sizes,
};
use pf_core::api::EyeState;
use pf_core::config::{
    BG_FACE_RATIO_MAX, BLUR_SHARP_AT, SCORE_BLINK_PENALTY, SCORE_WEIGHTS, SMILE_SQUINT_ABOVE,
};
use pf_core::types::{BBox, FaceExtras, FaceSignals};

/// InsightFace `arcface_dst` on a 112x112 crop: left eye, right eye, nose tip, mouth corners.
const TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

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

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

/// An image whose grey level at each pixel is `f(u, v)`, with `u`, `v` in 0..=1.
fn grey(w: u32, h: u32, f: impl Fn(f32, f32) -> f32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let u = x as f32 / (w - 1) as f32;
        let v = y as f32 / (h - 1) as f32;
        let g = f(u, v).round().clamp(0.0, 255.0) as u8;
        Rgb([g, g, g])
    })
}

fn bright_left(w: u32, h: u32) -> RgbImage {
    grey(w, h, |u, _| 255.0 * (1.0 - u))
}

fn scene(w: u32, h: u32) -> RgbImage {
    grey(w, h, |u, v| {
        128.0 + 60.0 * (7.0 * u + 3.0 * v).sin() + 50.0 * (5.0 * v - 2.0 * u).cos()
    })
}

#[test]
fn dhash_is_stable_and_separates_scenes() {
    let gradient = bright_left(90, 80);
    assert_eq!(dhash(&gradient), u64::MAX);
    let mirror = image::imageops::flip_horizontal(&gradient);
    assert_eq!(dhash(&mirror), 0);
    assert!(hamming(dhash(&gradient), dhash(&bright_left(92, 82))) <= 2);

    let a = dhash(&scene(120, 90));
    let b = dhash(&scene(122, 92));
    assert!(hamming(a, b) <= 2, "distance {}", hamming(a, b));
    assert!(hamming(a, dhash(&gradient)) > 14);

    assert_eq!(hamming(0, u64::MAX), 64);
    assert_eq!(hamming(0b1011, 0b0001), 2);
    // A flat image has no brighter neighbours, whatever its size.
    assert_eq!(dhash(&RgbImage::from_pixel(101, 77, Rgb([90, 120, 30]))), 0);
}

#[test]
fn pose_of_the_template_is_frontal() {
    let p = pose(&TEMPLATE);
    assert!(p.roll.abs() < 0.5, "{p:?}");
    assert!(p.yaw.abs() < 0.02, "{p:?}");
    assert!(p.pitch > 0.47 && p.pitch < 0.52, "{p:?}");

    let d = eye_distance(&TEMPLATE);
    assert!(close(d, 35.24, 0.01), "{d}");

    let (s, c) = 20f32.to_radians().sin_cos();
    let turned = TEMPLATE.map(|[x, y]| {
        let (dx, dy) = (x - 56.0, y - 56.0);
        [56.0 + c * dx - s * dy, 56.0 + s * dx + c * dy]
    });
    let q = pose(&turned);
    assert!(close(q.roll, 20.0, 0.5), "{q:?}");
    assert!(close(q.yaw, p.yaw, 1e-3), "{q:?} vs {p:?}");
    assert!(close(q.pitch, p.pitch, 1e-3), "{q:?} vs {p:?}");

    let mut aside = TEMPLATE;
    aside[2][0] += d / 4.0;
    let r = pose(&aside);
    assert!(close(r.yaw, 0.25, 0.02), "{r:?}");
    assert!(close(r.pitch, p.pitch, 5e-3), "{r:?}");
}

#[test]
fn rel_sizes_and_main() {
    let boxes = [
        BBox {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        },
        BBox {
            x: 20.0,
            y: 0.0,
            w: 8.0,
            h: 5.0,
        },
        BBox {
            x: 40.0,
            y: 0.0,
            w: 6.0,
            h: 5.0,
        },
    ];
    let sizes = rel_sizes(&boxes);
    assert_eq!(sizes.len(), 3);
    for (got, want) in sizes.iter().zip([1.0, 0.4, 0.3]) {
        assert!(close(*got, want, 1e-6), "{sizes:?}");
    }
    let main: Vec<bool> = sizes.iter().map(|&r| is_main(r, 0.33)).collect();
    assert_eq!(main, [true, true, false]);

    let single = rel_sizes(&boxes[2..]);
    assert_eq!(single, [1.0]);
    assert!(is_main(single[0], BG_FACE_RATIO_MAX));
    assert!(rel_sizes(&[]).is_empty());
}

#[test]
fn iou_of_boxes() {
    let a = BBox {
        x: 0.0,
        y: 0.0,
        w: 2.0,
        h: 2.0,
    };
    let half = BBox {
        x: 1.0,
        y: 0.0,
        w: 2.0,
        h: 2.0,
    };
    let apart = BBox {
        x: 5.0,
        y: 5.0,
        w: 1.0,
        h: 1.0,
    };
    assert!(close(iou(&a, &a), 1.0, 1e-6));
    assert!(close(iou(&a, &half), 1.0 / 3.0, 1e-6));
    assert!(close(iou(&half, &a), 1.0 / 3.0, 1e-6));
    assert_eq!(iou(&a, &apart), 0.0);
    let empty = BBox::default();
    assert_eq!(iou(&empty, &empty), 0.0);
}

#[test]
fn eyes_cannot_be_closed_when_turned_or_looking_down() {
    let (yaw, pitch) = (0.0, 0.49);
    assert_eq!(eye_state(Some(0.05), None, 0.5, pitch), EyeState::Unknown);
    assert_eq!(eye_state(Some(0.05), None, -0.5, pitch), EyeState::Unknown);
    assert_eq!(eye_state(Some(0.05), None, yaw, 0.8), EyeState::Unknown);
    assert_eq!(eye_state(Some(0.05), None, yaw, 0.2), EyeState::Unknown);
    assert_eq!(eye_state(Some(0.05), None, yaw, pitch), EyeState::Closed);
    assert_eq!(eye_state(Some(0.18), None, yaw, pitch), EyeState::Unknown);
    assert_eq!(eye_state(Some(0.30), None, yaw, pitch), EyeState::Open);
    assert_eq!(eye_state(Some(0.22), None, yaw, pitch), EyeState::Open);
    assert_eq!(eye_state(None, None, yaw, pitch), EyeState::Unknown);
}

#[test]
fn face_score_falls_back_without_the_extra_models() {
    let bare = face(60.0, None, None, None, 1.0);
    assert!(close(face_score(&bare), 60.0 / BLUR_SHARP_AT, 1e-6));
    assert!(close(
        face_score(&face(300.0, None, None, None, 1.0)),
        1.0,
        1e-6
    ));
    // Eyes between the thresholds are "can't tell" and leave the score alone.
    assert!(close(
        face_score(&face(60.0, Some(0.18), None, None, 1.0)),
        0.5,
        1e-6
    ));

    let perfect = face(BLUR_SHARP_AT, Some(0.30), Some(1.0), Some(1.0), 1.0);
    assert!(
        close(face_score(&perfect), 1.0, 1e-6),
        "{}",
        face_score(&perfect)
    );
    let over = face(BLUR_SHARP_AT, Some(0.30), Some(1.0), Some(1.7), 1.0);
    assert!(close(face_score(&over), 1.0, 1e-6));

    let open = face(90.0, Some(0.30), Some(0.4), Some(0.7), 1.0);
    let shut = face(90.0, Some(0.05), Some(0.4), Some(0.7), 1.0);
    let drop = face_score(&open) - face_score(&shut);
    assert!(close(drop, SCORE_WEIGHTS[1], 1e-5), "{drop}");
}

#[test]
fn one_blink_sinks_a_group_photo() {
    let open = face(100.0, Some(0.30), Some(0.5), Some(0.8), 1.0);
    let mut group = vec![open; 5];
    let all_open = photo_score(&group).unwrap();
    assert!(close(all_open, face_score(&open), 1e-6));
    group[3].extras.eye_ratio = Some(0.05);
    let one_shut = photo_score(&group).unwrap();
    assert!(
        one_shut <= all_open - SCORE_BLINK_PENALTY + 1e-6,
        "{one_shut} vs {all_open}"
    );
    assert_eq!(photo_score(&[]), None);
}

#[test]
fn small_faces_weigh_less() {
    let sharp = face(120.0, None, None, None, 1.0);
    let base = photo_score(&[sharp]).unwrap();
    let soft = |rel_size| face(30.0, None, None, None, rel_size);
    let small = base - photo_score(&[sharp, soft(0.36)]).unwrap();
    let large = base - photo_score(&[sharp, soft(1.0)]).unwrap();
    assert!(small > 0.0 && small < large, "{small} vs {large}");
    // Weights are sqrt(rel_size): 0.6 against 1.0.
    assert!(close(small, 0.75 * 0.6 / 1.6, 1e-5), "{small}");
    assert!(close(large, 0.75 / 2.0, 1e-5), "{large}");
}

#[test]
fn a_nan_pose_is_never_closed() {
    assert_eq!(
        eye_state(Some(0.05), None, f32::NAN, 0.49),
        EyeState::Unknown
    );
    assert_eq!(
        eye_state(Some(0.05), None, 0.0, f32::NAN),
        EyeState::Unknown
    );
    assert_eq!(
        eye_state(Some(0.30), None, f32::NAN, 0.49),
        EyeState::Unknown
    );
}

/// Facing the camera.
const FRONT: (f32, f32) = (0.0, 0.49);

#[test]
fn a_big_smile_is_not_a_blink() {
    let (yaw, pitch) = FRONT;
    assert_eq!(
        eye_state(Some(0.12), Some(0.99), yaw, pitch),
        EyeState::Unknown
    );
    // A smiling face can still have open eyes.
    assert_eq!(
        eye_state(Some(0.30), Some(0.99), yaw, pitch),
        EyeState::Open
    );
}

#[test]
fn a_low_smile_closed_stays_closed() {
    let (yaw, pitch) = FRONT;
    assert_eq!(
        eye_state(Some(0.12), Some(0.01), yaw, pitch),
        EyeState::Closed
    );
}

#[test]
fn a_smile_at_the_threshold_is_not_a_blink() {
    let (yaw, pitch) = FRONT;
    assert_eq!(
        eye_state(Some(0.12), Some(SMILE_SQUINT_ABOVE), yaw, pitch),
        EyeState::Unknown
    );
}

#[test]
fn no_smile_reading_keeps_the_old_rule() {
    let (yaw, pitch) = FRONT;
    assert_eq!(eye_state(Some(0.12), None, yaw, pitch), EyeState::Closed);
    assert_eq!(
        eye_state(Some(0.12), Some(f32::NAN), yaw, pitch),
        EyeState::Closed
    );
}
