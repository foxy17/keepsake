//! `IndexManager`: one background job per event, with start/pause/resume and status.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use pf_core::api::{IndexState, IndexStatus};
use pf_core::types::{EventId, PhotoId};
use pf_core::{Error, FaceAnalyzer, Result};
use tokio::task::{JoinHandle, JoinSet};

use crate::progress::Progress;
use crate::worker::{self, Cancel, RunCtx, blocking, remove_cache_files};
use crate::{IndexerDeps, ScanDiff, ensure_index_loaded, scan_diff};

/// State of one event's job, shared by the manager, the job task and its workers.
pub(crate) struct Job {
    pub progress: Progress,
    /// A job task exists and has not reached its final state yet.
    running: bool,
    /// `start` arrived while a paused run was still winding down: run again instead of pausing.
    restart: bool,
    cancel: Arc<Cancel>,
    handle: Option<JoinHandle<()>>,
}

pub(crate) type JobCell = Arc<Mutex<Job>>;

/// How one pass over the folder ended.
enum Outcome {
    Done,
    Paused,
    Failed(String),
}

/// Owns the background indexing jobs, at most one per event.
pub struct IndexManager {
    deps: IndexerDeps,
    jobs: Mutex<HashMap<EventId, JobCell>>,
}

impl IndexManager {
    pub fn new(deps: IndexerDeps) -> Arc<Self> {
        Arc::new(Self {
            deps,
            jobs: Mutex::new(HashMap::new()),
        })
    }

    /// Starts a background scan + index of `event`; a no-op if one is already running.
    /// `Err(Invalid("models_not_ready"))` if the analyzer slot is empty, `Err(NotFound)` for an
    /// unknown event.
    pub fn start(self: &Arc<Self>, event: EventId) -> Result<()> {
        let analyzer = self
            .deps
            .analyzer
            .get()
            .cloned()
            .ok_or_else(|| Error::Invalid("models_not_ready".into()))?;
        if self.deps.store.get_event(event)?.is_none() {
            return Err(Error::NotFound);
        }

        let cell = Arc::clone(self.jobs.lock().entry(event).or_insert_with(|| {
            Arc::new(Mutex::new(Job {
                progress: Progress::scanning(Instant::now()),
                running: false,
                restart: false,
                cancel: Arc::default(),
                handle: None,
            }))
        }));
        let mut job = cell.lock();
        if job.running {
            if job.cancel.is_cancelled() {
                job.restart = true;
            }
            return Ok(());
        }
        job.running = true;
        job.restart = false;
        job.cancel = Arc::default();
        job.progress = Progress::scanning(Instant::now());
        let mgr = Arc::clone(self);
        let task_cell = Arc::clone(&cell);
        job.handle = Some(tokio::spawn(async move {
            mgr.drive(event, task_cell, analyzer).await;
        }));
        Ok(())
    }

    /// Asks the event's workers to finish their current photo, then stop.
    pub fn pause(&self, event: EventId) {
        let Some(cell) = self.job(event) else {
            return;
        };
        let mut job = cell.lock();
        if job.running {
            job.restart = false;
            job.cancel.cancel();
        }
    }

    pub fn status(&self, event: EventId) -> IndexStatus {
        let counts = self.deps.store.event_counts(event).unwrap_or_default();
        let errors = self
            .deps
            .store
            .list_index_errors(event)
            .map_or(0, |e| u32::try_from(e.len()).unwrap_or(u32::MAX));
        match self.job(event) {
            Some(cell) => cell
                .lock()
                .progress
                .snapshot(counts.faces, errors, Instant::now()),
            None => IndexStatus {
                state: IndexState::Idle,
                total: counts.photos,
                done: counts.photos,
                faces: counts.faces,
                errors,
                photos_per_sec: 0.0,
                eta_secs: None,
                message: None,
            },
        }
    }

    /// Stops the event's job and waits for it to finish; call before deleting an event.
    pub async fn forget(&self, event: EventId) {
        let Some(cell) = self.jobs.lock().remove(&event) else {
            return;
        };
        let handle = {
            let mut job = cell.lock();
            job.restart = false;
            job.cancel.cancel();
            job.handle.take()
        };
        if let Some(handle) = handle
            && let Err(err) = handle.await
        {
            tracing::warn!("index job for event {event} ended abnormally: {err}");
        }
    }

    fn job(&self, event: EventId) -> Option<JobCell> {
        self.jobs.lock().get(&event).cloned()
    }

    /// The job task: runs passes until one ends without a pending restart.
    async fn drive(
        self: Arc<Self>,
        event: EventId,
        cell: JobCell,
        analyzer: Arc<dyn FaceAnalyzer>,
    ) {
        let _guard = StopGuard(Arc::clone(&cell));
        loop {
            let cancel = Arc::clone(&cell.lock().cancel);
            let outcome = self.run_once(event, &cell, &analyzer, cancel).await;
            let mut job = cell.lock();
            if job.restart {
                job.restart = false;
                job.cancel = Arc::default();
                job.progress = Progress::scanning(Instant::now());
                continue;
            }
            match outcome {
                Outcome::Done => job.progress.finish(IndexState::Done, None),
                Outcome::Paused => job.progress.finish(IndexState::Paused, None),
                Outcome::Failed(msg) => {
                    tracing::warn!("indexing event {event} stopped: {msg}");
                    job.progress.finish(IndexState::Error, Some(msg));
                }
            }
            job.running = false;
            return;
        }
    }

