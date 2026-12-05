//! Integration tests for the indexer: scan/diff, workers, progress, pause/resume.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use pf_core::api::{IndexState, IndexStatus};
use pf_core::config::EMBED_DIM;
use pf_core::fake::FakeAnalyzer;
use pf_core::testing::write_color_png;
use pf_core::types::{AnalyzeOpts, AnalyzedFace, EventId, PhotoId};
use pf_core::{AnalyzerSlot, Error, FaceAnalyzer, InferenceGate, Result};
use pf_imaging::RgbImage;
use pf_indexer::{
    FileEntry, IndexManager, IndexerDeps, cache_paths, ensure_index_loaded, scan_diff,
};
use pf_search::SearchRegistry;
use pf_store::{IndexErrorRow, NewEvent, PhotoFile, Store};
use tempfile::TempDir;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// `FakeAnalyzer` that counts its calls.
struct CountingAnalyzer(Arc<AtomicUsize>);

impl FaceAnalyzer for CountingAnalyzer {
    fn analyze(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        FakeAnalyzer.analyze(img, opts)
    }
}

/// `FakeAnalyzer` that sleeps `ms` per call and counts its calls.
struct SlowAnalyzer(u64, Arc<AtomicUsize>);

impl FaceAnalyzer for SlowAnalyzer {
    fn analyze(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        std::thread::sleep(Duration::from_millis(self.0));
        self.1.fetch_add(1, Ordering::SeqCst);
        FakeAnalyzer.analyze(img, opts)
    }
}

struct Env {
    _tmp: TempDir,
    root: PathBuf,
    photos: PathBuf,
    cache: PathBuf,
    store: Store,
    registry: Arc<SearchRegistry>,
    gate: Arc<InferenceGate>,
    mgr: Arc<IndexManager>,
    event: EventId,
    calls: Arc<AtomicUsize>,
}

/// `delay_ms`: `Some` uses `SlowAnalyzer`, `None` uses `CountingAnalyzer`. `models: false` leaves
/// the analyzer slot empty.
fn env_with(delay_ms: Option<u64>, threads: usize, models: bool) -> Env {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().to_path_buf();
    let photos = root.join("photos");
    fs::create_dir_all(&photos).unwrap();
    let cache = root.join("cache");
    let store = Store::open_in_memory().unwrap();
    let event = store
        .create_event(NewEvent {
            slug: "party".into(),
            name: "Party".into(),
            photo_dir: photos.to_string_lossy().into_owned(),
            password_hash: "x".into(),
            created_at: 1,
        })
        .unwrap()
        .id;
    let calls = Arc::new(AtomicUsize::new(0));
    let slot: AnalyzerSlot = Arc::new(OnceLock::new());
    if models {
        let analyzer: Arc<dyn FaceAnalyzer> = match delay_ms {
            Some(ms) => Arc::new(SlowAnalyzer(ms, calls.clone())),
            None => Arc::new(CountingAnalyzer(calls.clone())),
        };
        assert!(slot.set(analyzer).is_ok());
    }
    let registry = SearchRegistry::new();
    let gate = InferenceGate::new();
    let mgr = IndexManager::new(IndexerDeps {
        store: store.clone(),
        analyzer: slot,
        registry: registry.clone(),
        gate: gate.clone(),
        cache_dir: cache.clone(),
        threads,
    });
    Env {
        _tmp: tmp,
        root,
        photos,
        cache,
        store,
        registry,
        gate,
        mgr,
        event,
        calls,
    }
}

fn env() -> Env {
    env_with(None, 2, true)
}

fn png(dir: &Path, rel: &str, left: [u8; 3], right: [u8; 3]) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    write_color_png(&path, 150, 90, left, right);
}

