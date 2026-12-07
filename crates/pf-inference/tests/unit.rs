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

// ------------------------------------------------------------ Task 2: blur, eyes, extra files

use pf_inference::extras_present;
use pf_inference::landmark106::{LEFT_EYE, RIGHT_EYE, eye_ratio};
use pf_inference::laplacian_variance;

fn checkerboard(side: u32) -> RgbImage {
    RgbImage::from_fn(side, side, |x, y| {
        if (x + y) % 2 == 0 {
            Rgb([255, 255, 255])
        } else {
            Rgb([0, 0, 0])
        }
    })
}

/// 3x3 box blur with edge pixels copied through.
fn box_blur(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let mut out = img.clone();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let mut px = [0u32; 3];
            for dy in 0..3 {
                for dx in 0..3 {
                    let p = img.get_pixel(x + dx - 1, y + dy - 1).0;
                    for c in 0..3 {
                        px[c] += p[c] as u32;
                    }
                }
            }
            out.put_pixel(x, y, Rgb(px.map(|v| (v / 9) as u8)));
        }
    }
    out
}

#[test]
fn laplacian_is_zero_on_flat_and_high_on_noise() {
    let flat = RgbImage::from_pixel(112, 112, Rgb([128, 128, 128]));
    assert_eq!(laplacian_variance(&flat), 0.0);
    let board = checkerboard(112);
    let sharp = laplacian_variance(&board);
    assert!(sharp > 1000.0, "checkerboard {sharp}");
    let soft = laplacian_variance(&box_blur(&board));
    assert!(soft < sharp, "blurred {soft} vs sharp {sharp}");
}

/// `n` points evenly spaced on an axis-aligned ellipse of the given full width and height.
fn ellipse(n: usize, centre: [f32; 2], w: f32, h: f32) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            [centre[0] + w / 2.0 * t.cos(), centre[1] + h / 2.0 * t.sin()]
        })
        .collect()
}

fn synthetic_106() -> [[f32; 2]; 106] {
    let mut pts = [[60.0f32, 120.0]; 106];
    let left = ellipse(LEFT_EYE.count(), [60.0, 80.0], 30.0, 9.0);
    let right = ellipse(RIGHT_EYE.count(), [130.0, 80.0], 30.0, 3.0);
    for (i, p) in LEFT_EYE.zip(left) {
        pts[i] = p;
    }
    for (i, p) in RIGHT_EYE.zip(right) {
        pts[i] = p;
    }
    pts
}

#[test]
fn eye_ratio_is_height_over_width_of_the_narrower_eye() {
    let pts = synthetic_106();
    let r = eye_ratio(&pts);
    assert!((r - 0.10).abs() < 0.01, "ratio {r}");

    let (s, c) = 25f32.to_radians().sin_cos();
    let rotated = pts.map(|[x, y]| [x * c - y * s + 40.0, x * s + y * c - 10.0]);
    let rr = eye_ratio(&rotated);
    assert!((rr - r).abs() < 0.02, "rotated {rr} vs {r}");

    let mut shuffled = pts;
    let (l0, r0) = (*LEFT_EYE.start(), *RIGHT_EYE.start());
    shuffled.swap(l0, l0 + 3);
    shuffled.swap(l0 + 1, *LEFT_EYE.end());
    shuffled.swap(r0, r0 + 5);
    shuffled.swap(r0 + 2, *RIGHT_EYE.end());
    let rs = eye_ratio(&shuffled);
    assert!((rs - r).abs() < 1e-6, "shuffled {rs} vs {r}");
}

#[test]
fn extra_files_are_pinned() {
    use pf_core::models::{EXTRA, extra_total_bytes};
    let is_hex = |s: &str, n: usize| s.len() == n && s.chars().all(|c| c.is_ascii_hexdigit());
    for f in EXTRA {
        let sha = f
            .sha256
            .unwrap_or_else(|| panic!("{} has no sha256", f.name));
        assert!(is_hex(sha, 64), "{}: sha256 {sha}", f.name);
        assert!(f.size.is_some(), "{} has no size", f.name);
        assert!(f.url.starts_with("https://"), "{}", f.url);
        let pinned = f.url.split('/').any(|part| is_hex(part, 40));
        assert!(pinned, "{} is not pinned to a commit", f.url);
    }
    assert_eq!(extra_total_bytes(), 28_353_400);
}

#[test]
fn extras_present_checks_sizes() {
    use pf_core::models::EXTRA;
    let dir = std::env::temp_dir().join(format!("pf-inference-extras-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!extras_present(&dir));
    for f in EXTRA {
        let file = std::fs::File::create(dir.join(f.name)).unwrap();
        file.set_len(f.size.unwrap()).unwrap();
    }
    assert!(extras_present(&dir));
    let last = EXTRA[EXTRA.len() - 1];
    std::fs::File::options()
        .write(true)
        .open(dir.join(last.name))
        .unwrap()
        .set_len(last.size.unwrap() - 1)
        .unwrap();
    assert!(!extras_present(&dir));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn eye_ratio_is_nan_when_an_eye_point_is_not_finite() {
    for bad in [f32::NAN, f32::INFINITY] {
        for i in [*LEFT_EYE.start(), *RIGHT_EYE.end()] {
            let mut pts = synthetic_106();
            pts[i][1] = bad;
            let r = eye_ratio(&pts);
            assert!(r.is_nan(), "point {i} = {bad}: ratio {r}");
        }
    }
    // A bad point outside the eye ranges does not matter.
    let mut pts = synthetic_106();
    pts[0] = [f32::NAN, f32::NAN];
    assert!(eye_ratio(&pts).is_finite());
}

#[test]
fn happiness_is_a_softmax_and_never_panics() {
    use pf_inference::smile::happiness;
    let h = happiness(&[0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0]);
    let want = 2f32.exp() / (2f32.exp() + 7.0);
    assert!((h - want).abs() < 1e-6, "{h} vs {want}");
    assert!(happiness(&[]).is_nan());
    assert!(happiness(&[1.0; 4]).is_nan());
    assert!(happiness(&[1.0; 10]).is_nan());
}
