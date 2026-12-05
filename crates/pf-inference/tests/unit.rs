//! Model-free tests: alignment math, SCRFD decoding, NMS, letterboxing, model presence.

use image::{Rgb, RgbImage};
use pf_core::api::DetectorModel;
use pf_core::types::{BBox, DetectedFace};
use pf_inference::scrfd::{Letterbox, decode_anchor, nms};
use pf_inference::{align_face, estimate_similarity, models_present};

const TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

fn apply(m: &[[f32; 3]; 2], p: [f32; 2]) -> [f32; 2] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2],
    ]
}

#[test]
fn similarity_of_template_to_itself_is_identity() {
    let m = estimate_similarity(&TEMPLATE, &TEMPLATE);
    let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    for r in 0..2 {
        for c in 0..3 {
            assert!(
                (m[r][c] - id[r][c]).abs() < 1e-4,
                "m = {m:?}, expected identity"
            );
        }
    }
}

#[test]
fn similarity_recovers_scale_rotation_translation() {
    let (s, t) = (2.0f32, 30f32.to_radians());
    let src: [[f32; 2]; 5] = TEMPLATE.map(|[x, y]| {
        [
            s * (x * t.cos() - y * t.sin()) + 100.0,
            s * (x * t.sin() + y * t.cos()) + 50.0,
        ]
    });
    let m = estimate_similarity(&src, &TEMPLATE);
    for (p, want) in src.iter().zip(TEMPLATE.iter()) {
        let got = apply(&m, *p);
        assert!(
            (got[0] - want[0]).abs() < 1e-2 && (got[1] - want[1]).abs() < 1e-2,
            "mapped {p:?} to {got:?}, expected {want:?}"
        );
    }
}

#[test]
fn align_face_outputs_112_and_moves_eye_to_template() {
    // The face in the source sits at twice the template size, shifted by (100, 80).
    let landmarks: [[f32; 2]; 5] = TEMPLATE.map(|[x, y]| [2.0 * x + 100.0, 2.0 * y + 80.0]);
    let mut img = RgbImage::new(400, 400);
    let (ex, ey) = (
        landmarks[0][0].round() as i32,
        landmarks[0][1].round() as i32,
    );
    for y in ey - 4..=ey + 4 {
        for x in ex - 4..=ex + 4 {
            img.put_pixel(x as u32, y as u32, Rgb([255, 255, 255]));
        }
    }
    let aligned = align_face(&img, &landmarks);
    assert_eq!(aligned.dimensions(), (112, 112));
    let px = aligned.get_pixel(38, 52);
    assert!(px.0.iter().all(|&v| v > 200), "pixel (38,52) = {px:?}");
    // Far from the dot the crop stays black.
    assert_eq!(aligned.get_pixel(90, 20).0, [0, 0, 0]);
}

#[test]
fn scrfd_decode_box_and_landmarks() {
    let kps = [1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let (bbox, lms) = decode_anchor([64.0, 64.0], 8.0, [1.0, 2.0, 3.0, 4.0], kps);
    assert_eq!(bbox, [56.0, 48.0, 88.0, 96.0]);
    assert_eq!(lms[0], [72.0, 56.0]);
    assert_eq!(lms[1], [64.0, 64.0]);
}

fn face(x: f32, y: f32, w: f32, h: f32, score: f32) -> DetectedFace {
    DetectedFace {
        bbox: BBox { x, y, w, h },
        score,
        landmarks: [[0.0; 2]; 5],
    }
}

#[test]
fn nms_drops_overlapping_lower_score() {
    // IoU 0.6: equal 10x10 boxes overlapping by 7.5 px horizontally (75 / 125).
    let kept = nms(
        vec![
            face(2.5, 0.0, 10.0, 10.0, 0.7),
            face(0.0, 0.0, 10.0, 10.0, 0.9),
        ],
        0.4,
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].score, 0.9);

    // IoU 0.2: overlap 10/3 px (33.3 / 166.7).
    let kept = nms(
        vec![
            face(0.0, 0.0, 10.0, 10.0, 0.9),
            face(20.0 / 3.0, 0.0, 10.0, 10.0, 0.7),
        ],
        0.4,
    );
    assert_eq!(kept.len(), 2);
}

