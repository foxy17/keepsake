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
