//! The backfill ("Analyse photos"): fills the analysis columns of photos indexed before the
//! analysis stage (or without the extra models), without ever changing a photo id, a face id,
//! a box or an embedding.

mod common;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, UNIX_EPOCH};

use common::*;
use pf_core::api::RebuildState;
use pf_core::config::ANALYSIS_VERSION;
use pf_core::fake::{FakeAnalyzer, FakeGrader};
use pf_core::sources::resolve;
use pf_core::testing::write_signal_png;
use pf_core::types::{AnalyzeOpts, AnalyzedFace, BBox, FaceId, PhotoId};
use pf_core::{Error, FaceAnalyzer, Result};
use pf_indexer::cache_paths;
use pf_store::{AnalysisState, CleanupInput, NewFace, NewPhoto};

/// 2023-11-14T22:13:43.456Z as a file time.
const FILE_TIME_MS: u64 = 1_700_000_023_456;

/// The two faces `FakeAnalyzer` finds in a 300x180 photo: the left two-thirds, the right third.
const LEFT: BBox = BBox {
    x: 0.0,
    y: 0.0,
    w: 200.0,
    h: 180.0,
};
const RIGHT: BBox = BBox {
    x: 200.0,
    y: 0.0,
    w: 100.0,
    h: 180.0,
};

fn set_mtime(path: &Path, ms: u64) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_millis(ms))
        .unwrap();
}

/// A 300x180 fixture at `<photos>/rel` (see `write_signal_png`), modified `ms` after the epoch.
fn fixture(e: &Env, rel: &str, left: [u8; 3], right: [u8; 3], sig: Option<[u8; 3]>, ms: u64) {
    let path = e.photos.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    write_signal_png(&path, 300, 180, left, right, sig, None);
    set_mtime(&path, ms);
}

/// The file a stored `rel_path` is read from.
fn source(e: &Env, rel: &str) -> PathBuf {
    let (dir, below) = resolve(&e.photos, &e.uploads, e.event, rel);
    dir.join(below)
}