    /// One pass: scan and diff, apply the guards, drop stale photos, index the rest.
    async fn run_once(
        &self,
        event: EventId,
        cell: &JobCell,
        analyzer: &Arc<dyn FaceAnalyzer>,
        cancel: Arc<Cancel>,
    ) -> Outcome {
        let store = self.deps.store.clone();
        let scanned = blocking(move || scan(&store, event)).await;
        let (dir, diff) = match scanned {
            Ok(Scan::Ready { dir, diff }) => (dir, diff),
            Ok(Scan::Refused { message, indexed }) => {
                cell.lock()
                    .progress
                    .running(indexed, indexed, Instant::now());
                return Outcome::Failed(message);
            }
            Err(err) => return Outcome::Failed(format!("Indexing failed: {err}")),
        };
        let work: VecDeque<_> = diff
            .new
            .iter()
            .cloned()
            .chain(diff.changed.iter().map(|(_, f)| f.clone()))
            .collect();
        let total = diff.total_files;
        let accounted = total.saturating_sub(u32::try_from(work.len()).unwrap_or(u32::MAX));
        cell.lock()
            .progress
            .running(total, accounted, Instant::now());
        if cancel.is_cancelled() {
            return Outcome::Paused;
        }

        let stale: Vec<PhotoId> = diff
            .missing
            .iter()
            .copied()
            .chain(diff.changed.iter().map(|(id, _)| *id))
            .collect();
        let (store, registry, cache_dir) = (
            self.deps.store.clone(),
            Arc::clone(&self.deps.registry),
            self.deps.cache_dir.clone(),
        );
        let dropped = blocking(move || {
            let index = ensure_index_loaded(&store, &registry, event)?;
            if !stale.is_empty() {
                // Index first, then rows, then files: nothing ever points at a deleted file.
                index
                    .write()
                    .remove_photos(&stale.iter().copied().collect::<HashSet<_>>());
                store.delete_photos(&stale)?;
                for id in &stale {
                    remove_cache_files(&cache_dir, event, *id);
                }
            }
            Ok(())
        })
        .await;
        if let Err(err) = dropped {
            return Outcome::Failed(format!("Indexing failed: {err}"));
        }
        if work.is_empty() {
            return Outcome::Done;
        }

        let workers = self.deps.threads.clamp(1, work.len());
        let ctx = Arc::new(RunCtx {
            event,
            dir,
            store: self.deps.store.clone(),
            registry: Arc::clone(&self.deps.registry),
            gate: Arc::clone(&self.deps.gate),
            cache_dir: self.deps.cache_dir.clone(),
            analyzer: Arc::clone(analyzer),
            cancel,
            queue: Mutex::new(work),
            job: Arc::clone(cell),
        });
        let mut set = JoinSet::new();
        for _ in 0..workers {
            set.spawn(worker::run(Arc::clone(&ctx)));
        }
        while let Some(res) = set.join_next().await {
            if let Err(err) = res {
                tracing::warn!("an index worker for event {event} failed: {err}");
            }
        }
        if ctx.queue.lock().is_empty() {
            Outcome::Done
        } else {
            Outcome::Paused
        }
    }
}

enum Scan {
    Ready {
        dir: PathBuf,
        diff: ScanDiff,
    },
    /// A guard tripped; nothing was changed. `indexed` = photos currently in the index.
    Refused {
        message: String,
        indexed: u32,
    },
}

fn scan(store: &pf_store::Store, event: EventId) -> Result<Scan> {
    let row = store.get_event(event)?.ok_or(Error::NotFound)?;
    let known = store.list_photo_files(event)?;
    let errors = store.list_index_errors(event)?;
    let indexed = u32::try_from(known.len()).unwrap_or(u32::MAX);
    let dir = PathBuf::from(&row.photo_dir);
    let Ok(diff) = scan_diff(&dir, &known, &errors) else {
        return Ok(Scan::Refused {
            message: format!("Photo folder not found: {}", row.photo_dir),
            indexed,
        });
    };
    if diff.total_files == 0 && !known.is_empty() {
        return Ok(Scan::Refused {
            message: "Photo folder is empty; index kept".into(),
            indexed,
        });
    }
    Ok(Scan::Ready { dir, diff })
}

/// Marks the job stopped if its task ends without reaching a final state (a panic or an abort).
struct StopGuard(JobCell);

impl Drop for StopGuard {
    fn drop(&mut self) {
        let mut job = self.0.lock();
        if job.running {
            job.running = false;
            job.progress.finish(
                IndexState::Error,
                Some("Indexing stopped unexpectedly".into()),
            );
        }
    }
}
