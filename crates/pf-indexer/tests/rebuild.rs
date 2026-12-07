//! Integration tests for rebuilding an event's thumbnails and previews.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use pf_core::api::{IndexState, RebuildState, RebuildStatus};
use pf_core::fake::FakeAnalyzer;
use pf_core::testing::write_color_png;
use pf_core::types::{AnalyzeOpts, AnalyzedFace, EventId, PhotoId};
use pf_core::{AnalyzerSlot, Error, FaceAnalyzer, InferenceGate, Result};
use pf_imaging::RgbImage;
use pf_indexer::{IndexManager, IndexerDeps, cache_paths, cover_dir, full_copy_path};
use pf_store::{NewEvent, Store};
use tempfile::TempDir;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const MARKER: &[u8] = b"OLD-DERIVATIVE";

/// `FakeAnalyzer` that waits while `hold` is set and counts its calls.
struct HoldingAnalyzer {
    hold: Arc<AtomicBool>,
    calls: Arc<AtomicUsize>,
}

impl FaceAnalyzer for HoldingAnalyzer {
    fn analyze(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        while self.hold.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        FakeAnalyzer.analyze(img, opts)
    }
}

struct Env {
    _tmp: TempDir,
    photos: PathBuf,
    cache: PathBuf,
    store: Store,
    gate: Arc<InferenceGate>,
    mgr: Arc<IndexManager>,
    event: EventId,
    hold: Arc<AtomicBool>,
    calls: Arc<AtomicUsize>,
}

fn env(threads: usize) -> Env {
    let tmp = TempDir::new().unwrap();
    let photos = tmp.path().join("photos");
    fs::create_dir_all(&photos).unwrap();
    let cache = tmp.path().join("cache");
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
    let hold = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let slot: AnalyzerSlot = Arc::new(OnceLock::new());
    let analyzer: Arc<dyn FaceAnalyzer> = Arc::new(HoldingAnalyzer {
        hold: hold.clone(),
        calls: calls.clone(),
    });
    assert!(slot.set(analyzer).is_ok());
    let gate = InferenceGate::new();
    let mgr = IndexManager::new(IndexerDeps {
        store: store.clone(),
        analyzer: slot,
        registry: pf_search::SearchRegistry::new(),
        gate: gate.clone(),
        cache_dir: cache.clone(),
        threads,
        uploads_dir: tmp.path().join("uploads"),
        grader: Default::default(),
    });
    Env {
        _tmp: tmp,
        photos,
        cache,
        store,
        gate,
        mgr,
        event,
        hold,
        calls,
    }
}

/// `n` photos `p00.png`.. of `w`x`h`, two faces each.
fn add_photos(e: &Env, n: usize, w: u32, h: u32) {
    for i in 0..n {
        write_color_png(e.photos.join(format!("p{i:02}.png")), w, h, RED, GREEN);
    }
}

