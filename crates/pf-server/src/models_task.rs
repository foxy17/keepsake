//! Background model loading and its progress (`GET /admin/api/models`).
//!
//! `Missing` → `Downloading` (only when a file is absent) → `Loading` → `Ready`; any failure
//! ends in `Error` with the message and the server keeps running without face search.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use pf_core::api::{DetectorModel, ModelFileStatus, ModelsState, ModelsStatus};
use pf_core::fake::FakeAnalyzer;
use pf_core::{AnalyzerSlot, FaceAnalyzer};
use pf_inference::{EngineConfig, FaceEngine, ensure_models, models_present};

/// Shared, cheaply readable model status.
pub struct ModelsTracker {
    status: Mutex<ModelsStatus>,
}

impl Default for ModelsTracker {
    fn default() -> Self {
        Self {
            status: Mutex::new(ModelsStatus {
                state: ModelsState::Missing,
                files: Vec::new(),
                provider: None,
                error: None,
                extras: None,
            }),
        }
    }
}

impl ModelsTracker {
    fn lock(&self) -> MutexGuard<'_, ModelsStatus> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> ModelsStatus {
        self.lock().clone()
    }

    pub fn set_state(&self, s: ModelsState) {
        self.lock().state = s;
    }

    /// Download progress of one file (added on first report).
    pub fn set_file(&self, name: &str, done: u64, total: u64) {
        let mut st = self.lock();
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

    pub fn set_provider(&self, p: &str) {
        self.lock().provider = Some(p.to_string());
    }

    /// Sets state `Error` with `message`.
    pub fn set_error(&self, message: String) {
        let mut st = self.lock();
        st.state = ModelsState::Error;
        st.error = Some(message);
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

/// Downloads (if needed) and loads the face models into the slot, reporting into the tracker.
/// Never fails: errors end up in the tracker.
pub async fn load_models(job: ModelsJob) {
    let ModelsJob {
        slot,
        tracker,
        models_dir,
        fake,
        detector,
        use_directml,
        threads,
    } = job;
    if fake {
        let _ = slot.set(Arc::new(FakeAnalyzer) as Arc<dyn FaceAnalyzer>);
        tracker.set_provider("fake");
        tracker.set_state(ModelsState::Ready);
        return;
    }
    let t = tracker.clone();
    let result = tokio::task::spawn_blocking(move || -> pf_core::Result<Arc<dyn FaceAnalyzer>> {
        if !models_present(&models_dir, detector) {
            t.set_state(ModelsState::Downloading);
            ensure_models(&models_dir, detector, &mut |name, done, total| {
                t.set_file(name, done, total.unwrap_or(0));
            })?;
        }
        t.set_state(ModelsState::Loading);
        let engine = FaceEngine::load(&EngineConfig {
            models_dir,
            detector,
            use_directml,
            intra_threads: threads.max(1),
        })?;
        t.set_provider(engine.provider().as_str());
        Ok(Arc::new(engine))
    })
    .await;
    match result {
        Ok(Ok(analyzer)) => {
            let _ = slot.set(analyzer);
            tracker.set_state(ModelsState::Ready);
            tracing::info!("face models ready");
        }
        Ok(Err(e)) => {
            tracing::error!("face models unavailable: {e}");
            tracker.set_error(e.to_string());
        }
        Err(e) => {
            tracing::error!("model loading panicked: {e}");
            tracker.set_error(format!("model loading failed: {e}"));
        }
    }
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
        t.set_provider("cpu");
        t.set_state(ModelsState::Ready);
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
}