#[test]
fn letterbox_maps_coordinates_back() {
    let lb = Letterbox::new(4000, 3000, 1920);
    assert!((lb.scale - 0.48).abs() < 1e-6, "scale {}", lb.scale);
    assert_eq!((lb.resized_w, lb.resized_h), (1920, 1440));
    assert_eq!((lb.tensor_w, lb.tensor_h), (1920, 1440));
    let p = lb.to_image([480.0, 480.0]);
    assert!(
        (p[0] - 1000.0).abs() < 1e-3 && (p[1] - 1000.0).abs() < 1e-3,
        "{p:?}"
    );
}

#[test]
fn letterbox_pads_to_multiple_of_32() {
    let lb = Letterbox::new(1000, 700, 640);
    assert_eq!((lb.resized_w, lb.resized_h), (640, 448));
    assert_eq!((lb.tensor_w, lb.tensor_h), (640, 448));
    let lb = Letterbox::new(1000, 710, 640);
    assert_eq!((lb.resized_w, lb.resized_h), (640, 454));
    assert_eq!((lb.tensor_w, lb.tensor_h), (640, 480));
    // Never upscale.
    let lb = Letterbox::new(112, 112, 640);
    assert_eq!(lb.scale, 1.0);
    assert_eq!((lb.resized_w, lb.resized_h), (112, 112));
    assert_eq!((lb.tensor_w, lb.tensor_h), (128, 128));
}

#[test]
fn models_present_false_for_empty_dir() {
    let dir = std::env::temp_dir().join(format!("pf-inference-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!models_present(&dir, DetectorModel::Scrfd10g));
    assert!(!models_present(&dir, DetectorModel::Scrfd2_5g));
    std::fs::remove_dir_all(&dir).unwrap();
}

fn vi(field: u64, v: u64) -> Vec<u8> {
    let mut out = vec![(field << 3) as u8];
    let mut v = v;
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
    out
}

fn ld(field: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = vi(field, payload.len() as u64);
    out[0] |= 2;
    out.extend_from_slice(payload);
    out
}

#[test]
fn strip_declared_shapes_drops_value_info_and_output_shapes() {
    // TypeProto { tensor_type { elem_type: FLOAT, shape { dim { dim_value: 512 } } } }
    let shape = ld(2, &ld(1, &vi(1, 512)));
    let typ = ld(1, &[vi(1, 1), shape].concat());
    let node = ld(1, b"input.1"); // NodeProto { input: "input.1" }
    let graph = [
        ld(1, &node),
        ld(12, &[ld(1, b"out"), ld(2, &typ)].concat()),
        ld(13, &[ld(1, b"mid"), ld(2, &typ)].concat()),
    ]
    .concat();
    let model = [vi(1, 8), ld(7, &graph)].concat();

    let bare_typ = ld(1, &vi(1, 1));
    let want_graph = [
        ld(1, &node),
        ld(12, &[ld(1, b"out"), ld(2, &bare_typ)].concat()),
    ]
    .concat();
    let want = [vi(1, 8), ld(7, &want_graph)].concat();
    assert_eq!(
        pf_inference::runtime::strip_declared_shapes(&model),
        Some(want)
    );
    assert_eq!(
        pf_inference::runtime::strip_declared_shapes(&[0x3a, 0x05]),
        None
    );
}

#[test]
fn pyramid_adds_coarser_passes_until_large_faces_fit() {
    use pf_inference::scrfd::pyramid_edges;
    // Index: 1920, then 1/3 steps until a frame-filling face is under SCRFD's size limit.
    assert_eq!(pyramid_edges(6000, 4000, 1920), vec![1920, 640, 214]);
    // Selfie at 640: a face filling the frame needs the 214 pass too.
    assert_eq!(pyramid_edges(4000, 3000, 640), vec![640, 214]);
    // The pyramid starts at the effective (never upscaled) long edge.
    assert_eq!(pyramid_edges(1280, 886, 1920), vec![1280, 427, 143]);
    assert_eq!(pyramid_edges(448, 448, 640), vec![448, 150]);
    // Small images need one pass.
    assert_eq!(pyramid_edges(250, 250, 640), vec![250]);
    assert_eq!(pyramid_edges(112, 112, 640), vec![112]);
}