async fn index(e: &Env) {
    e.mgr.start(e.event).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let s = e.mgr.status(e.event);
        match s.state {
            IndexState::Done => return,
            IndexState::Error => panic!("indexing failed: {s:?}"),
            _ => {}
        }
        assert!(Instant::now() < deadline, "indexing timed out: {s:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// An env with `n` indexed 600x400 photos.
async fn indexed(n: usize, threads: usize) -> Env {
    let e = env(threads);
    add_photos(&e, n, 600, 400);
    index(&e).await;
    e
}

async fn wait_rebuild(e: &Env, want: RebuildState) -> RebuildStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let s = e.mgr.rebuild_status(e.event);
        if s.state == want {
            return s;
        }
        assert!(
            want == RebuildState::Error || s.state != RebuildState::Error,
            "rebuild failed: {s:?}"
        );
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {want:?}; last status {s:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn rev(e: &Env) -> u32 {
    e.store.get_event(e.event).unwrap().unwrap().derivative_rev
}

fn photo_ids(e: &Env) -> Vec<(PhotoId, String)> {
    e.store
        .list_photo_files(e.event)
        .unwrap()
        .into_iter()
        .map(|p| (p.id, p.rel_path))
        .collect()
}

fn id_of(e: &Env, rel: &str) -> PhotoId {
    photo_ids(e)
        .into_iter()
        .find(|(_, r)| r == rel)
        .unwrap_or_else(|| panic!("{rel} not indexed"))
        .0
}

/// Overwrites every cached thumbnail and preview with [`MARKER`].
fn mark_all(e: &Env) {
    for (id, _) in photo_ids(e) {
        let (thumb, preview) = cache_paths(&e.cache, e.event, id);
        fs::write(thumb, MARKER).unwrap();
        fs::write(preview, MARKER).unwrap();
    }
}

fn is_marked(e: &Env, id: PhotoId) -> bool {
    let (thumb, preview) = cache_paths(&e.cache, e.event, id);
    fs::read(thumb).unwrap() == MARKER && fs::read(preview).unwrap() == MARKER
}

fn jpeg_dims(path: &Path) -> (u32, u32) {
    let bytes = fs::read(path).unwrap();
    pf_imaging::decode_photo(&bytes, u64::MAX)
        .unwrap_or_else(|err| panic!("{} is not a JPEG: {err}", path.display()))
        .image
        .dimensions()
}

fn is_complete_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8]) && bytes.ends_with(&[0xFF, 0xD9])
}

/// Spins until `cond` holds (20 s).
async fn wait_until(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test]
async fn rebuild_replaces_every_thumbnail_and_preview() {
    let e = indexed(4, 2).await;
    let ids_before = photo_ids(&e);
    let faces_before = e.store.event_counts(e.event).unwrap().faces;
    assert_eq!(rev(&e), 0);
    assert_eq!(
        e.mgr.rebuild_status(e.event),
        RebuildStatus {
            state: RebuildState::Idle,
            total: 0,
            done: 0,
            skipped: 0,
            message: None,
        }
    );
    mark_all(&e);

    e.mgr.rebuild(e.event).unwrap();
    let s = wait_rebuild(&e, RebuildState::Done).await;
    assert_eq!((s.total, s.done, s.skipped), (4, 4, 0));
    assert_eq!(s.message, None);

    for (id, rel) in &ids_before {
        let (thumb, preview) = cache_paths(&e.cache, e.event, *id);
        assert_eq!(jpeg_dims(&thumb), (400, 267), "thumbnail of {rel}");
        assert_eq!(jpeg_dims(&preview), (600, 400), "preview of {rel}");
    }
    assert_eq!(rev(&e), 1);
    assert_eq!(photo_ids(&e), ids_before);
    assert_eq!(e.store.event_counts(e.event).unwrap().faces, faces_before);
    // No temporary file is left behind.
    for folder in ["thumb", "preview"] {
        for entry in fs::read_dir(e.cache.join(e.event.to_string()).join(folder)).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.ends_with(".tmp"), "{name} left in {folder}");
        }
    }
}

#[tokio::test]
async fn changed_or_missing_sources_are_skipped() {
    let e = indexed(4, 2).await;
    let (gone, changed) = (id_of(&e, "p00.png"), id_of(&e, "p01.png"));
    mark_all(&e);
    fs::remove_file(e.photos.join("p00.png")).unwrap();
    write_color_png(e.photos.join("p01.png"), 300, 300, GREEN, GREEN);

    e.mgr.rebuild(e.event).unwrap();
    let s = wait_rebuild(&e, RebuildState::Done).await;
    assert_eq!((s.total, s.done, s.skipped), (4, 4, 2));
    assert!(is_marked(&e, gone));
    assert!(is_marked(&e, changed));
    for (id, rel) in photo_ids(&e) {
        if id != gone && id != changed {
            let (thumb, preview) = cache_paths(&e.cache, e.event, id);
            assert_eq!(jpeg_dims(&thumb), (400, 267), "thumbnail of {rel}");
            assert_eq!(jpeg_dims(&preview), (600, 400), "preview of {rel}");
        }
    }
    assert_eq!(rev(&e), 1);
}