fn mtime_ms(path: &Path) -> i64 {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    i64::try_from(modified.duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap()
}

fn detect(e: &Env, rel: &str) -> Vec<AnalyzedFace> {
    let img = pf_imaging::load_oriented(&source(e, rel)).unwrap();
    FakeAnalyzer.analyze(&img, &AnalyzeOpts::INDEX).unwrap()
}

/// Stores `rel` the way indexing did before the analysis stage: a photo row with no analysis,
/// face rows with no signals, and its thumbnail and preview. `boxes: None` stores what
/// `FakeAnalyzer` finds in the file now; `Some` stores those boxes instead.
fn seed_old(e: &Env, rel: &str, boxes: Option<&[BBox]>) -> PhotoId {
    let path = source(e, rel);
    let img = pf_imaging::load_oriented(&path).unwrap();
    let faces: Vec<NewFace> = match boxes {
        None => detect(e, rel)
            .into_iter()
            .map(|f| NewFace {
                bbox: f.bbox,
                det_score: f.det_score,
                embedding: f.embedding,
                signals: None,
            })
            .collect(),
        Some(boxes) => boxes
            .iter()
            .enumerate()
            .map(|(i, b)| NewFace {
                bbox: *b,
                det_score: 0.9,
                embedding: one_hot(10 + i),
                signals: None,
            })
            .collect(),
    };
    let (id, _) = e
        .store
        .insert_photo(
            NewPhoto {
                event_id: e.event,
                rel_path: rel.into(),
                file_size: fs::metadata(&path).unwrap().len(),
                mtime_ms: mtime_ms(&path),
                width: img.width(),
                height: img.height(),
                indexed_at: 1,
                converted: false,
                analysis: None,
            },
            &faces,
        )
        .unwrap();
    let derivs = pf_imaging::make_derivatives(&img).unwrap();
    let (thumb, preview) = cache_paths(&e.cache, e.event, id);
    for (file, bytes) in [(thumb, derivs.thumb), (preview, derivs.preview)] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    id
}

fn state(e: &Env, rel: &str) -> AnalysisState {
    e.store
        .analysis_state(photo_id(e, rel))
        .unwrap()
        .expect("photo row")
}

fn input(e: &Env, rel: &str) -> CleanupInput {
    e.store
        .cleanup_inputs(e.event)
        .unwrap()
        .into_iter()
        .find(|p| p.rel_path == rel)
        .unwrap_or_else(|| panic!("{rel} not stored"))
}

/// Face rows of `rel`: id and whether it has signals.
fn analysed_faces(e: &Env, rel: &str) -> Vec<(FaceId, bool)> {
    e.store
        .photo_analysis(e.event, photo_id(e, rel))
        .unwrap()
        .unwrap()
        .faces
        .iter()
        .map(|f| (f.0, f.3.is_some()))
        .collect()
}

async fn analyse(e: &Env) -> pf_core::api::RebuildStatus {
    e.mgr.analyse(e.event).unwrap();
    wait_analysis(e, RebuildState::Done).await
}

fn expect_code(got: Result<()>, code: &str) {
    match got {
        Err(Error::Invalid(c)) => assert_eq!(c, code),
        other => panic!("expected {code}, got {other:?}"),
    }
}

/// What must never change: photo ids and paths, face ids with their photo, box, detection
/// score and embedding, each photo's face count, and the largest face id and the face count.
#[derive(Debug, PartialEq)]
struct Ids {
    photos: Vec<(PhotoId, String, u32)>,
    faces: Vec<(FaceId, PhotoId, Vec<f32>)>,
    boxes: Vec<(FaceId, BBox, f32)>,
    max_face: Option<FaceId>,
    face_rows: u32,
}

fn ids(e: &Env) -> Ids {
    let photos: Vec<_> = photo_paths(e)
        .into_iter()
        .map(|(id, rel)| {
            let count = e.store.get_photo(e.event, id).unwrap().unwrap().face_count;
            (id, rel, count)
        })
        .collect();
    let boxes = photos
        .iter()
        .flat_map(|(id, _, _)| {
            e.store
                .photo_analysis(e.event, *id)
                .unwrap()
                .unwrap()
                .faces
                .into_iter()
                .map(|f| (f.0, f.1, f.2))
        })
        .collect();
    let faces: Vec<_> = e
        .store
        .load_faces(e.event)
        .unwrap()
        .into_iter()
        .map(|f| (f.face_id, f.photo_id, f.embedding))
        .collect();
    Ids {
        max_face: faces.iter().map(|f| f.0).max(),
        face_rows: e.store.event_counts(e.event).unwrap().faces,
        photos,
        faces,
        boxes,
    }
}

#[tokio::test]
async fn the_backfill_fills_old_rows() {
    let e = env();
    fixture(&e, "a.png", RED, GREEN, Some([200, 255, 255]), FILE_TIME_MS);
    fixture(&e, "b.png", BLUE, BLUE, None, FILE_TIME_MS + 60_000);
    fixture(&e, "sub/c.png", GREEN, RED, None, FILE_TIME_MS + 120_000);
    let rels = ["a.png", "b.png", "sub/c.png"];
    for rel in rels {
        seed_old(&e, rel, None);
    }
    assert_eq!(e.store.event_counts(e.event).unwrap().unanalysed, 3);

    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (3, 3, 0));
    assert_eq!(s.message, None);

    for (i, rel) in rels.into_iter().enumerate() {
        assert_eq!(state(&e, rel).analysis_ver, ANALYSIS_VERSION, "{rel}");
        let got = input(&e, rel);
        let img = pf_imaging::load_oriented(&source(&e, rel)).unwrap();
        assert_eq!(got.dhash, Some(pf_analysis::dhash(&img)), "{rel}");
        let secs = (FILE_TIME_MS + i as u64 * 60_000) / 1000;
        assert_eq!(got.taken_at, Some(secs as i64), "{rel}: the file time");
        assert!(!got.taken_exif);
        let detected = detect(&e, rel);
        assert_eq!(got.faces.len(), detected.len(), "{rel}: every face filled");
        for (face, want) in got.faces.iter().zip(&detected) {
            let s = &face.signals;
            assert_eq!(s.landmarks, want.landmarks);
            assert_eq!((s.norm, s.blur), (want.norm, want.blur));
            let pose = pf_analysis::pose(&want.landmarks);
            assert_eq!((s.roll, s.yaw, s.pitch), (pose.roll, pose.yaw, pose.pitch));
        }
    }
    assert_eq!(input(&e, "a.png").faces[0].signals.blur, 200.0);
    assert_eq!(e.store.event_counts(e.event).unwrap().unanalysed, 0);
}

