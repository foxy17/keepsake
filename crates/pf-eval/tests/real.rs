//! Evaluation against the real models and test assets (`cargo xtask fetch-assets`).
//! Run with `cargo test -p pf-eval --release -- --ignored`.

use std::sync::OnceLock;

use pf_core::api::DetectorModel;
use pf_core::testing::assets_dir;
use pf_eval::{run_folder, run_lfw, run_speed};
use pf_inference::{EngineConfig, FaceEngine};

/// One CPU engine shared by every test in this binary (loading glintr100 is slow).
fn cpu_engine() -> &'static FaceEngine {
    static CPU: OnceLock<FaceEngine> = OnceLock::new();
    CPU.get_or_init(|| {
        FaceEngine::load(&EngineConfig {
            models_dir: assets_dir().join("models"),
            detector: DetectorModel::Scrfd10g,
            use_directml: false,
            intra_threads: 8,
        })
        .unwrap()
    })
}

#[test]
#[ignore = "needs assets"]
fn lfw_first_fold() {
    let lfw = assets_dir().join("lfw");
    let r = run_lfw(
        cpu_engine(),
        &lfw.join("lfw"),
        &lfw.join("pairs.txt"),
        Some(600),
    )
    .unwrap();
    println!(
        "LFW fold 1: pairs {} skipped {} best {:.4} at {:.2}",
        r.pairs, r.skipped, r.best_accuracy, r.best_threshold
    );
    assert_eq!(r.pairs + r.skipped, 600);
    assert!(r.skipped <= 6, "skipped {}", r.skipped);
    assert!(r.best_accuracy >= 0.99, "best accuracy {}", r.best_accuracy);
}

#[test]
#[ignore = "needs assets"]
fn lfw_full() {
    let lfw = assets_dir().join("lfw");
    let r = run_lfw(cpu_engine(), &lfw.join("lfw"), &lfw.join("pairs.txt"), None).unwrap();
    println!(
        "LFW full: pairs {} skipped {} best {:.4} at {:.2}",
        r.pairs, r.skipped, r.best_accuracy, r.best_threshold
    );
    assert_eq!(r.pairs + r.skipped, 6000);
    assert!(
        r.best_accuracy >= 0.995,
        "best accuracy {}",
        r.best_accuracy
    );
}

#[test]
#[ignore = "needs assets"]
fn sample_event() {
    let event = assets_dir().join("sample-event");
    let r = run_folder(
        cpu_engine(),
        &event.join("photos"),
        &event.join("labels.json"),
        &[0.40],
    )
    .unwrap();
    let row = &r.rows[0];
    println!(
        "sample event @0.40: photos {} faces {} people {} recall {:.3} / {:.3} expanded, false {:.2} / {:.2} expanded",
        r.photos,
        r.faces,
        r.people,
        row.recall,
        row.recall_expanded,
        row.false_matches,
        row.false_matches_expanded
    );
    assert_eq!(r.photos, 293);
    assert!(r.no_face_selfies.is_empty(), "{:?}", r.no_face_selfies);
    assert_eq!(r.people, 8);
    assert!(
        row.recall_expanded >= 0.90,
        "recall_expanded {}",
        row.recall_expanded
    );
    assert!(
        row.false_matches_expanded <= 2.0,
        "false_matches_expanded {}",
        row.false_matches_expanded
    );
}

#[test]
#[ignore = "needs assets"]
fn speed_cpu() {
    let photos = assets_dir().join("sample-event").join("photos");
    let r = run_speed(cpu_engine(), &photos, 20).unwrap();
    println!("{r:?}");
    assert_eq!(r.provider, "cpu");
    assert_eq!(r.photos, 20);
    assert!(r.faces >= 20, "faces {}", r.faces);
    assert!(r.photos_per_sec > 0.0 && r.detect_ms > 0.0 && r.embed_ms_per_face > 0.0);
}

/// The whole `eval folder --provider both` path: one speed row per provider, JSON written.
#[test]
#[ignore = "needs assets"]
fn main_folder_both_providers() {
    let a = assets_dir();
    let event = a.join("sample-event");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("folder.json");
    let cmd = pf_eval::EvalCmd::Folder {
        photos: event.join("photos"),
        labels: event.join("labels.json"),
        thresholds: "0.30:0.50:0.05".into(),
        provider: pf_eval::ProviderArg::Both,
        out: Some(out.clone()),
    };
    pf_eval::main(cmd, &a.join("models")).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    let speed = json["speed"].as_array().unwrap();
    assert_eq!(speed.len(), 2);
    assert_eq!(speed[0]["provider"], "cpu");
    #[cfg(windows)]
    assert_eq!(speed[1]["provider"], "directml");
    assert_eq!(json["report"]["rows"].as_array().unwrap().len(), 5);
    // The recall table ran on the last engine loaded.
    assert_eq!(json["provider"], speed[1]["provider"]);
}

/// `eval lfw --provider directml --limit 600` through `main`.
#[test]
#[ignore = "needs assets"]
fn main_lfw_directml_first_fold() {
    let a = assets_dir();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("lfw.json");
    let cmd = pf_eval::EvalCmd::Lfw {
        lfw_dir: a.join("lfw").join("lfw"),
        pairs: a.join("lfw").join("pairs.txt"),
        limit: Some(600),
        provider: pf_eval::ProviderArg::Directml,
        out: Some(out.clone()),
    };
    pf_eval::main(cmd, &a.join("models")).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    let run = &json["runs"][0];
    #[cfg(windows)]
    assert_eq!(run["provider"], "directml");
    assert!(run["report"]["best_accuracy"].as_f64().unwrap() >= 0.99);
}

/// Unreadable files are skipped by the speed run, not fatal.
#[test]
#[ignore = "needs assets"]
fn speed_skips_unreadable_photos() {
    let src = assets_dir().join("sample-event").join("photos");
    let dir = tempfile::tempdir().unwrap();
    for name in ["Colin_Powell_0002.jpg", "Colin_Powell_0003.jpg"] {
        std::fs::copy(src.join(name), dir.path().join(name)).unwrap();
    }
    // Sorts first, so it is also the would-be warm-up photo.
    let bytes = std::fs::read(src.join("Colin_Powell_0004.jpg")).unwrap();
    std::fs::write(
        dir.path().join("A_truncated.jpg"),
        &bytes[..bytes.len() / 2],
    )
    .unwrap();
    let r = run_speed(cpu_engine(), dir.path(), 10).unwrap();
    assert_eq!(r.photos, 2);
    assert!(r.faces >= 2, "faces {}", r.faces);
}
