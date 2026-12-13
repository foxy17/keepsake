//! Background model loading and its progress (`GET /admin/api/models`).
//!
//! `Missing` → `Downloading` (only when a file is absent) → `Loading` → `Ready`; any failure
//! ends in `Error` with the message and the server keeps running without face search.
//!
//! The extra models (eyes, quality, smile) follow the same states in their own tracker, but
//! only while the owner has them switched on: [`load_extras`] and [`unload_extras`]. Indexing
//! never waits on them; without them the signals they give are left empty.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use pf_core::api::{DetectorModel, ModelFileStatus, ModelsState, ModelsStatus};
use pf_core::fake::{FakeAnalyzer, FakeGrader};
use pf_core::models::{EXTRA, RemoteFile};
use pf_core::{AnalyzerSlot, FaceAnalyzer, FaceGrader, GraderSlot};
use pf_inference::{
    EngineConfig, FaceEngine, Grader, ensure_extras, ensure_models, extras_present, models_present,
};

/// Shared, cheaply readable model status.
///
/// The extra models use a second tracker whose loads can be cancelled: [`ModelsTracker::reset`]
/// starts a new generation, and a load started in an older one changes nothing when it ends.
pub struct ModelsTracker {
    inner: Mutex<Inner>,
    /// Held while a load downloads or opens files, so two loads never write the same file.
    work: Mutex<()>,
    /// Held by whoever writes the on/off setting and then starts or stops the load, so the
    /// last writer wins for both (see [`ModelsTracker::switch_lock`]).
    switch: tokio::sync::Mutex<()>,
}

struct Inner {
    status: ModelsStatus,
    generation: u64,
}

impl Inner {
    /// `Missing`, and a new generation so a running load's reports are ignored.
    fn forget_load(&mut self) {
        reset_status(&mut self.status);
        self.generation += 1;
    }
}

impl Default for ModelsTracker {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                status: ModelsStatus {
                    state: ModelsState::Missing,
                    files: Vec::new(),
                    provider: None,
                    error: None,
                    extras: None,
                },
                generation: 0,
            }),
            work: Mutex::new(()),
            switch: tokio::sync::Mutex::new(()),
        }
    }
}

impl ModelsTracker {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> ModelsStatus {
        self.lock().status.clone()
    }

    pub fn set_state(&self, s: ModelsState) {
        self.lock().status.state = s;
    }

    /// Download progress of one file (added on first report).
    pub fn set_file(&self, name: &str, done: u64, total: u64) {
        set_file(&mut self.lock().status, name, done, total);
    }

    pub(crate) fn ready(&self, provider: &str) {
        let mut inner = self.lock();
        inner.status.provider = Some(provider.to_owned());
        inner.status.error = None;
        inner.status.state = ModelsState::Ready;
    }

    /// Sets state `Error` with `message`.
    pub fn set_error(&self, message: String) {
        let st = &mut self.lock().status;
        st.state = ModelsState::Error;
        st.error = Some(message);
    }

    /// Back to `Missing` with no files and no error. A load still running is forgotten: what
    /// it reports from now on is ignored.
    pub fn reset(&self) {
        self.lock().forget_load();
    }

    /// Serialises "store the on/off setting, then load or unload": hold it across both.
    pub async fn switch_lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.switch.lock().await
    }

    /// Starts a load: `None` if one is already downloading or loading, or the models are ready.
    /// Otherwise sets `Loading` (so the next status read shows it at once) and returns the
    /// generation the load reports under.
    fn begin(&self) -> Option<u64> {
        let mut inner = self.lock();
        if matches!(
            inner.status.state,
            ModelsState::Downloading | ModelsState::Loading | ModelsState::Ready
        ) {
            return None;
        }
        reset_status(&mut inner.status);
        inner.status.state = ModelsState::Loading;
        Some(inner.generation)
    }

    /// Runs `f` on the status if the load of `generation` is still the current one.
    fn update(&self, generation: u64, f: impl FnOnce(&mut ModelsStatus)) {
        let mut inner = self.lock();
        if inner.generation == generation {
            f(&mut inner.status);
        }
    }
}