fn jpeg_bytes(color: [u8; 3]) -> Vec<u8> {
    let (w, h) = (150u32, 90u32);
    let raw: Vec<u8> = (0..w * h).flat_map(|_| color).collect();
    let img = RgbImage::from_raw(w, h, raw).unwrap();
    pf_imaging::encode_jpeg(&img, 95).unwrap()
}

async fn wait_state(mgr: &IndexManager, event: EventId, want: IndexState) -> IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let s = mgr.status(event);
        if s.state == want {
            return s;
        }
        if want == IndexState::Done && s.state == IndexState::Error {
            panic!("indexing failed: {s:?}");
        }
        if Instant::now() > deadline {
            panic!("timed out waiting for {want:?}; last status {s:?}");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_done(mgr: &IndexManager, event: EventId) -> IndexStatus {
    wait_state(mgr, event, IndexState::Done).await
}

fn photo_count(e: &Env) -> u32 {
    e.store.event_counts(e.event).unwrap().photos
}

fn error_count(e: &Env) -> usize {
    e.store.list_index_errors(e.event).unwrap().len()
}

fn photo_id(e: &Env, rel: &str) -> PhotoId {
    e.store
        .list_photo_files(e.event)
        .unwrap()
        .into_iter()
        .find(|p| p.rel_path == rel)
        .unwrap_or_else(|| panic!("{rel} not indexed"))
        .id
}

fn index_len(e: &Env) -> usize {
    e.registry.get(e.event).map_or(0, |i| i.read().len())
}

fn one_hot(i: usize) -> Vec<f32> {
    let mut v = vec![0.0; EMBED_DIM];
    v[i] = 1.0;
    v
}

/// Photo ids in the registry index that contain a face with identity `id`.
fn indexed_photos_with(e: &Env, id: usize) -> HashSet<PhotoId> {
    let index = e.registry.get(e.event).expect("index loaded");
    let hits = index.read().search(&one_hot(id), 0.5);
    hits.into_iter().map(|m| m.photo_id).collect()
}

fn sample_set(e: &Env) {
    png(&e.photos, "a.png", RED, RED);
    png(&e.photos, "sub/b.png", RED, GREEN);
    png(&e.photos, "sub/deep/c.png", BLACK, BLACK);
    fs::write(e.photos.join("notes.txt"), "not a photo").unwrap();
    fs::write(e.photos.join("d.heic"), "not supported").unwrap();
}

#[tokio::test]
async fn indexes_recursively_and_writes_derivatives() {
    let e = env();
    sample_set(&e);
    assert_eq!(e.mgr.status(e.event).state, IndexState::Idle);

    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!((s.total, s.done), (3, 3));
    assert_eq!(s.faces, 3);
    assert_eq!(s.errors, 0);
    assert_eq!(photo_count(&e), 3);

    for p in e.store.list_photo_files(e.event).unwrap() {
        let (thumb, preview) = cache_paths(&e.cache, e.event, p.id);
        assert!(thumb.is_file(), "thumb for {}", p.rel_path);
        assert!(preview.is_file(), "preview for {}", p.rel_path);
    }
    let paths: Vec<String> = e
        .store
        .list_photo_files(e.event)
        .unwrap()
        .into_iter()
        .map(|p| p.rel_path)
        .collect();
    assert_eq!(paths, ["a.png", "sub/b.png", "sub/deep/c.png"]);
    assert_eq!(index_len(&e), 3);
}

#[tokio::test]
async fn rescan_processes_only_new_and_changed() {
    let e = env();
    sample_set(&e);
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 3);

    e.calls.store(0, Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 0);

    let old_a = photo_id(&e, "a.png");
    let (old_thumb, old_preview) = cache_paths(&e.cache, e.event, old_a);
    std::thread::sleep(Duration::from_millis(20));
    fs::remove_file(e.photos.join("a.png")).unwrap();
    write_color_png(e.photos.join("a.png"), 200, 120, BLUE, BLUE);
    png(&e.photos, "e.png", GREEN, GREEN);

    e.calls.store(0, Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 2);
    assert_eq!((s.total, s.done), (4, 4));

    let new_a = photo_id(&e, "a.png");
    assert_ne!(new_a, old_a);
    assert!(e.store.get_photo(e.event, old_a).unwrap().is_none());
    assert!(!old_thumb.exists() && !old_preview.exists());
    assert!(!indexed_photos_with(&e, 1).contains(&old_a));
    assert!(indexed_photos_with(&e, 4).contains(&new_a));
    // a(1) + b(2) + c(0) + e(1)
    assert_eq!(index_len(&e), 4);
    assert_eq!(s.faces, 4);
}