#[tokio::test]
async fn ids_and_embeddings_never_change() {
    let e = env();
    fixture(&e, "same.png", RED, GREEN, None, FILE_TIME_MS);
    fixture(&e, "one-left.png", RED, RED, None, FILE_TIME_MS + 10_000);
    fixture(&e, "two-now.png", RED, GREEN, None, FILE_TIME_MS + 20_000);
    fixture(&e, "shifted.png", BLUE, GREEN, None, FILE_TIME_MS + 30_000);
    fixture(&e, "none.png", BLACK, BLACK, None, FILE_TIME_MS + 40_000);
    seed_old(&e, "same.png", None);
    // Indexed with two faces; the file now shows one.
    seed_old(&e, "one-left.png", Some(&[LEFT, RIGHT]));
    // Indexed with one face; the file now shows two.
    seed_old(&e, "two-now.png", Some(&[LEFT]));
    // Another detector put the boxes a little elsewhere.
    let nudged = |b: BBox| BBox {
        x: b.x + 8.0,
        y: b.y + 6.0,
        w: b.w - 10.0,
        h: b.h - 9.0,
    };
    seed_old(&e, "shifted.png", Some(&[nudged(LEFT), nudged(RIGHT)]));
    // A stored face where the file now shows none.
    seed_old(&e, "none.png", Some(&[LEFT]));
    let before = ids(&e);
    assert_eq!(before.face_rows, 8);

    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (5, 5, 0));
    assert_eq!(ids(&e), before);
    // The shifted boxes still overlap their detections: both were filled.
    assert_eq!(
        analysed_faces(&e, "shifted.png")
            .iter()
            .filter(|f| f.1)
            .count(),
        2
    );
    assert_eq!(analysed_faces(&e, "none.png").len(), 1);
    assert!(!analysed_faces(&e, "none.png")[0].1);
}

#[tokio::test]
async fn a_face_that_is_no_longer_detected_keeps_null_signals() {
    let e = env();
    // One red face over the left two-thirds.
    fixture(&e, "a.png", RED, RED, None, FILE_TIME_MS);
    let id = seed_old(&e, "a.png", Some(&[LEFT, RIGHT]));
    let stored = e.store.stored_faces(id).unwrap();

    analyse(&e).await;
    let faces = analysed_faces(&e, "a.png");
    assert_eq!(faces, vec![(stored[0].0, true), (stored[1].0, false)]);
    assert_eq!(e.store.stored_faces(id).unwrap(), stored, "nothing deleted");
    assert_eq!(
        e.store.get_photo(e.event, id).unwrap().unwrap().face_count,
        2
    );
    let filled = &input(&e, "a.png").faces[0];
    assert_eq!(filled.face_id, stored[0].0);
    assert_eq!(filled.signals.landmarks, detect(&e, "a.png")[0].landmarks);
    assert!((filled.signals.rel_size - 1.0).abs() < 1e-6);
}

#[tokio::test]
async fn a_new_detection_is_not_added() {
    let e = env();
    // The file shows two faces; only the smaller (right) one was stored.
    fixture(&e, "a.png", RED, GREEN, None, FILE_TIME_MS);
    let id = seed_old(&e, "a.png", Some(&[RIGHT]));
    let stored = e.store.stored_faces(id).unwrap();

    analyse(&e).await;
    assert_eq!(
        e.store.stored_faces(id).unwrap(),
        stored,
        "still one face row"
    );
    assert_eq!(e.store.event_counts(e.event).unwrap().faces, 1);
    let got = input(&e, "a.png");
    assert_eq!(got.faces.len(), 1);
    assert_eq!(got.faces[0].face_id, stored[0].0);
    let detected = detect(&e, "a.png");
    assert_eq!(got.faces[0].signals.landmarks, detected[1].landmarks);
    // `rel_size` is measured over the stored boxes, where this face is the largest. Over the
    // detections it would be 0.5.
    assert!((got.faces[0].signals.rel_size - 1.0).abs() < 1e-6);
}