#[tokio::test]
async fn nothing_replaced_leaves_the_revision_alone() {
    let e = indexed(3, 2).await;
    mark_all(&e);
    for i in 0..3 {
        fs::remove_file(e.photos.join(format!("p{i:02}.png"))).unwrap();
    }

    e.mgr.rebuild(e.event).unwrap();
    let s = wait_rebuild(&e, RebuildState::Done).await;
    assert_eq!((s.total, s.done, s.skipped), (3, 3, 3));
    assert_eq!(rev(&e), 0);
    for (id, _) in photo_ids(&e) {
        assert!(is_marked(&e, id));
    }
}

#[tokio::test]
async fn rebuild_and_indexing_exclude_each_other() {
    let e = indexed(3, 1).await;

    // Indexing is running (its analyzer is held on a new photo): no rebuild.
    write_color_png(e.photos.join("new.png"), 600, 400, GREEN, RED);
    e.hold.store(true, Ordering::SeqCst);
    let calls = e.calls.load(Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    wait_until("the analyzer", || e.calls.load(Ordering::SeqCst) > calls).await;
    match e.mgr.rebuild(e.event) {
        Err(Error::Invalid(code)) => assert_eq!(code, "indexing_running"),
        other => panic!("expected indexing_running, got {other:?}"),
    }
    assert_eq!(e.mgr.rebuild_status(e.event).state, RebuildState::Idle);
    e.hold.store(false, Ordering::SeqCst);
    index(&e).await;

    // Indexing finished: a rebuild starts normally, and runs to the end.
    e.mgr.rebuild(e.event).unwrap();
    let s = wait_rebuild(&e, RebuildState::Done).await;
    assert_eq!((s.total, s.done, s.skipped), (4, 4, 0));

    // A rebuild held mid-run (waiting for a selfie): no indexing start.
    let guard = e.gate.selfie_guard();
    e.mgr.rebuild(e.event).unwrap();
    assert_eq!(e.mgr.rebuild_status(e.event).state, RebuildState::Running);
    // A second rebuild is a no-op.
    e.mgr.rebuild(e.event).unwrap();
    match e.mgr.start(e.event) {
        Err(Error::Invalid(code)) => assert_eq!(code, "rebuild_running"),
        other => panic!("expected rebuild_running, got {other:?}"),
    }
    drop(guard);
    wait_rebuild(&e, RebuildState::Done).await;
    assert_eq!(rev(&e), 2);

    // The rebuild finished: indexing starts normally.
    index(&e).await;
}

#[tokio::test]
async fn a_paused_indexing_job_does_not_block_a_rebuild() {
    let e = indexed(2, 1).await;
    write_color_png(e.photos.join("new1.png"), 600, 400, GREEN, RED);
    write_color_png(e.photos.join("new2.png"), 600, 400, GREEN, RED);
    e.hold.store(true, Ordering::SeqCst);
    let calls = e.calls.load(Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    wait_until("the analyzer", || e.calls.load(Ordering::SeqCst) > calls).await;
    e.mgr.pause(e.event);
    // Still winding down: the worker is finishing its photo.
    assert!(matches!(e.mgr.rebuild(e.event), Err(Error::Invalid(_))));
    e.hold.store(false, Ordering::SeqCst);
    wait_until("the pause", || {
        e.mgr.status(e.event).state == IndexState::Paused
    })
    .await;

    e.mgr.rebuild(e.event).unwrap();
    wait_rebuild(&e, RebuildState::Done).await;
}

#[tokio::test]
async fn cancel_stops_and_still_bumps_the_revision() {
    let e = indexed(80, 2).await;
    mark_all(&e);

    e.mgr.rebuild(e.event).unwrap();
    wait_until("the first photo", || {
        e.mgr.rebuild_status(e.event).done >= 1
    })
    .await;
    e.mgr.cancel_rebuild(e.event);
    let s = wait_rebuild(&e, RebuildState::Cancelled).await;
    assert!(s.done < s.total, "{s:?}");
    assert_eq!(s.total, 80);
    assert_eq!(s.message, None);
    assert_eq!(rev(&e), 1);
    let marked = photo_ids(&e)
        .into_iter()
        .filter(|(id, _)| is_marked(&e, *id))
        .count();
    assert_eq!(marked, 80 - s.done as usize);

    // Nothing moves after the cancel.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(e.mgr.rebuild_status(e.event), s);
}

#[tokio::test]
async fn files_are_always_complete_while_rebuilding() {
    let e = indexed(30, 2).await;
    mark_all(&e);
    let thumbs: Vec<PathBuf> = photo_ids(&e)
        .into_iter()
        .map(|(id, _)| cache_paths(&e.cache, e.event, id).0)
        .collect();
    // A guest's download that has the old thumbnail open for the whole rebuild.
    let held_path = thumbs[0].clone();
    let mut held = fs::File::open(&held_path).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut reads = 0usize;
            let mut new = 0usize;
            while !stop.load(Ordering::SeqCst) {
                for path in &thumbs {
                    let bytes =
                        fs::read(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
                    if bytes != MARKER {
                        assert!(
                            is_complete_jpeg(&bytes),
                            "{} held {} bytes that are neither the old file nor a JPEG",
                            path.display(),
                            bytes.len()
                        );
                        new += 1;
                    }
                    reads += 1;
                }
            }
            (reads, new)
        })
    };

    e.mgr.rebuild(e.event).unwrap();
    let s = wait_rebuild(&e, RebuildState::Done).await;
    stop.store(true, Ordering::SeqCst);
    let (reads, new) = reader.join().expect("reader saw a broken file");
    assert!(reads > 0 && new > 0, "reads {reads}, rebuilt reads {new}");
    assert_eq!((s.done, s.skipped), (30, 0), "{s:?}");

    // The open file was replaced under its name, and the open handle still reads it whole.
    assert!(is_complete_jpeg(&fs::read(&held_path).unwrap()));
    let mut old = Vec::new();
    held.read_to_end(&mut old).unwrap();
    assert_eq!(old, MARKER);
}