#[tokio::test]
async fn removed_file_is_dropped_on_rescan() {
    let e = env();
    sample_set(&e);
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await;

    let b = photo_id(&e, "sub/b.png");
    let (thumb, preview) = cache_paths(&e.cache, e.event, b);
    assert!(thumb.is_file());
    fs::remove_file(e.photos.join("sub/b.png")).unwrap();

    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!((s.total, s.done), (2, 2));
    assert!(e.store.get_photo(e.event, b).unwrap().is_none());
    assert!(!thumb.exists() && !preview.exists());
    assert!(!indexed_photos_with(&e, 1).contains(&b));
    assert!(!indexed_photos_with(&e, 2).contains(&b));
    assert_eq!(index_len(&e), 1);
}

#[tokio::test]
async fn missing_folder_does_not_wipe_index() {
    let e = env();
    sample_set(&e);
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await;

    fs::rename(&e.photos, e.root.join("moved")).unwrap();
    e.mgr.start(e.event).unwrap();
    let s = wait_state(&e.mgr, e.event, IndexState::Error).await;
    let msg = s.message.expect("message");
    assert!(msg.starts_with("Photo folder not found"), "{msg}");
    assert_eq!(photo_count(&e), 3);
    assert_eq!(index_len(&e), 3);
}

#[tokio::test]
async fn empty_folder_does_not_wipe_index() {
    let e = env();
    sample_set(&e);
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await;

    fs::remove_dir_all(&e.photos).unwrap();
    fs::create_dir_all(&e.photos).unwrap();
    e.mgr.start(e.event).unwrap();
    let s = wait_state(&e.mgr, e.event, IndexState::Error).await;
    assert_eq!(
        s.message.as_deref(),
        Some("Photo folder is empty; index kept")
    );
    assert_eq!(photo_count(&e), 3);
    assert_eq!(index_len(&e), 3);
}

#[tokio::test]
async fn corrupt_file_recorded_and_skipped() {
    let e = env();
    let good = jpeg_bytes(RED);
    fs::write(e.photos.join("bad.jpg"), &good[..good.len() / 2]).unwrap();
    fs::write(e.photos.join("z.png"), b"").unwrap();
    png(&e.photos, "g1.png", RED, RED);
    png(&e.photos, "g2.png", GREEN, GREEN);

    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!((s.total, s.done, s.errors), (4, 4, 2));
    assert_eq!(photo_count(&e), 2);
    assert_eq!(error_count(&e), 2);

    e.calls.store(0, Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!((s.total, s.done, s.errors), (4, 4, 2));
    assert_eq!(e.calls.load(Ordering::SeqCst), 0);

    std::thread::sleep(Duration::from_millis(20));
    fs::write(e.photos.join("bad.jpg"), &good).unwrap();
    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 1);
    assert_eq!(s.errors, 1);
    assert_eq!(error_count(&e), 1);
    assert_eq!(photo_count(&e), 3);
}

#[tokio::test]
async fn unicode_and_spaces_in_paths() {
    let e = env();
    png(&e.photos, "फोटो/IMG 001.png", RED, RED);
    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!((s.total, s.done, s.errors), (1, 1, 0));
    let files = e.store.list_photo_files(e.event).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].rel_path, "फोटो/IMG 001.png");
}

