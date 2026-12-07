//! Closed eyes in the sample event with the real face and extra models
//! (`cargo xtask fetch-assets`).
//! Run with `cargo test -p pf-eval --release --test sample_eyes -- --ignored --nocapture`.
//!
//! Prints the faces that read closed under today's rule (a big smile is "can't tell") and
//! under the older rule that ignored the smile.

use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

use pf_analysis::eye_state;
use pf_core::api::{DetectorModel, EyeState, IndexState};
use pf_core::testing::assets_dir;
use pf_core::{AnalyzerSlot, FaceAnalyzer, FaceGrader, GraderSlot, InferenceGate};
use pf_indexer::{IndexManager, IndexerDeps};
use pf_inference::{EngineConfig, FaceEngine, Grader};
use pf_search::SearchRegistry;
use pf_store::{NewEvent, Store};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs assets: cargo xtask fetch-assets"]
async fn sample_event_closed_eyes() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open_in_memory().unwrap();
    let event = store
        .create_event(NewEvent {
            slug: "sample".into(),
            name: "Sample".into(),
            photo_dir: assets_dir()
                .join("sample-event")
                .join("photos")
                .to_string_lossy()
                .into_owned(),
            password_hash: "x".into(),
            created_at: 1,
        })
        .unwrap()
        .id;
    let models_dir = assets_dir().join("models");
    let engine = FaceEngine::load(&EngineConfig {
        models_dir: models_dir.clone(),
        detector: DetectorModel::Scrfd10g,
        use_directml: false,
        intra_threads: 4,
    })
    .unwrap();
    let analyzer: AnalyzerSlot = Arc::new(OnceLock::new());
    assert!(
        analyzer
            .set(Arc::new(engine) as Arc<dyn FaceAnalyzer>)
            .is_ok()
    );
    let grader = Grader::load(&models_dir, 2).unwrap();
    let grader: GraderSlot = Arc::new(RwLock::new(Some(Arc::new(grader) as Arc<dyn FaceGrader>)));
    let mgr = IndexManager::new(IndexerDeps {
        store: store.clone(),
        analyzer,
        registry: SearchRegistry::new(),
        gate: InferenceGate::new(),
        cache_dir: tmp.path().join("cache"),
        threads: 2,
        uploads_dir: tmp.path().join("uploads"),
        grader,
    });
    mgr.start(event).unwrap();
    let deadline = Instant::now() + Duration::from_secs(1800);
    loop {
        let s = mgr.status(event);
        match s.state {
            IndexState::Done => break,
            IndexState::Error => panic!("indexing failed: {s:?}"),
            _ => assert!(Instant::now() < deadline, "indexing timed out: {s:?}"),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let (mut graded, mut now, mut old) = (0, 0, 0);
    for p in store.cleanup_inputs(event).unwrap() {
        for f in p.faces {
            let s = f.signals;
            let x = s.extras;
            if x.eye_ratio.is_some() {
                graded += 1;
            }
            let today = eye_state(x.eye_ratio, x.smile, s.yaw, s.pitch) == EyeState::Closed;
            let before = eye_state(x.eye_ratio, None, s.yaw, s.pitch) == EyeState::Closed;
            now += usize::from(today);
            old += usize::from(before);
            if before {
                println!(
                    "{}: eye ratio {:?}, smile {:?}, today {}",
                    p.rel_path,
                    x.eye_ratio,
                    x.smile,
                    if today { "closed" } else { "can't tell" }
                );
            }
        }
    }
    println!("{graded} faces with an eye reading");
    println!("Closed, today's rule: {now}");
    println!("Closed, older rule:   {old}");
}
