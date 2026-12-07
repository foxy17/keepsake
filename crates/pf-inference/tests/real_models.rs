//! Tests against the real ONNX models and sample photos (`cargo xtask fetch-assets`).

use std::sync::OnceLock;

use pf_core::api::DetectorModel;
use pf_core::testing::assets_dir;
use pf_core::traits::FaceAnalyzer;
use pf_core::types::{AnalyzeOpts, AnalyzedFace};
use pf_inference::{EngineConfig, FaceEngine, Provider, ensure_models};

fn config(detector: DetectorModel, dml: bool) -> EngineConfig {
    EngineConfig {
        models_dir: assets_dir().join("models"),
        detector,
        use_directml: dml,
        intra_threads: 8,
    }
}

/// One engine per provider, shared by every test in this binary (loading glintr100 is slow).
fn engine(dml: bool) -> &'static FaceEngine {
    static DML: OnceLock<FaceEngine> = OnceLock::new();
    static CPU: OnceLock<FaceEngine> = OnceLock::new();
    let cell = if dml { &DML } else { &CPU };
    cell.get_or_init(|| FaceEngine::load(&config(DetectorModel::Scrfd10g, dml)).unwrap())
}

fn load(rel: &str) -> image::RgbImage {
    let path = assets_dir().join(rel);
    image::open(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .to_rgb8()
}

fn analyze_with(engine: &FaceEngine, rel: &str, opts: AnalyzeOpts) -> Vec<AnalyzedFace> {
    engine.analyze(&load(rel), &opts).unwrap()
}

fn analyze(rel: &str, opts: AnalyzeOpts) -> Vec<AnalyzedFace> {
    analyze_with(engine(false), rel, opts)
}

fn cos(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Embedding of the largest face in an LFW image.
fn lfw(engine: &FaceEngine, person: &str, n: u32) -> Vec<f32> {
    let rel = format!("lfw/lfw/{person}/{person}_{n:04}.jpg");
    let faces = analyze_with(engine, &rel, AnalyzeOpts::SELFIE);
    assert!(!faces.is_empty(), "no face in {rel}");
    faces[0].embedding.clone()
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn t1_group_photo_has_six_faces() {
    assert_eq!(analyze("samples/t1.jpg", AnalyzeOpts::SELFIE).len(), 6);
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn t1_at_index_resolution_has_six_faces() {
    let opts = AnalyzeOpts {
        detect_long_edge: 1920,
        min_face_px: 0,
        det_threshold: 0.5,
    };
    assert_eq!(analyze("samples/t1.jpg", opts).len(), 6);
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn tom_hanks_has_one_face() {
    assert_eq!(
        analyze("samples/Tom_Hanks_54745.png", AnalyzeOpts::SELFIE).len(),
        1
    );
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn embeddings_are_unit_512() {
    let faces = analyze("samples/t1.jpg", AnalyzeOpts::SELFIE);
    assert!(!faces.is_empty());
    for f in &faces {
        assert_eq!(f.embedding.len(), 512);
        let norm = f.embedding.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-3, "norm {norm}");
    }
    // Descending bbox area.
    for w in faces.windows(2) {
        assert!(w[0].bbox.w * w[0].bbox.h >= w[1].bbox.w * w[1].bbox.h);
    }
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn same_person_scores_high_different_low() {
    let e = engine(false);
    let bush1 = lfw(e, "George_W_Bush", 1);
    let bush2 = lfw(e, "George_W_Bush", 2);
    let powell1 = lfw(e, "Colin_Powell", 1);
    let (same, diff) = (cos(&bush1, &bush2), cos(&bush1, &powell1));
    eprintln!("bush1-bush2 {same:.4}, bush1-powell1 {diff:.4}");
    assert!(same > 0.50, "same person {same}");
    assert!(diff < 0.25, "different people {diff}");
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn six_people_in_t1_are_mutually_distinct() {
    let faces = analyze("samples/t1.jpg", AnalyzeOpts::SELFIE);
    assert_eq!(faces.len(), 6);
    for i in 0..faces.len() {
        for j in i + 1..faces.len() {
            let c = cos(&faces[i].embedding, &faces[j].embedding);
            assert!(c < 0.30, "faces {i} and {j}: cos {c}");
        }
    }
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn scrfd_2_5g_also_finds_six_in_t1() {
    let e = FaceEngine::load(&config(DetectorModel::Scrfd2_5g, false)).unwrap();
    assert_eq!(
        analyze_with(&e, "samples/t1.jpg", AnalyzeOpts::SELFIE).len(),
        6
    );
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn min_face_px_filters() {
    let opts = AnalyzeOpts {
        min_face_px: 10_000,
        ..AnalyzeOpts::SELFIE
    };
    assert_eq!(analyze("samples/t1.jpg", opts).len(), 0);
}

#[cfg(windows)]
#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn directml_matches_cpu() {
    let (d, c) = (engine(true), engine(false));
    eprintln!("engine(true) provider: {:?}", d.provider());
    if d.provider() != Provider::DirectMl {
        eprintln!("DirectML unavailable; skipped");
        return;
    }
    let (bd, bc) = (lfw(d, "George_W_Bush", 1), lfw(c, "George_W_Bush", 1));
    let sim = cos(&bd, &bc);
    eprintln!("bush1 DirectML vs CPU cos {sim:.5}");
    assert!(sim > 0.99, "cos {sim}");
    let t1 = load("samples/t1.jpg");
    assert_eq!(
        d.analyze(&t1, &AnalyzeOpts::SELFIE).unwrap().len(),
        c.analyze(&t1, &AnalyzeOpts::SELFIE).unwrap().len()
    );
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn ensure_models_is_noop_when_present() {
    let dir = assets_dir().join("models");
    for detector in [DetectorModel::Scrfd10g, DetectorModel::Scrfd2_5g] {
        let mut calls = 0;
        ensure_models(&dir, detector, &mut |name, done, total| {
            calls += 1;
            eprintln!("unexpected progress: {name} {done} {total:?}");
        })
        .unwrap();
        assert_eq!(calls, 0);
        assert!(pf_inference::models_present(&dir, detector));
    }
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn analyze_timed_reports_faces() {
    let (faces, timing) = engine(false)
        .analyze_timed(&load("samples/t1.jpg"), &AnalyzeOpts::SELFIE)
        .unwrap();
    assert_eq!(timing.faces, faces.len());
    assert!(timing.detect_ms > 0.0 && timing.embed_ms > 0.0);
}

fn iou(a: &pf_core::types::BBox, b: &pf_core::types::BBox) -> f32 {
    let ix = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let iy = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if ix <= 0.0 || iy <= 0.0 {
        return 0.0;
    }
    ix * iy / (a.w * a.h + b.w * b.h - ix * iy)
}

/// `rel` upscaled by `factor` (CatmullRom), then centre-cropped to at most `crop` px square.
fn upscaled(rel: &str, factor: u32, crop: u32) -> image::RgbImage {
    let img = load(rel);
    let (w, h) = (img.width() * factor, img.height() * factor);
    let big = image::imageops::resize(&img, w, h, image::imageops::FilterType::CatmullRom);
    let (cw, ch) = (w.min(crop), h.min(crop));
    image::imageops::crop_imm(&big, (w - cw) / 2, (h - ch) / 2, cw, ch).to_image()
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn face_over_1000px_in_index_photo_is_found() {
    let rel = "lfw/lfw/George_W_Bush/George_W_Bush_0001.jpg";
    // 250 px x12 = 3000 px, centre-cropped to 2000x2000: the face is ~1080 px wide.
    let img = upscaled(rel, 12, 2000);
    let (faces, timing) = engine(false)
        .analyze_timed(&img, &AnalyzeOpts::INDEX)
        .unwrap();
    eprintln!(
        "big Bush: {:?} {timing:?}",
        faces.iter().map(|f| f.bbox).collect::<Vec<_>>()
    );
    assert_eq!(faces.len(), 1);
    assert!(faces[0].bbox.w > 1000.0, "bbox {:?}", faces[0].bbox);
    let native = lfw(engine(false), "George_W_Bush", 1);
    let sim = cos(&faces[0].embedding, &native);
    eprintln!("big Bush vs native cos {sim:.4}");
    assert!(sim > 0.9, "cos {sim}");
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn frame_filling_selfie_has_one_face() {
    // Tom Hanks x4: 448x448, the face fills the frame (~330 px at SELFIE's 640).
    let img = upscaled("samples/Tom_Hanks_54745.png", 4, 448);
    assert_eq!(
        engine(false)
            .analyze(&img, &AnalyzeOpts::SELFIE)
            .unwrap()
            .len(),
        1
    );
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn t1_multiscale_merge_has_no_duplicates() {
    for opts in [AnalyzeOpts::SELFIE, AnalyzeOpts::INDEX] {
        let faces = analyze("samples/t1.jpg", opts);
        assert_eq!(faces.len(), 6, "{opts:?}");
        for i in 0..faces.len() {
            for j in i + 1..faces.len() {
                let o = iou(&faces[i].bbox, &faces[j].bbox);
                assert!(o < 0.1, "faces {i} and {j} overlap: IoU {o}");
            }
        }
    }
}

#[cfg(windows)]
#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn directml_run_error_falls_back_to_cpu_and_retries() {
    let e = FaceEngine::load(&config(DetectorModel::Scrfd10g, true)).unwrap();
    if e.provider() != Provider::DirectMl {
        eprintln!("DirectML unavailable; skipped");
        return;
    }
    e.fail_next_run_for_tests();
    let faces = e
        .analyze(&load("samples/t1.jpg"), &AnalyzeOpts::SELFIE)
        .unwrap();
    assert_eq!(faces.len(), 6);
    assert_eq!(e.provider(), Provider::Cpu);
    // Later calls stay on CPU and keep working.
    assert_eq!(
        e.analyze(&load("samples/t1.jpg"), &AnalyzeOpts::SELFIE)
            .unwrap()
            .len(),
        6
    );
}

// ------------------------------------------------------------ Task 2: signals and extra models

use pf_core::config::EYE_OPEN_ABOVE;
use pf_core::models::{GLINTR100, LANDMARK_2D106};
use pf_core::traits::{FaceEmbedder, FaceGrader};
use pf_core::types::{BBox, FaceExtras};
use pf_inference::landmark106::{CropTransform, LEFT_EYE, Landmark106, RIGHT_EYE, eye_ratio};
use pf_inference::{ArcFaceEmbedder, Grader, align_face, ensure_extras, laplacian_variance};

fn models_dir() -> std::path::PathBuf {
    assets_dir().join("models")
}

/// One grader shared by every test in this binary.
fn grader() -> &'static Grader {
    static G: OnceLock<Grader> = OnceLock::new();
    G.get_or_init(|| Grader::load(&models_dir(), 4).unwrap())
}

fn landmark106() -> &'static Landmark106 {
    static L: OnceLock<Landmark106> = OnceLock::new();
    L.get_or_init(|| Landmark106::new(&models_dir().join(LANDMARK_2D106.name), 4).unwrap())
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn inside(b: &BBox, p: [f32; 2]) -> bool {
    p[0] >= b.x && p[0] <= b.x + b.w && p[1] >= b.y && p[1] <= b.y + b.h
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn engine_reports_landmarks_norm_and_blur() {
    let img = load("samples/t1.jpg");
    let faces = engine(false).analyze(&img, &AnalyzeOpts::SELFIE).unwrap();
    assert_eq!(faces.len(), 6);
    let embedder =
        ArcFaceEmbedder::new(&models_dir().join(GLINTR100.name), Provider::Cpu, 8).unwrap();
    let crops: Vec<_> = faces
        .iter()
        .map(|f| align_face(&img, &f.landmarks))
        .collect();
    let plain = embedder.embed(&crops).unwrap();
    let with_norms = embedder.embed_with_norms(&crops).unwrap();
    for (i, f) in faces.iter().enumerate() {
        for p in f.landmarks {
            assert!(
                inside(&f.bbox, p),
                "face {i}: landmark {p:?} outside {:?}",
                f.bbox
            );
        }
        eprintln!("face {i}: norm {:.2}, blur {:.1}", f.norm, f.blur);
        assert!(f.norm > 1.0, "face {i}: norm {}", f.norm);
        assert!(f.blur > 0.0, "face {i}: blur {}", f.blur);
        assert_eq!(f.blur, laplacian_variance(&crops[i]));
        let c = cos(&f.embedding, &plain[i]);
        assert!(c > 0.9999, "face {i}: engine vs embed cos {c}");
        assert_eq!(with_norms[i].0, plain[i]);
        let (n, want) = (with_norms[i].1, f.norm);
        assert!(
            (n - want).abs() <= 1e-3 * want,
            "face {i}: norm {n} vs {want}"
        );
    }
}

/// Centroid of `range` of the 106 points, in image pixels.
fn eye_centroid(
    points: &[[f32; 2]; 106],
    range: std::ops::RangeInclusive<usize>,
    bbox: &BBox,
) -> [f32; 2] {
    let n = range.clone().count() as f32;
    let (sx, sy) = range.fold((0.0, 0.0), |(x, y), i| (x + points[i][0], y + points[i][1]));
    CropTransform::for_box(bbox).to_image([sx / n, sy / n])
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn the_eye_ranges_are_the_eyes() {
    let img = load("samples/t1.jpg");
    let faces = engine(false).analyze(&img, &AnalyzeOpts::SELFIE).unwrap();
    let mut checked = 0;
    for (i, f) in faces.iter().enumerate() {
        if f.bbox.w.min(f.bbox.h) < 64.0 {
            continue;
        }
        let points = landmark106().points(&img, &f.bbox).unwrap();
        let l = eye_centroid(&points, LEFT_EYE, &f.bbox);
        let r = eye_centroid(&points, RIGHT_EYE, &f.bbox);
        let (e0, e1) = (f.landmarks[0], f.landmarks[1]);
        let tol = 0.25 * dist(e0, e1);
        eprintln!(
            "face {i}: LEFT_EYE {l:?} RIGHT_EYE {r:?}, SCRFD eyes {e0:?} {e1:?}, tol {tol:.1}, \
             eye_ratio {:.3}",
            eye_ratio(&points)
        );
        let matched = (dist(l, e0) <= tol && dist(r, e1) <= tol)
            || (dist(l, e1) <= tol && dist(r, e0) <= tol);
        assert!(matched, "face {i}: eye ranges are not on the SCRFD eyes");
        checked += 1;
    }
    assert!(checked > 0, "no face of t1 is at least 64 px");
}

/// Debug helper: for each face of t1, the 106-point indices near each SCRFD eye.
#[test]
#[ignore = "debug helper: prints the 2d106det points near the eyes"]
fn print_106_points_near_the_eyes() {
    let img = load("samples/t1.jpg");
    let faces = engine(false).analyze(&img, &AnalyzeOpts::SELFIE).unwrap();
    for (i, f) in faces.iter().enumerate() {
        let points = landmark106().points(&img, &f.bbox).unwrap();
        let t = CropTransform::for_box(&f.bbox);
        let (e0, e1) = (f.landmarks[0], f.landmarks[1]);
        let tol = 0.3 * dist(e0, e1);
        let near = |e: [f32; 2]| -> Vec<usize> {
            (0..106)
                .filter(|&k| dist(t.to_image(points[k]), e) <= tol)
                .collect()
        };
        eprintln!("face {i}: near SCRFD eye 0 {:?}", near(e0));
        eprintln!("face {i}: near SCRFD eye 1 {:?}", near(e1));
    }
}

/// The largest face of each of the first 40 photos of `sample-event/photos`, graded.
fn sample_grades() -> &'static [FaceExtras] {
    static GRADES: OnceLock<Vec<FaceExtras>> = OnceLock::new();
    GRADES.get_or_init(|| {
        let dir = assets_dir().join("sample-event").join("photos");
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().unwrap().is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
            .iter()
            .take(40)
            .map(|name| {
                let img = load(&format!("sample-event/photos/{name}"));
                let faces = engine(false).analyze(&img, &AnalyzeOpts::SELFIE).unwrap();
                let f = faces.first().unwrap_or_else(|| panic!("no face in {name}"));
                let g = grader().grade(&img, &[(f.bbox, f.landmarks)]).unwrap();
                eprintln!("{name}: {:?}", g[0]);
                g[0]
            })
            .collect()
    })
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn open_eyes_read_as_open() {
    let grades = sample_grades();
    assert_eq!(grades.len(), 40);
    for g in grades {
        for v in [g.eye_ratio, g.quality, g.smile] {
            assert!(v.is_some_and(|v| !v.is_nan()), "{g:?}");
        }
    }
    let open = grades
        .iter()
        .filter(|g| g.eye_ratio.unwrap() >= EYE_OPEN_ABOVE)
        .count();
    eprintln!("{open} of 40 read as open (eye_ratio >= {EYE_OPEN_ABOVE})");
    // Measured 2026-12-08: exactly 32 of 40 (the bar), open eyes from 0.22 up, the closest
    // misses at 0.210 (two) and 0.203; the two lowest (0.122, 0.158) are a real wink and squint.
    // A failure here most likely means the ratios drifted a little around EYE_OPEN_ABOVE (crop
    // or model change), not that the eye ranges are wrong; check the_eye_ranges_are_the_eyes.
    assert!(open >= 32, "only {open} of 40 read as open");
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn smile_is_a_probability() {
    let smiles: Vec<f32> = sample_grades().iter().map(|g| g.smile.unwrap()).collect();
    assert!(smiles.iter().all(|s| (0.0..=1.0).contains(s)), "{smiles:?}");
    assert!(
        smiles.iter().any(|&s| s != smiles[0]),
        "all equal: {smiles:?}"
    );
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn blur_lowers_quality_and_sharpness() {
    let img = load("samples/Tom_Hanks_54745.png");
    let faces = engine(false).analyze(&img, &AnalyzeOpts::SELFIE).unwrap();
    let f = &faces[0];
    let blurred = image::imageops::blur(&img, 6.0);
    let face = [(f.bbox, f.landmarks)];
    let sharp_q = grader().grade(&img, &face).unwrap()[0].quality.unwrap();
    let blur_q = grader().grade(&blurred, &face).unwrap()[0].quality.unwrap();
    let sharp_v = laplacian_variance(&align_face(&img, &f.landmarks));
    let blur_v = laplacian_variance(&align_face(&blurred, &f.landmarks));
    eprintln!("quality {sharp_q:.3} -> {blur_q:.3}, laplacian {sharp_v:.1} -> {blur_v:.1}");
    assert!(blur_q < sharp_q, "quality {sharp_q} -> {blur_q}");
    assert!(blur_v < sharp_v, "laplacian {sharp_v} -> {blur_v}");
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn grading_is_per_face_and_in_order() {
    let img = load("samples/t1.jpg");
    let faces = engine(false).analyze(&img, &AnalyzeOpts::SELFIE).unwrap();
    let a = (faces[0].bbox, faces[0].landmarks);
    let b = (faces[1].bbox, faces[1].landmarks);
    let both = grader().grade(&img, &[a, b]).unwrap();
    let only_a = grader().grade(&img, &[a]).unwrap();
    let only_b = grader().grade(&img, &[b]).unwrap();
    assert_eq!(both, vec![only_a[0], only_b[0]]);
    assert_ne!(both[0], both[1]);
    assert!(grader().grade(&img, &[]).unwrap().is_empty());
}

#[test]
#[ignore = "needs assets: cargo xtask fetch-assets"]
fn ensure_extras_is_noop_when_present() {
    let mut calls = 0;
    ensure_extras(&models_dir(), &mut |name, done, total| {
        calls += 1;
        eprintln!("unexpected progress: {name} {done} {total:?}");
    })
    .unwrap();
    assert_eq!(calls, 0);
    assert!(pf_inference::extras_present(&models_dir()));
}
