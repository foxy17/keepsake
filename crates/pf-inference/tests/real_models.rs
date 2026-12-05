//! Tests against the real ONNX models and sample photos (`cargo xtask fetch-assets`).

use std::sync::OnceLock;

use pf_core::api::DetectorModel;
use pf_core::testing::assets_dir;
use pf_core::traits::FaceAnalyzer;
use pf_core::types::{AnalyzeOpts, AnalyzedFace};
#[cfg(windows)]
use pf_inference::Provider;
use pf_inference::{EngineConfig, FaceEngine, ensure_models};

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
