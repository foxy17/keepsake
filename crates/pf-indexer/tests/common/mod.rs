//! Shared helpers for the indexer's integration tests: a temporary event with a photo folder,
//! a cache and an uploads folder, an `IndexManager` over an in-memory store, test analyzers and
//! waits. Each test file uses `mod common;`; not every file uses every helper.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use pf_core::api::{IndexState, IndexStatus, RebuildState, RebuildStatus};
use pf_core::config::{EMBED_DIM, UPLOAD_PREFIX};
use pf_core::fake::FakeAnalyzer;
use pf_core::sources::approved_dir;
use pf_core::testing::write_color_png;
use pf_core::types::{AnalyzeOpts, AnalyzedFace, EventId, PhotoId};
use pf_core::{AnalyzerSlot, FaceAnalyzer, GraderSlot, InferenceGate, Result};
use pf_imaging::RgbImage;
use pf_indexer::{IndexManager, IndexerDeps};
use pf_search::SearchRegistry;
use pf_store::{NewEvent, Store};
use tempfile::TempDir;

pub const RED: [u8; 3] = [255, 0, 0];
pub const GREEN: [u8; 3] = [0, 255, 0];
pub const BLUE: [u8; 3] = [0, 0, 255];
pub const BLACK: [u8; 3] = [0, 0, 0];

/// `FakeAnalyzer` that counts its calls.
pub struct CountingAnalyzer(pub Arc<AtomicUsize>);

impl FaceAnalyzer for CountingAnalyzer {
    fn analyze(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        FakeAnalyzer.analyze(img, opts)
    }
}

/// `FakeAnalyzer` that sleeps `ms` per call and counts its calls.
pub struct SlowAnalyzer(pub u64, pub Arc<AtomicUsize>);

impl FaceAnalyzer for SlowAnalyzer {
    fn analyze(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        std::thread::sleep(Duration::from_millis(self.0));
        self.1.fetch_add(1, Ordering::SeqCst);
        FakeAnalyzer.analyze(img, opts)
    }
}

/// `FakeAnalyzer` that counts its calls, then waits while `hold` is set.
pub struct HoldingAnalyzer {
    pub hold: Arc<AtomicBool>,
    pub calls: Arc<AtomicUsize>,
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

/// What a test analyzer can report to, or be steered by.
#[derive(Clone, Default)]
pub struct Probes {
    /// Analyzer calls so far.
    pub calls: Arc<AtomicUsize>,
    /// Holds a [`HoldingAnalyzer`] while set.
    pub hold: Arc<AtomicBool>,
}

/// One event over temporary folders:
/// `<root>/photos` (the photo folder), `<root>/cache`, `<root>/uploads` (the data folder's
/// uploads; nothing is created there until a test writes to it).
pub struct Env {
    pub _tmp: TempDir,
    pub root: PathBuf,
    pub photos: PathBuf,
    pub cache: PathBuf,
    pub uploads: PathBuf,
    pub store: Store,
    pub analyzer: AnalyzerSlot,
    pub grader: GraderSlot,
    pub registry: Arc<SearchRegistry>,
    pub gate: Arc<InferenceGate>,
    pub threads: usize,
    pub mgr: Arc<IndexManager>,
    pub event: EventId,
    pub calls: Arc<AtomicUsize>,
    pub hold: Arc<AtomicBool>,
}

impl Env {
    /// The dependencies `mgr` was built with (shared handles, same folders), for building a
    /// second manager with a field changed.
    pub fn deps(&self) -> IndexerDeps {
        IndexerDeps {
            store: self.store.clone(),
            analyzer: Arc::clone(&self.analyzer),
            registry: Arc::clone(&self.registry),
            gate: Arc::clone(&self.gate),
            cache_dir: self.cache.clone(),
            threads: self.threads,
            uploads_dir: self.uploads.clone(),
            grader: Arc::clone(&self.grader),
        }
    }

