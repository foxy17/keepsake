use image::{Rgb, RgbImage};
use pf_core::fake::FakeAnalyzer;
use pf_core::traits::FaceAnalyzer;
use pf_core::types::{AnalyzeOpts, AnalyzedFace};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLACK: [u8; 3] = [0, 0, 0];

fn split(w: u32, h: u32, left: [u8; 3], right: [u8; 3]) -> RgbImage {
    RgbImage::from_fn(
        w,
        h,
        |x, _| if x < w * 2 / 3 { Rgb(left) } else { Rgb(right) },
    )
}

fn analyze_img(img: &RgbImage, opts: &AnalyzeOpts) -> Vec<AnalyzedFace> {
    FakeAnalyzer.analyze(img, opts).unwrap()
}

fn analyze(left: [u8; 3], right: [u8; 3]) -> Vec<AnalyzedFace> {
    analyze_img(&split(300, 200, left, right), &AnalyzeOpts::INDEX)
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[test]
fn solid_colour_is_one_face() {
    let f = analyze(RED, RED);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].embedding.len(), 512);
    assert_eq!(f[0].det_score, 0.99);
    assert_eq!(
        (f[0].bbox.x, f[0].bbox.y, f[0].bbox.w, f[0].bbox.h),
        (0.0, 0.0, 200.0, 200.0)
    );
}

#[test]
fn split_colours_are_two_faces() {
    let f = analyze(RED, GREEN);
    assert_eq!(f.len(), 2);
    assert_eq!(dot(&f[0].embedding, &f[1].embedding), 0.0);
    assert!(f[0].bbox.w > f[1].bbox.w);
    assert_eq!((f[1].bbox.x, f[1].bbox.w), (200.0, 100.0));
}

#[test]
fn black_has_no_face() {
    assert!(analyze(BLACK, BLACK).is_empty());
}

#[test]
fn black_left_coloured_right_is_one_face_on_the_right() {
    let f = analyze(BLACK, GREEN);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].bbox.x, 200.0);
}

#[test]
fn same_colour_same_identity() {
    assert_eq!(
        dot(
            &analyze(RED, RED)[0].embedding,
            &analyze(RED, GREEN)[0].embedding
        ),
        1.0
    );
}

#[test]
fn embedding_is_one_hot_at_r_plus_2g_plus_4b() {
    let e = &analyze([255, 255, 255], [255, 255, 255])[0].embedding;
    assert_eq!(e[7], 1.0);
    assert_eq!(e.iter().sum::<f32>(), 1.0);
    let e = &analyze(GREEN, GREEN)[0].embedding;
    assert_eq!(e[2], 1.0);
}

#[test]
fn survives_jpeg_noise() {
    let noisy = analyze([250, 6, 9], [250, 6, 9]);
    assert_eq!(
        dot(&noisy[0].embedding, &analyze(RED, RED)[0].embedding),
        1.0
    );

    // A real JPEG round trip of a split image keeps both identities.
    let img = split(300, 200, RED, GREEN);
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Jpeg).unwrap();
    let decoded = image::load_from_memory(buf.get_ref()).unwrap().to_rgb8();
    let a = analyze_img(&decoded, &AnalyzeOpts::INDEX);
    let b = analyze(RED, GREEN);
    assert_eq!(a.len(), 2);
    assert_eq!(dot(&a[0].embedding, &b[0].embedding), 1.0);
    assert_eq!(dot(&a[1].embedding, &b[1].embedding), 1.0);
}

#[test]
fn min_face_px_drops_small_faces() {
    let img = split(60, 40, RED, GREEN);
    let mut opts = AnalyzeOpts::INDEX;
    opts.min_face_px = 40;
    let f = analyze_img(&img, &opts);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].bbox.x, 0.0);
    // With no minimum both faces are kept.
    assert_eq!(analyze_img(&img, &AnalyzeOpts::SELFIE).len(), 2);
}

#[test]
fn write_color_png_round_trips_through_the_fake() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.png");
    pf_core::testing::write_color_png(&p, 300, 200, RED, GREEN);
    let img = image::open(&p).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (300, 200));
    assert_eq!(img.get_pixel(0, 0).0, RED);
    assert_eq!(img.get_pixel(299, 0).0, GREEN);
    assert_eq!(analyze_img(&img, &AnalyzeOpts::INDEX).len(), 2);
}

#[test]
fn assets_dir_is_absolute() {
    assert!(pf_core::testing::assets_dir().is_absolute());
}

#[test]
fn fake_faces_carry_landmarks_and_defaults() {
    for f in analyze(RED, GREEN) {
        let b = f.bbox;
        for [x, y] in f.landmarks {
            assert!(x > b.x && x < b.x + b.w, "{x} outside {b:?}");
            assert!(y > b.y && y < b.y + b.h, "{y} outside {b:?}");
        }
        assert!(f.landmarks[0][0] < f.landmarks[1][0], "{:?}", f.landmarks);
        assert_eq!(f.norm, 20.0);
        assert_eq!(f.blur, 100.0);
    }
}

#[test]
fn markers_set_the_signals() {
    use pf_core::fake::FakeGrader;
    use pf_core::traits::FaceGrader;

    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("sig.png");
    pf_core::testing::write_signal_png(&p, 300, 200, RED, GREEN, Some([30, 0, 255]), None);
    let img = image::open(&p).unwrap().to_rgb8();
    let faces = analyze_img(&img, &AnalyzeOpts::INDEX);
    assert_eq!(faces.len(), 2, "the marker does not change the faces");
    assert_eq!(faces[0].blur, 30.0);
    assert_eq!(faces[1].blur, 100.0);
    assert_eq!(
        dot(&faces[0].embedding, &analyze(RED, GREEN)[0].embedding),
        1.0
    );

    let boxes: Vec<_> = faces.iter().map(|f| (f.bbox, f.landmarks)).collect();
    let extras = FakeGrader.grade(&img, &boxes).unwrap();
    assert_eq!(extras.len(), 2);
    assert_eq!(extras[0].eye_ratio, Some(0.0));
    assert_eq!(extras[0].smile, Some(1.0));
    let q = extras[0].quality.unwrap();
    assert!((q - 0.118).abs() < 0.001, "{q}");
    assert_eq!(extras[1].eye_ratio, Some(0.30));
    assert_eq!(extras[1].smile, Some(0.5));
    assert_eq!(extras[1].quality, Some(0.8));
}