#[tokio::test]
async fn changed_or_missing_sources_are_skipped() {
    let e = env();
    for (i, rel) in ["a.png", "b.png", "gone.png", "changed.png"]
        .into_iter()
        .enumerate()
    {
        fixture(&e, rel, RED, GREEN, None, FILE_TIME_MS + i as u64 * 60_000);
        seed_old(&e, rel, None);
    }
    let files_before = e.store.list_photo_files(e.event).unwrap();
    let before = ids(&e);
    fs::remove_file(e.photos.join("gone.png")).unwrap();
    let old_size = fs::metadata(e.photos.join("changed.png")).unwrap().len();
    write_signal_png(
        e.photos.join("changed.png"),
        600,
        360,
        RED,
        GREEN,
        None,
        None,
    );
    assert_ne!(
        fs::metadata(e.photos.join("changed.png")).unwrap().len(),
        old_size
    );

    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (4, 4, 2));
    for rel in ["gone.png", "changed.png"] {
        assert_eq!(state(&e, rel).analysis_ver, 0, "{rel} untouched");
        assert!(analysed_faces(&e, rel).iter().all(|f| !f.1), "{rel}");
        assert_eq!(input(&e, rel).dhash, None);
    }
    for rel in ["a.png", "b.png"] {
        assert_eq!(state(&e, rel).analysis_ver, ANALYSIS_VERSION, "{rel}");
    }
    assert_eq!(e.store.list_photo_files(e.event).unwrap(), files_before);
    assert_eq!(ids(&e), before);
}

#[tokio::test]
async fn an_undecodable_source_is_skipped() {
    let e = env();
    fixture(&e, "a.png", RED, GREEN, None, FILE_TIME_MS);
    seed_old(&e, "a.png", None);
    // Same size and modified time, but no longer an image.
    let path = e.photos.join("a.png");
    let len = fs::metadata(&path).unwrap().len();
    fs::write(&path, vec![0u8; usize::try_from(len).unwrap()]).unwrap();
    set_mtime(&path, FILE_TIME_MS);

    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (1, 1, 1));
    assert_eq!(state(&e, "a.png").analysis_ver, 0);
}

#[tokio::test]
async fn an_upload_is_analysed_from_the_data_folder() {
    let e = env();
    let rel = approved_png(&e, "3-asha/9-party.png", RED, GREEN);
    seed_old(&e, &rel, None);

    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (1, 1, 0));
    assert_eq!(state(&e, &rel).analysis_ver, ANALYSIS_VERSION);
    let got = input(&e, &rel);
    assert_eq!(got.faces.len(), 2);
    assert!(got.dhash.is_some());
}

#[tokio::test]
async fn the_backfill_grades_ungraded_photos_once_the_models_are_on() {
    let e = env();
    fixture(&e, "a.png", RED, GREEN, Some([200, 255, 255]), FILE_TIME_MS);
    // No face at all: graded too once the extra models are there (F6).
    fixture(&e, "empty.png", BLACK, BLACK, None, FILE_TIME_MS + 60_000);
    index(&e).await;
    for rel in ["a.png", "empty.png"] {
        let st = state(&e, rel);
        assert_eq!((st.analysis_ver, st.graded), (ANALYSIS_VERSION, false));
    }
    let ids_before = ids(&e);

    // Without the extra models there is nothing to do.
    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (0, 0, 0));

    *e.grader.write().unwrap() = Some(Arc::new(FakeGrader));
    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (2, 2, 0));
    for rel in ["a.png", "empty.png"] {
        assert!(state(&e, rel).graded, "{rel}");
    }
    let a = input(&e, "a.png");
    assert_eq!(a.faces[0].signals.extras.eye_ratio, Some(0.5));
    assert_eq!(a.faces[0].signals.extras.smile, Some(1.0));
    assert!(a.faces[1].signals.extras.quality.is_some());
    assert_eq!(ids(&e), ids_before);

    let s = analyse(&e).await;
    assert_eq!(s.total, 0, "everything is graded now");
}