    /// `<uploads>/<event>/approved`.
    pub fn approved(&self) -> PathBuf {
        approved_dir(&self.uploads, self.event)
    }
}

/// `delay_ms`: `Some` uses `SlowAnalyzer`, `None` uses `CountingAnalyzer`. `models: false` leaves
/// the analyzer slot empty.
pub fn env_with(delay_ms: Option<u64>, threads: usize, models: bool) -> Env {
    env_from(threads, |calls| {
        models.then(|| -> Arc<dyn FaceAnalyzer> {
            match delay_ms {
                Some(ms) => Arc::new(SlowAnalyzer(ms, calls)),
                None => Arc::new(CountingAnalyzer(calls)),
            }
        })
    })
}

/// An env whose analyzer slot is filled by `make` (given the shared call counter).
pub fn env_from(
    threads: usize,
    make: impl FnOnce(Arc<AtomicUsize>) -> Option<Arc<dyn FaceAnalyzer>>,
) -> Env {
    env_probed(threads, |p| make(Arc::clone(&p.calls)))
}

/// An env with a [`HoldingAnalyzer`] on `env.hold` and `env.calls`.
pub fn holding_env(threads: usize) -> Env {
    env_probed(threads, |p| {
        Some(Arc::new(HoldingAnalyzer {
            hold: Arc::clone(&p.hold),
            calls: Arc::clone(&p.calls),
        }))
    })
}

/// An env whose analyzer slot is filled by `make` (given the probes the env keeps).
pub fn env_probed(
    threads: usize,
    make: impl FnOnce(&Probes) -> Option<Arc<dyn FaceAnalyzer>>,
) -> Env {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().to_path_buf();
    let photos = root.join("photos");
    fs::create_dir_all(&photos).unwrap();
    let cache = root.join("cache");
    let uploads = root.join("uploads");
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
    let probes = Probes::default();
    let analyzer: AnalyzerSlot = Arc::new(OnceLock::new());
    if let Some(a) = make(&probes) {
        assert!(analyzer.set(a).is_ok());
    }
    let grader = GraderSlot::default();
    let registry = SearchRegistry::new();
    let gate = InferenceGate::new();
    let mgr = IndexManager::new(IndexerDeps {
        store: store.clone(),
        analyzer: Arc::clone(&analyzer),
        registry: Arc::clone(&registry),
        gate: Arc::clone(&gate),
        cache_dir: cache.clone(),
        threads,
        uploads_dir: uploads.clone(),
        grader: Arc::clone(&grader),
    });
    Env {
        _tmp: tmp,
        root,
        photos,
        cache,
        uploads,
        store,
        analyzer,
        grader,
        registry,
        gate,
        threads,
        mgr,
        event,
        calls: probes.calls,
        hold: probes.hold,
    }
}

/// Two threads and a counting analyzer.
pub fn env() -> Env {
    env_with(None, 2, true)
}

/// A 150x90 PNG at `dir/rel` (folders created), `left` and `right` as in `write_color_png`.
pub fn png(dir: &Path, rel: &str, left: [u8; 3], right: [u8; 3]) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    write_color_png(&path, 150, 90, left, right);
}

/// An approved upload at `<approved>/<rel>`; returns its stored `rel_path`
/// (`UPLOAD_PREFIX` + `rel`).
pub fn approved_png(e: &Env, rel: &str, left: [u8; 3], right: [u8; 3]) -> String {
    png(&e.approved(), rel, left, right);
    format!("{UPLOAD_PREFIX}{rel}")
}

pub fn jpeg_bytes(color: [u8; 3]) -> Vec<u8> {
    let (w, h) = (150u32, 90u32);
    let raw: Vec<u8> = (0..w * h).flat_map(|_| color).collect();
    let img = RgbImage::from_raw(w, h, raw).unwrap();
    pf_imaging::encode_jpeg(&img, 95).unwrap()
}

pub async fn wait_state(mgr: &IndexManager, event: EventId, want: IndexState) -> IndexStatus {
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

pub async fn wait_done(mgr: &IndexManager, event: EventId) -> IndexStatus {
    wait_state(mgr, event, IndexState::Done).await
}

/// Starts indexing and waits for `Done`.
pub async fn index(e: &Env) -> IndexStatus {
    e.mgr.start(e.event).unwrap();
    wait_done(&e.mgr, e.event).await
}

pub async fn wait_rebuild(e: &Env, want: RebuildState) -> RebuildStatus {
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

/// Polls the backfill until it reaches `want` (20 s); panics on an unexpected `Error`.
pub async fn wait_analysis(e: &Env, want: RebuildState) -> RebuildStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let s = e.mgr.analysis_status(e.event);
        if s.state == want {
            return s;
        }
        assert!(
            want == RebuildState::Error || s.state != RebuildState::Error,
            "analysis failed: {s:?}"
        );
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {want:?}; last status {s:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Polls `cond` every 5 ms for up to 10 s.
pub async fn wait_until(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

pub fn photo_count(e: &Env) -> u32 {
    e.store.event_counts(e.event).unwrap().photos
}

pub fn error_count(e: &Env) -> usize {
    e.store.list_index_errors(e.event).unwrap().len()
}

/// `(id, rel_path)` of every indexed photo, sorted by path.
pub fn photo_paths(e: &Env) -> Vec<(PhotoId, String)> {
    e.store
        .list_photo_files(e.event)
        .unwrap()
        .into_iter()
        .map(|p| (p.id, p.rel_path))
        .collect()
}

pub fn photo_id(e: &Env, rel: &str) -> PhotoId {
    photo_paths(e)
        .into_iter()
        .find(|(_, r)| r == rel)
        .unwrap_or_else(|| panic!("{rel} not indexed"))
        .0
}

pub fn index_len(e: &Env) -> usize {
    e.registry.get(e.event).map_or(0, |i| i.read().len())
}

pub fn one_hot(i: usize) -> Vec<f32> {
    let mut v = vec![0.0; EMBED_DIM];
    v[i] = 1.0;
    v
}

/// Denies everyone read access to `dir` (undone by [`allow_read`]). Returns `false` when the
/// test runs with privileges that bypass it (e.g. root): then access is restored and there is
/// nothing to test.
pub fn deny_read(dir: &Path) -> bool {
    #[cfg(windows)]
    let ok = std::process::Command::new("icacls")
        .arg(dir)
        .args(["/deny", "*S-1-1-0:(OI)(CI)(RX)"])
        .output()
        .unwrap()
        .status
        .success();
    #[cfg(unix)]
    let ok = {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o000)).is_ok()
    };
    assert!(ok, "could not deny access to {}", dir.display());
    if fs::read_dir(dir).is_ok() {
        allow_read(dir);
        return false;
    }
    true
}

pub fn allow_read(dir: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("icacls")
        .arg(dir)
        .args(["/remove:d", "*S-1-1-0"])
        .output();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    }
}