fn reset_status(st: &mut ModelsStatus) {
    st.state = ModelsState::Missing;
    st.files.clear();
    st.provider = None;
    st.error = None;
}

fn set_file(st: &mut ModelsStatus, name: &str, done: u64, total: u64) {
    match st.files.iter_mut().find(|f| f.name == name) {
        Some(f) => {
            f.done = done;
            f.total = total;
        }
        None => st.files.push(ModelFileStatus {
            name: name.to_string(),
            done,
            total,
        }),
    }
}

/// Inputs of [`load_models`].
pub struct ModelsJob {
    pub slot: AnalyzerSlot,
    pub tracker: Arc<ModelsTracker>,
    pub models_dir: PathBuf,
    /// Put `FakeAnalyzer` in the slot instead of loading real models.
    pub fake: bool,
    pub detector: DetectorModel,
    pub use_directml: bool,
    /// ONNX Runtime intra-op threads.
    pub threads: usize,
}

pub(crate) async fn prepare_analyzer(
    cfg: EngineConfig,
    fake: bool,
    progress: Option<Arc<ModelsTracker>>,
) -> Result<(Arc<dyn FaceAnalyzer>, &'static str), String> {
    if fake {
        return Ok((Arc::new(FakeAnalyzer), "fake"));
    }
    tokio::task::spawn_blocking(move || {
        if !models_present(&cfg.models_dir, cfg.detector) {
            if let Some(t) = &progress {
                t.set_state(ModelsState::Downloading);
            }
            ensure_models(&cfg.models_dir, cfg.detector, &mut |name, done, total| {
                if let Some(t) = &progress {
                    t.set_file(name, done, total.unwrap_or(0));
                }
            })?;
        }
        if let Some(t) = &progress {
            t.set_state(ModelsState::Loading);
        }
        let engine = FaceEngine::load(&cfg)?;
        let provider = engine.provider().as_str();
        pf_core::Result::Ok((Arc::new(engine) as Arc<dyn FaceAnalyzer>, provider))
    })
    .await
    .map_err(|e| format!("Model loading failed: {e}"))?
    .map_err(|e| e.to_string())
}

pub async fn load_models(job: ModelsJob) {
    let _switch = job.tracker.switch_lock().await;
    if job.slot.get().is_some() {
        return;
    }
    let cfg = EngineConfig {
        models_dir: job.models_dir,
        detector: job.detector,
        use_directml: job.use_directml,
        intra_threads: job.threads.max(1),
    };
    match prepare_analyzer(cfg, job.fake, Some(job.tracker.clone())).await {
        Ok((analyzer, provider)) => {
            job.slot.set(analyzer);
            job.tracker.ready(provider);
            tracing::info!("face models ready");
        }
        Err(error) => {
            tracing::error!("face models unavailable: {error}");
            job.tracker.set_error(error);
        }
    }
}

pub(crate) async fn prepare_grader(
    dir: PathBuf,
    threads: usize,
    fake: bool,
) -> Result<Arc<dyn FaceGrader>, String> {
    if fake {
        return Ok(Arc::new(FakeGrader));
    }
    tokio::task::spawn_blocking(move || Grader::load(&dir, threads))
        .await
        .map_err(|e| format!("Extra model loading failed: {e}"))?
        .map(|g| Arc::new(g) as Arc<dyn FaceGrader>)
        .map_err(|e| e.to_string())
}

/// Inputs of [`load_extras`].
pub struct ExtrasJob {
    pub slot: GraderSlot,
    pub tracker: Arc<ModelsTracker>,
    pub models_dir: PathBuf,
    /// Put `FakeGrader` in the slot instead of downloading and loading the real models.
    pub fake: bool,
    /// ONNX Runtime intra-op threads.
    pub threads: usize,
}