#[tokio::test]
async fn pause_then_resume_completes() {
    let e = env_with(Some(50), 1, true);
    for i in 0..20 {
        png(&e.photos, &format!("p{i:02}.png"), RED, RED);
    }
    e.mgr.start(e.event).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while e.mgr.status(e.event).done < 1 {
        assert!(Instant::now() < deadline, "no progress");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    e.mgr.pause(e.event);
    let s = wait_state(&e.mgr, e.event, IndexState::Paused).await;
    assert!(s.done < 20, "{s:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let later = e.mgr.status(e.event);
    assert_eq!(later.state, IndexState::Paused);
    assert_eq!(later.done, s.done);
    assert_eq!(photo_count(&e), s.done);

    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!((s.total, s.done), (20, 20));
    assert_eq!(photo_count(&e), 20);
    assert_eq!(e.calls.load(Ordering::SeqCst), 20);
}

#[tokio::test]
async fn start_right_after_pause_resumes() {
    let e = env_with(Some(30), 1, true);
    for i in 0..8 {
        png(&e.photos, &format!("p{i}.png"), RED, RED);
    }
    e.mgr.start(e.event).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while e.calls.load(Ordering::SeqCst) < 1 {
        assert!(Instant::now() < deadline, "no progress");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // The worker is still finishing its photo when the second start arrives.
    e.mgr.pause(e.event);
    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!((s.total, s.done), (8, 8));
    assert_eq!(e.calls.load(Ordering::SeqCst), 8);
}

#[tokio::test]
async fn yields_while_selfies_are_pending() {
    let e = env();
    sample_set(&e);
    let guard = e.gate.selfie_guard();
    e.mgr.start(e.event).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 0);
    assert_ne!(e.mgr.status(e.event).state, IndexState::Done);
    drop(guard);
    wait_done(&e.mgr, e.event).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn searchable_while_indexing() {
    let e = env_with(Some(50), 1, true);
    for i in 0..10 {
        png(&e.photos, &format!("p{i:02}.png"), RED, RED);
    }
    e.mgr.start(e.event).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let s = e.mgr.status(e.event);
        if index_len(&e) > 0 {
            assert_ne!(s.state, IndexState::Done);
            break;
        }
        assert_ne!(
            s.state,
            IndexState::Done,
            "finished before any face was searchable"
        );
        assert!(Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    wait_done(&e.mgr, e.event).await;
    assert_eq!(index_len(&e), 10);
}

#[tokio::test]
async fn start_without_models_is_models_not_ready() {
    let e = env_with(None, 2, false);
    sample_set(&e);
    match e.mgr.start(e.event) {
        Err(Error::Invalid(code)) => assert_eq!(code, "models_not_ready"),
        other => panic!("expected models_not_ready, got {other:?}"),
    }
    assert_eq!(e.mgr.status(e.event).state, IndexState::Idle);
}

#[tokio::test]
async fn start_unknown_event_is_not_found() {
    let e = env();
    assert!(matches!(e.mgr.start(e.event + 100), Err(Error::NotFound)));
}

#[tokio::test]
async fn start_is_idempotent_while_running() {
    let e = env_with(Some(20), 2, true);
    for i in 0..6 {
        png(&e.photos, &format!("p{i}.png"), RED, RED);
    }
    e.mgr.start(e.event).unwrap();
    e.mgr.start(e.event).unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 6);
    assert_eq!(photo_count(&e), 6);
}

#[tokio::test]
async fn forget_stops_workers() {
    let e = env_with(Some(50), 2, true);
    for i in 0..20 {
        png(&e.photos, &format!("p{i:02}.png"), RED, RED);
    }
    e.mgr.start(e.event).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while e.calls.load(Ordering::SeqCst) < 1 {
        assert!(Instant::now() < deadline, "no progress");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    e.mgr.forget(e.event).await;
    let after = e.calls.load(Ordering::SeqCst);
    assert!(after < 20);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), after);
    assert_eq!(e.mgr.status(e.event).state, IndexState::Idle);
}

#[tokio::test]
async fn forget_while_waiting_for_selfies_returns() {
    let e = env();
    sample_set(&e);
    let _guard = e.gate.selfie_guard();
    e.mgr.start(e.event).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    tokio::time::timeout(Duration::from_secs(5), e.mgr.forget(e.event))
        .await
        .expect("forget must not wait for the selfie queue");
    assert_eq!(e.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ensure_index_loaded_after_run_matches_db() {
    let e = env();
    sample_set(&e);
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await;
    let fresh = SearchRegistry::new();
    let loaded = ensure_index_loaded(&e.store, &fresh, e.event).unwrap();
    assert_eq!(loaded.read().len(), index_len(&e));
}

fn entry(rel: &str, size: u64, mtime: i64) -> FileEntry {
    FileEntry {
        rel_path: rel.into(),
        file_size: size,
        mtime_ms: mtime,
    }
}

#[test]
fn scan_diff_classifies() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    for name in ["keep.png", "grow.png", "new.png", "err.png", "sub/deep.jpg"] {
        png(dir, name, RED, RED);
    }
    fs::write(dir.join("notes.txt"), "x").unwrap();
    fs::write(dir.join(".hidden.png"), "x").unwrap();

    let first = scan_diff(dir, &[], &[]).unwrap();
    assert_eq!(first.total_files, 5);
    let found: Vec<&str> = first.new.iter().map(|f| f.rel_path.as_str()).collect();
    assert_eq!(
        found,
        ["err.png", "grow.png", "keep.png", "new.png", "sub/deep.jpg"]
    );
    let get = |rel: &str| {
        first
            .new
            .iter()
            .find(|f| f.rel_path == rel)
            .unwrap()
            .clone()
    };
    let size = fs::metadata(dir.join("keep.png")).unwrap().len();
    assert_eq!(get("keep.png").file_size, size);
    assert!(get("keep.png").mtime_ms > 1_000_000_000_000);

    let known = |id: PhotoId, f: &FileEntry| PhotoFile {
        id,
        rel_path: f.rel_path.clone(),
        file_size: f.file_size,
        mtime_ms: f.mtime_ms,
    };
    let keep = get("keep.png");
    let grow = get("grow.png");
    let deep = get("sub/deep.jpg");
    let err = get("err.png");
    let photos = vec![
        known(1, &keep),
        PhotoFile {
            file_size: grow.file_size + 1,
            ..known(2, &grow)
        },
        PhotoFile {
            mtime_ms: deep.mtime_ms - 5,
            ..known(3, &deep)
        },
        known(99, &entry("gone.png", 10, 10)),
    ];
    let errors = vec![IndexErrorRow {
        rel_path: err.rel_path.clone(),
        file_size: err.file_size,
        mtime_ms: err.mtime_ms,
        message: "bad".into(),
        ts: 1,
    }];

    let d = scan_diff(dir, &photos, &errors).unwrap();
    assert_eq!(d.total_files, 5);
    assert_eq!(d.new, vec![get("new.png")]);
    assert_eq!(d.changed, vec![(2, grow), (3, deep)]);
    assert_eq!(d.missing, vec![99]);
    assert_eq!(d.skipped_known_errors, 1);

    // An error row whose size no longer matches is retried as new.
    let stale = vec![IndexErrorRow {
        file_size: err.file_size + 1,
        ..errors[0].clone()
    }];
    let d = scan_diff(dir, &photos, &stale).unwrap();
    assert_eq!(d.skipped_known_errors, 0);
    assert!(d.new.contains(&err));
}

#[test]
fn scan_diff_missing_dir_is_error() {
    let tmp = TempDir::new().unwrap();
    assert!(scan_diff(&tmp.path().join("nope"), &[], &[]).is_err());
}