#[tokio::test]
async fn bursts_exist_after_the_backfill() {
    let e = env();
    let rels = ["a.png", "b.png", "c.png"];
    let mut ids = Vec::new();
    for (i, rel) in rels.into_iter().enumerate() {
        fixture(&e, rel, RED, RED, None, FILE_TIME_MS + i as u64 * 1000);
        ids.push(seed_old(&e, rel, None));
    }
    pf_indexer::recompute_cleanup(&e.store, e.event).unwrap();
    for rel in rels {
        assert_eq!(state(&e, rel).burst_id, None, "not analysed: no burst");
    }

    analyse(&e).await;
    let first = ids.iter().min().copied();
    for rel in rels {
        assert_eq!(state(&e, rel).burst_id, first, "{rel}");
    }
    assert_eq!(rels.iter().filter(|r| state(&e, r).burst_best).count(), 1);
}

/// `FakeAnalyzer`, except that it fails on a photo whose top-left pixel is blue.
struct FailsOnBlue;

impl FaceAnalyzer for FailsOnBlue {
    fn analyze(&self, img: &pf_imaging::RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        if img.get_pixel(0, 0).0 == BLUE {
            return Err(Error::Inference("the face model failed".into()));
        }
        FakeAnalyzer.analyze(img, opts)
    }
}

#[tokio::test]
async fn a_run_where_every_analysis_failed_is_an_error() {
    let e = env_from(1, |_| Some(Arc::new(FailsOnBlue) as Arc<dyn FaceAnalyzer>));
    fixture(&e, "blue1.png", BLUE, GREEN, None, FILE_TIME_MS);
    fixture(&e, "blue2.png", BLUE, RED, None, FILE_TIME_MS + 60_000);
    fixture(&e, "gone.png", RED, GREEN, None, FILE_TIME_MS + 120_000);
    for rel in ["blue1.png", "blue2.png", "gone.png"] {
        seed_old(&e, rel, None);
    }
    // A missing source is a skip, not a failure: it does not make the run look healthy.
    fs::remove_file(e.photos.join("gone.png")).unwrap();

    e.mgr.analyse(e.event).unwrap();
    let s = wait_analysis(&e, RebuildState::Error).await;
    assert_eq!((s.total, s.done, s.skipped), (3, 3, 3));
    let message = s.message.expect("a message for the owner");
    assert!(
        message.starts_with("Photos could not be analysed. blue1.png: ")
            || message.starts_with("Photos could not be analysed. blue2.png: "),
        "{message}"
    );
    assert!(message.contains("the face model failed"), "{message}");
    for rel in ["blue1.png", "blue2.png"] {
        assert_eq!(state(&e, rel).analysis_ver, 0, "{rel}");
    }

    // One photo analysed is enough for the run to be done; the failures stay skipped.
    fixture(&e, "red.png", RED, GREEN, None, FILE_TIME_MS + 180_000);
    seed_old(&e, "red.png", None);
    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (4, 4, 3));
    assert_eq!(s.message, None);
    assert_eq!(state(&e, "red.png").analysis_ver, ANALYSIS_VERSION);
}

#[tokio::test]
async fn analyse_needs_models_and_a_known_event() {
    let e = env_with(None, 1, false);
    expect_code(e.mgr.analyse(e.event), "models_not_ready");
    let e = env();
    assert!(matches!(e.mgr.analyse(e.event + 100), Err(Error::NotFound)));
    assert_eq!(
        e.mgr.analysis_status(e.event + 100).state,
        RebuildState::Idle
    );
    let idle = e.mgr.analysis_status(e.event);
    assert_eq!(
        (idle.state, idle.total, idle.done, idle.skipped),
        (RebuildState::Idle, 0, 0, 0)
    );
}