#[tokio::test]
async fn rebuild_clears_the_phone_cover() {
    let e = indexed(2, 1).await;
    let id = photo_ids(&e)[0].0;
    let covers = cover_dir(&e.cache, e.event);
    fs::create_dir_all(&covers).unwrap();
    fs::write(pf_indexer::cover_path(&e.cache, e.event, id), b"cover").unwrap();
    let full = full_copy_path(&e.cache, e.event, id);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(&full, b"full copy").unwrap();
    // Leftovers of an interrupted run are cleared first.
    let (thumb, _) = cache_paths(&e.cache, e.event, id);
    let leftover = thumb.with_file_name("999.jpg.tmp");
    fs::write(&leftover, b"half").unwrap();

    e.mgr.rebuild(e.event).unwrap();
    wait_rebuild(&e, RebuildState::Done).await;
    assert!(!covers.exists());
    assert!(!leftover.exists());
    // The full-size copy is never touched.
    assert_eq!(fs::read(&full).unwrap(), b"full copy");
}

#[tokio::test]
async fn forget_cancels_a_rebuild() {
    let e = indexed(3, 1).await;
    mark_all(&e);
    let guard = e.gate.selfie_guard();
    e.mgr.rebuild(e.event).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    tokio::time::timeout(Duration::from_secs(5), e.mgr.forget(e.event))
        .await
        .expect("forget must not wait for the selfie queue");
    assert_eq!(e.mgr.rebuild_status(e.event).state, RebuildState::Idle);
    drop(guard);
    tokio::time::sleep(Duration::from_millis(100)).await;
    for (id, _) in photo_ids(&e) {
        assert!(is_marked(&e, id));
    }
    assert_eq!(rev(&e), 0);
}

#[tokio::test]
async fn rebuild_of_an_unknown_event_is_not_found() {
    let e = env(1);
    assert!(matches!(e.mgr.rebuild(e.event + 100), Err(Error::NotFound)));
    assert_eq!(
        e.mgr.rebuild_status(e.event + 100).state,
        RebuildState::Idle
    );
}