/// Downloads (if needed) and loads the extra models into the slot. Never fails: errors end in
/// the tracker.
///
/// Claims the tracker when called, not when first polled, so `tokio::spawn(load_extras(..))`
/// shows `Loading` at once and a second call meanwhile does nothing. Does nothing while the
/// tracker is `Downloading`, `Loading` or `Ready`. If [`unload_extras`] runs before it ends, the
/// downloaded files stay and the slot stays empty.
pub fn load_extras(job: ExtrasJob) -> impl Future<Output = ()> + Send + 'static {
    load_extras_with(
        job,
        |dir: &Path, progress: &mut dyn FnMut(&str, u64, Option<u64>)| ensure_extras(dir, progress),
    )
}

/// [`load_extras`] with the download step passed in (tests pass one that fails).
pub fn load_extras_with(
    job: ExtrasJob,
    ensure: impl FnOnce(&Path, &mut dyn FnMut(&str, u64, Option<u64>)) -> pf_core::Result<()>
    + Send
    + 'static,
) -> impl Future<Output = ()> + Send + 'static {
    let generation = job.tracker.begin();
    async move {
        let Some(generation) = generation else {
            return;
        };
        let ExtrasJob {
            slot,
            tracker,
            models_dir,
            fake,
            threads,
        } = job;
        let result = if fake {
            Ok(Ok(Arc::new(FakeGrader) as Arc<dyn FaceGrader>))
        } else {
            let t = tracker.clone();
            tokio::task::spawn_blocking(move || -> pf_core::Result<Arc<dyn FaceGrader>> {
                let _work = t.work.lock().unwrap_or_else(|e| e.into_inner());
                if !extras_present(&models_dir) {
                    t.update(generation, |st| {
                        st.state = ModelsState::Downloading;
                        // Files already here count as done, so the total adds up.
                        for f in EXTRA {
                            let size = f.size.unwrap_or(0);
                            let done = if file_present(&models_dir, f) {
                                size
                            } else {
                                0
                            };
                            set_file(st, f.name, done, size);
                        }
                    });
                    ensure(&models_dir, &mut |name, done, total| {
                        t.update(generation, |st| {
                            set_file(st, name, done, total.unwrap_or(0));
                        });
                    })?;
                }
                t.update(generation, |st| st.state = ModelsState::Loading);
                match Grader::load(&models_dir, threads.max(1)) {
                    Ok(grader) => Ok(Arc::new(grader)),
                    Err(e) => {
                        // A file of the right size can still be damaged: remove the three so
                        // "Try again" downloads them afresh.
                        remove_extra_files(&models_dir);
                        Err(e)
                    }
                }
            })
            .await
        };
        // Under the tracker's lock, so an `unload_extras` either comes first (and this load
        // changes nothing) or empties the slot after it.
        let mut inner = tracker.lock();
        if inner.generation != generation {
            return;
        }
        let st = &mut inner.status;
        match result {
            Ok(Ok(grader)) => {
                *slot.write().unwrap_or_else(|e| e.into_inner()) = Some(grader);
                st.state = ModelsState::Ready;
                tracing::info!("extra photo analysis models ready");
            }
            Ok(Err(e)) => {
                tracing::error!("extra photo analysis models unavailable: {e}");
                st.state = ModelsState::Error;
                st.error = Some(e.to_string());
            }
            Err(e) => {
                tracing::error!("extra model loading panicked: {e}");
                st.state = ModelsState::Error;
                st.error = Some(format!("model loading failed: {e}"));
            }
        }
    }
}

/// True if `file` is in `dir` with its expected size (what `extras_present` checks per file).
fn file_present(dir: &Path, file: &RemoteFile) -> bool {
    std::fs::metadata(dir.join(file.name))
        .is_ok_and(|m| m.is_file() && file.size.is_none_or(|size| m.len() == size))
}

