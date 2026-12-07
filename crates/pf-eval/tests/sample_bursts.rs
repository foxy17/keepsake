//! Bursts the sample event makes with the real face models (`cargo xtask fetch-assets`).
//! Run with `cargo test -p pf-eval --release --test sample_bursts -- --ignored --nocapture`.
//!
//! The sample photos are portraits with file times seconds apart and no EXIF times, so they
//! should make few bursts. Prints the bursts at Normal under today's rule, and under the
//! older rule that linked file-time photos like EXIF ones (by hash or by the same people).

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use pf_analysis::{BurstFace, BurstPhoto, CleanupRow, is_main, plan_cleanup};
use pf_core::api::{DetectorModel, IndexState, Strictness};
use pf_core::config::BG_FACE_RATIO_DEFAULT;
use pf_core::testing::assets_dir;
use pf_core::types::BBox;
use pf_core::{AnalyzerSlot, FaceAnalyzer, GraderSlot, InferenceGate};
use pf_indexer::{IndexManager, IndexerDeps};
use pf_inference::{EngineConfig, FaceEngine};
use pf_search::SearchRegistry;
use pf_store::{CleanupInput, NewEvent, Store};

/// (bursts, photos in bursts).
fn count(rows: &[CleanupRow]) -> (usize, usize) {
    let mut ids: Vec<_> = rows.iter().filter_map(|r| r.burst_id).collect();
    let photos = ids.len();
    ids.sort_unstable();
    ids.dedup();
    (ids.len(), photos)
}

/// As `pf_indexer`'s regroup sees a stored photo: main subjects, boxes as fractions.
fn burst_photo(p: CleanupInput) -> BurstPhoto {
    let (w, h) = (p.width.max(1) as f32, p.height.max(1) as f32);
    BurstPhoto {
        id: p.id,
        rel_path: p.rel_path,
        taken_at: p.taken_at,
        taken_exif: p.taken_exif,
        dhash: p.dhash,
        faces: p
            .faces
            .into_iter()
            .filter(|f| is_main(f.signals.rel_size, BG_FACE_RATIO_DEFAULT))
            .map(|f| BurstFace {
                bbox: BBox {
                    x: f.bbox.x / w,
                    y: f.bbox.y / h,
                    w: f.bbox.w / w,
                    h: f.bbox.h / h,
                },
                embedding: f.embedding,
                signals: f.signals,
            })
            .collect(),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs assets: cargo xtask fetch-assets"]
async fn sample_event_bursts() {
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
    let engine = FaceEngine::load(&EngineConfig {
        models_dir: assets_dir().join("models"),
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
    let mgr = IndexManager::new(IndexerDeps {
        store: store.clone(),
        analyzer,
        registry: SearchRegistry::new(),
        gate: InferenceGate::new(),
        cache_dir: tmp.path().join("cache"),
        threads: 2,
        uploads_dir: tmp.path().join("uploads"),
        grader: GraderSlot::default(),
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

    let photos: Vec<BurstPhoto> = store
        .cleanup_inputs(event)
        .unwrap()
        .into_iter()
        .map(burst_photo)
        .collect();
    let file_timed = photos.iter().filter(|p| !p.taken_exif).count();
    // The older rule treated file times like EXIF times.
    let as_exif: Vec<BurstPhoto> = photos
        .iter()
        .cloned()
        .map(|p| BurstPhoto {
            taken_exif: true,
            ..p
        })
        .collect();
    // Without faces, only the hash links.
    let hash_only: Vec<BurstPhoto> = as_exif
        .iter()
        .cloned()
        .map(|p| BurstPhoto { faces: vec![], ..p })
        .collect();

    let now = count(&plan_cleanup(&photos, Strictness::Normal));
    let old = count(&plan_cleanup(&as_exif, Strictness::Normal));
    let old_hash = count(&plan_cleanup(&hash_only, Strictness::Normal));
    let links = |(bursts, in_bursts): (usize, usize)| in_bursts - bursts;
    println!("{} photos, {file_timed} with file times", photos.len());
    println!("Normal, today's rule: {} bursts, {} photos", now.0, now.1);
    println!("Normal, older rule:   {} bursts, {} photos", old.0, old.1);
    println!(
        "Older rule's {} links: {} by hash alone, {} only by the same people",
        links(old),
        links(old_hash),
        links(old) - links(old_hash)
    );
}