#[tokio::test]
async fn backfill_indexing_and_rebuild_exclude_each_other() {
    let e = holding_env(1);
    for (i, rel) in ["a.png", "b.png"].into_iter().enumerate() {
        fixture(&e, rel, RED, GREEN, None, FILE_TIME_MS + i as u64 * 60_000);
        seed_old(&e, rel, None);
    }

    // A backfill held in the analyzer: neither indexing nor a rebuild starts.
    e.hold.store(true, Ordering::SeqCst);
    let calls = e.calls.load(Ordering::SeqCst);
    e.mgr.analyse(e.event).unwrap();
    wait_until("the analyzer", || e.calls.load(Ordering::SeqCst) > calls).await;
    assert_eq!(e.mgr.analysis_status(e.event).state, RebuildState::Running);
    e.mgr.analyse(e.event).unwrap();
    expect_code(e.mgr.start(e.event), "analysis_running");
    expect_code(e.mgr.rebuild(e.event), "analysis_running");
    assert_eq!(e.mgr.rebuild_status(e.event).state, RebuildState::Idle);
    e.hold.store(false, Ordering::SeqCst);
    let s = wait_analysis(&e, RebuildState::Done).await;
    assert_eq!((s.total, s.done), (2, 2));

    // Indexing held in the analyzer: no backfill, no rebuild.
    fixture(&e, "new.png", GREEN, RED, None, FILE_TIME_MS + 600_000);
    e.hold.store(true, Ordering::SeqCst);
    let calls = e.calls.load(Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    wait_until("the analyzer", || e.calls.load(Ordering::SeqCst) > calls).await;
    expect_code(e.mgr.analyse(e.event), "indexing_running");
    expect_code(e.mgr.rebuild(e.event), "indexing_running");
    e.hold.store(false, Ordering::SeqCst);
    wait_done(&e.mgr, e.event).await;

    // A rebuild held behind a selfie search: no backfill, no indexing.
    let guard = e.gate.selfie_guard();
    e.mgr.rebuild(e.event).unwrap();
    expect_code(e.mgr.analyse(e.event), "rebuild_running");
    expect_code(e.mgr.start(e.event), "rebuild_running");
    drop(guard);
    wait_rebuild(&e, RebuildState::Done).await;

    // A backfill held behind a selfie search is cancelled, and a new one may start.
    fixture(&e, "c.png", BLUE, GREEN, None, FILE_TIME_MS + 900_000);
    seed_old(&e, "c.png", None);
    let guard = e.gate.selfie_guard();
    e.mgr.analyse(e.event).unwrap();
    assert_eq!(e.mgr.analysis_status(e.event).state, RebuildState::Running);
    e.mgr.cancel_analysis(e.event);
    let s = wait_analysis(&e, RebuildState::Cancelled).await;
    assert_eq!((s.total, s.done), (1, 0));
    drop(guard);
    assert_eq!(state(&e, "c.png").analysis_ver, 0);
    let s = analyse(&e).await;
    assert_eq!((s.total, s.done, s.skipped), (1, 1, 0));

    // `forget` during a run returns only once the run has stopped.
    fixture(&e, "d.png", BLUE, RED, None, FILE_TIME_MS + 1_200_000);
    fixture(&e, "e.png", GREEN, BLUE, None, FILE_TIME_MS + 1_500_000);
    seed_old(&e, "d.png", None);
    seed_old(&e, "e.png", None);
    e.hold.store(true, Ordering::SeqCst);
    let calls = e.calls.load(Ordering::SeqCst);
    e.mgr.analyse(e.event).unwrap();
    wait_until("the analyzer", || e.calls.load(Ordering::SeqCst) > calls).await;
    let mgr = Arc::clone(&e.mgr);
    let event = e.event;
    let forget = tokio::spawn(async move { mgr.forget(event).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!forget.is_finished(), "forget waits for the photo in hand");
    e.hold.store(false, Ordering::SeqCst);
    tokio::time::timeout(Duration::from_secs(5), forget)
        .await
        .expect("forget returns once the run stopped")
        .unwrap();
    let calls = e.calls.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), calls, "nothing ran after");
    assert_eq!(e.mgr.analysis_status(e.event).state, RebuildState::Idle);
}