/// Deletes the extra model files from `dir`, and nothing else.
fn remove_extra_files(dir: &Path) {
    for f in EXTRA {
        let path = dir.join(f.name);
        match std::fs::remove_file(&path) {
            Ok(()) => tracing::warn!("removed {} so it is downloaded again", path.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("could not remove {}: {e}", path.display()),
        }
    }
}

/// Empties the slot and sets the tracker back to `Missing`. The downloaded files stay; a load
/// still running ends without filling the slot.
pub fn unload_extras(slot: &GraderSlot, tracker: &ModelsTracker) {
    let mut inner = tracker.lock();
    inner.forget_load();
    *slot.write().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_reports_progress_and_errors() {
        let t = ModelsTracker::default();
        assert_eq!(t.status().state, ModelsState::Missing);
        t.set_state(ModelsState::Downloading);
        t.set_file("a.onnx", 10, 100);
        t.set_file("b.onnx", 0, 50);
        t.set_file("a.onnx", 100, 100);
        let s = t.status();
        assert_eq!(s.state, ModelsState::Downloading);
        let files: Vec<_> = s
            .files
            .iter()
            .map(|f| (f.name.as_str(), f.done, f.total))
            .collect();
        assert_eq!(files, vec![("a.onnx", 100, 100), ("b.onnx", 0, 50)]);
        t.ready("cpu");
        assert_eq!(t.status().provider.as_deref(), Some("cpu"));
        t.set_error("boom".into());
        let s = t.status();
        assert_eq!(s.state, ModelsState::Error);
        assert_eq!(s.error.as_deref(), Some("boom"));
    }

    #[tokio::test]
    async fn fake_analyzer_is_ready_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let slot: AnalyzerSlot = Default::default();
        let tracker = Arc::new(ModelsTracker::default());
        load_models(ModelsJob {
            slot: slot.clone(),
            tracker: tracker.clone(),
            models_dir: dir.path().join("models"),
            fake: true,
            detector: DetectorModel::Scrfd10g,
            use_directml: false,
            threads: 1,
        })
        .await;
        assert!(slot.get().is_some());
        assert_eq!(tracker.status().state, ModelsState::Ready);
        assert!(
            !dir.path().join("models").exists(),
            "fake mode downloads nothing"
        );
    }

    #[tokio::test]
    async fn load_failure_is_reported_not_fatal() {
        // A models dir that is a file: the download cannot create it, so the task ends in Error.
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("models");
        std::fs::write(&blocker, b"not a dir").unwrap();
        let slot: AnalyzerSlot = Default::default();
        let tracker = Arc::new(ModelsTracker::default());
        load_models(ModelsJob {
            slot: slot.clone(),
            tracker: tracker.clone(),
            models_dir: blocker,
            fake: false,
            detector: DetectorModel::Scrfd10g,
            use_directml: false,
            threads: 1,
        })
        .await;
        assert!(slot.get().is_none());
        let s = tracker.status();
        assert_eq!(s.state, ModelsState::Error);
        assert!(s.error.is_some());
    }

    fn extras_job(
        slot: &GraderSlot,
        tracker: &Arc<ModelsTracker>,
        dir: PathBuf,
        fake: bool,
    ) -> ExtrasJob {
        ExtrasJob {
            slot: slot.clone(),
            tracker: tracker.clone(),
            models_dir: dir,
            fake,
            threads: 1,
        }
    }

    fn graded(slot: &GraderSlot) -> Option<Arc<dyn pf_core::FaceGrader>> {
        slot.read().unwrap().clone()
    }

    #[tokio::test]
    async fn fake_extras_fill_the_slot() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models");
        let slot = GraderSlot::default();
        let tracker = Arc::new(ModelsTracker::default());
        load_extras(extras_job(&slot, &tracker, models.clone(), true)).await;
        assert!(graded(&slot).is_some());
        assert_eq!(tracker.status().state, ModelsState::Ready);
        assert!(!models.exists(), "fake mode downloads nothing");
    }

    #[tokio::test]
    async fn switching_off_empties_the_slot() {
        let dir = tempfile::tempdir().unwrap();
        let slot = GraderSlot::default();
        let tracker = Arc::new(ModelsTracker::default());
        load_extras(extras_job(&slot, &tracker, dir.path().join("models"), true)).await;
        assert!(graded(&slot).is_some());
        unload_extras(&slot, &tracker);
        assert!(graded(&slot).is_none());
        let s = tracker.status();
        assert_eq!(s.state, ModelsState::Missing);
        assert!(s.files.is_empty() && s.error.is_none());
    }

    #[tokio::test]
    async fn a_failed_download_leaves_indexing_working() {
        let app = crate::testing::test_app().await;
        let job = ExtrasJob {
            slot: app.state.grader.clone(),
            tracker: app.state.extras.clone(),
            models_dir: app.state.cfg.models_dir.clone(),
            fake: false,
            threads: 1,
        };
        load_extras_with(
            job,
            |_dir: &Path, _progress: &mut dyn FnMut(&str, u64, Option<u64>)| {
                Err(pf_core::Error::Net(
                    "2d106det.onnx: sha256 mismatch: expected a, got b".into(),
                ))
            },
        )
        .await;
        let s = app.state.extras.status();
        assert_eq!(s.state, ModelsState::Error);
        assert_eq!(
            s.error.as_deref(),
            Some("network error: 2d106det.onnx: sha256 mismatch: expected a, got b")
        );
        assert!(graded(&app.state.grader).is_none());

        // Indexing does not wait on the extra models: it runs to the end without them.
        let event = app.seed_event("Failed Extras", "pw-12345", &[]).await;
        let folder = std::path::Path::new(&event.photo_dir);
        pf_core::testing::write_color_png(folder.join("a.png"), 300, 200, [200, 40, 40], [0, 0, 0]);
        pf_core::testing::write_color_png(
            folder.join("b.png"),
            300,
            200,
            [40, 200, 40],
            [40, 40, 200],
        );
        app.state.indexer.start(event.id).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let st = app.state.indexer.status(event.id);
            if st.state == pf_core::api::IndexState::Done {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "indexing never finished: {st:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let counts = app.state.store.event_counts(event.id).unwrap();
        assert_eq!(counts.photos, 2);
        assert_eq!(app.state.extras.status().state, ModelsState::Error);
    }

    #[tokio::test]
    async fn progress_is_reported_per_file() {
        let dir = tempfile::tempdir().unwrap();
        let slot = GraderSlot::default();
        let tracker = Arc::new(ModelsTracker::default());
        let job = extras_job(&slot, &tracker, dir.path().join("models"), false);
        load_extras_with(
            job,
            |_dir: &Path, progress: &mut dyn FnMut(&str, u64, Option<u64>)| {
                progress("a.onnx", 5, Some(10));
                Ok(())
            },
        )
        .await;
        let files: Vec<_> = tracker
            .status()
            .files
            .iter()
            .map(|f| (f.name.clone(), f.done, f.total))
            .collect();
        assert!(files.contains(&("a.onnx".to_string(), 5, 10)), "{files:?}");
        // The files never arrived, so loading them fails and says so.
        assert_eq!(tracker.status().state, ModelsState::Error);
        assert!(graded(&slot).is_none());
    }

    #[tokio::test]
    async fn switching_off_during_a_download_keeps_the_slot_empty() {
        let dir = tempfile::tempdir().unwrap();
        let slot = GraderSlot::default();
        let tracker = Arc::new(ModelsTracker::default());
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let job = extras_job(&slot, &tracker, dir.path().join("models"), false);
        let load = tokio::spawn(load_extras_with(
            job,
            move |_dir: &Path, progress: &mut dyn FnMut(&str, u64, Option<u64>)| {
                progress("a.onnx", 1, Some(10));
                started_tx.send(()).unwrap();
                go_rx.recv().unwrap();
                progress("a.onnx", 10, Some(10));
                Err(pf_core::Error::Net("cut off".into()))
            },
        ));
        tokio::task::spawn_blocking(move || started_rx.recv().unwrap())
            .await
            .unwrap();
        assert_eq!(tracker.status().state, ModelsState::Downloading);
        unload_extras(&slot, &tracker);
        go_tx.send(()).unwrap();
        load.await.unwrap();
        let s = tracker.status();
        assert_eq!(
            s.state,
            ModelsState::Missing,
            "the old load reports nothing"
        );
        assert!(s.files.is_empty() && s.error.is_none());
        assert!(graded(&slot).is_none());

        // Switched on again, a new load runs.
        load_extras(extras_job(&slot, &tracker, dir.path().join("models"), true)).await;
        assert_eq!(tracker.status().state, ModelsState::Ready);
        assert!(graded(&slot).is_some());
    }

    #[tokio::test]
    async fn files_already_here_count_as_done() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models");
        std::fs::create_dir_all(&models).unwrap();
        let first = EXTRA[0];
        let size = first.size.unwrap();
        std::fs::write(models.join(first.name), vec![0u8; size as usize]).unwrap();
        let slot = GraderSlot::default();
        let tracker = Arc::new(ModelsTracker::default());
        let job = extras_job(&slot, &tracker, models, false);
        load_extras_with(
            job,
            |_dir: &Path, _progress: &mut dyn FnMut(&str, u64, Option<u64>)| {
                Err(pf_core::Error::Net("offline".into()))
            },
        )
        .await;
        let files = tracker.status().files;
        let done: u64 = files.iter().map(|f| f.done).sum();
        let total: u64 = files.iter().map(|f| f.total).sum();
        assert_eq!(done, size, "the file already here counts: {files:?}");
        assert_eq!(total, pf_core::models::extra_total_bytes());
    }

    #[tokio::test]
    async fn a_damaged_model_is_downloaded_again() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models");
        std::fs::create_dir_all(&models).unwrap();
        // Right sizes, wrong bytes: "present", but no model loads from them.
        for f in EXTRA {
            std::fs::write(models.join(f.name), vec![0u8; f.size.unwrap() as usize]).unwrap();
        }
        std::fs::write(models.join("glintr100.onnx"), b"face model").unwrap();
        assert!(extras_present(&models));
        let slot = GraderSlot::default();
        let tracker = Arc::new(ModelsTracker::default());
        let called = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let c = called.clone();
        let job = extras_job(&slot, &tracker, models.clone(), false);
        load_extras_with(
            job,
            move |_dir: &Path, _progress: &mut dyn FnMut(&str, u64, Option<u64>)| {
                c.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(
            !called.load(std::sync::atomic::Ordering::SeqCst),
            "present files are not downloaded"
        );
        let s = tracker.status();
        assert_eq!(s.state, ModelsState::Error);
        assert!(s.error.is_some());
        assert!(graded(&slot).is_none());
        for f in EXTRA {
            assert!(!models.join(f.name).exists(), "{} was kept", f.name);
        }
        assert!(
            models.join("glintr100.onnx").exists(),
            "only the extra models are removed"
        );

        // "Try again" downloads them.
        let c = called.clone();
        let job = extras_job(&slot, &tracker, models.clone(), false);
        load_extras_with(
            job,
            move |_dir: &Path, _progress: &mut dyn FnMut(&str, u64, Option<u64>)| {
                c.store(true, std::sync::atomic::Ordering::SeqCst);
                Err(pf_core::Error::Net("offline".into()))
            },
        )
        .await;
        assert!(called.load(std::sync::atomic::Ordering::SeqCst));
    }
}
