//! `IndexManager`: one background job per event, with start/pause/resume and status, and at
//! most one thumbnail rebuild per event, never alongside that event's indexing job.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use parking_lot::Mutex;
use pf_core::api::{IndexState, IndexStatus, RebuildState, RebuildStatus};
use pf_core::types::EventId;
use pf_core::{Error, FaceAnalyzer, Result};
use pf_store::PhotoFile;
use tokio::task::{JoinHandle, JoinSet};

use crate::progress::Progress;
use crate::rebuild::{self, Rebuild, RebuildCell};
use crate::scan::{self, Scanned};
use crate::worker::{self, Cancel, RunCtx, Transient, Work, blocking, remove_cache_files};
use crate::{IndexerDeps, ensure_index_loaded, full_copy_path};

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

/// Owns the background indexing jobs and thumbnail rebuilds, at most one of each per event.
///
/// Lock order: `jobs`, then `rebuilds`, then a single job or rebuild cell. Starting either kind
/// of job checks the other while holding `jobs`, so two starts arriving together cannot both
/// pass.
pub struct IndexManager {
    deps: IndexerDeps,
    jobs: Mutex<HashMap<EventId, JobCell>>,
    rebuilds: Mutex<HashMap<EventId, RebuildCell>>,
}

impl IndexManager {
    pub fn new(deps: IndexerDeps) -> Arc<Self> {
        Arc::new(Self {
            deps,
            jobs: Mutex::new(HashMap::new()),
            rebuilds: Mutex::new(HashMap::new()),
        })
    }

    /// Starts a background scan + index of `event`; a no-op if one is already running.
    /// `Err(Invalid("models_not_ready"))` if the analyzer slot is empty, `Err(NotFound)` for an
    /// unknown event, `Err(Invalid("rebuild_running"))` while the event's thumbnails are being
    /// rebuilt.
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

        let mut jobs = self.jobs.lock();
        if self
            .rebuild_cell(event)
            .is_some_and(|cell| cell.lock().running)
        {
            return Err(Error::Invalid("rebuild_running".into()));
        }
        let cell = Arc::clone(jobs.entry(event).or_insert_with(|| {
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

    /// Stops the event's indexing job and thumbnail rebuild and waits for them to finish;
    /// call before deleting an event.
    pub async fn forget(&self, event: EventId) {
        let index = self.jobs.lock().remove(&event).and_then(|cell| {
            let mut job = cell.lock();
            job.restart = false;
            job.cancel.cancel();
            job.handle.take()
        });
        let rebuild = self
            .rebuilds
            .lock()
            .remove(&event)
            .and_then(|cell| cell.lock().stop());
        for (what, handle) in [("index job", index), ("thumbnail rebuild", rebuild)] {
            if let Some(handle) = handle
                && let Err(err) = handle.await
            {
                tracing::warn!("{what} for event {event} ended abnormally: {err}");
            }
        }
    }

    /// Starts rebuilding the event's thumbnails and previews in the background; a no-op if one
    /// is already running. `Err(Invalid("indexing_running"))` while the event's indexing job is
    /// running (or still winding down after a pause), `Err(NotFound)` for an unknown event.
    pub fn rebuild(self: &Arc<Self>, event: EventId) -> Result<()> {
        if self.deps.store.get_event(event)?.is_none() {
            return Err(Error::NotFound);
        }
        let jobs = self.jobs.lock();
        if jobs.get(&event).is_some_and(|cell| cell.lock().running) {
            return Err(Error::Invalid("indexing_running".into()));
        }
        let cell = Arc::clone(
            self.rebuilds
                .lock()
                .entry(event)
                .or_insert_with(|| Arc::new(Mutex::new(Rebuild::new()))),
        );
        let mut current = cell.lock();
        if !current.running {
            rebuild::start(&mut current, &cell, &self.deps, event);
        }
        drop(current);
        drop(jobs);
        Ok(())
    }

    /// Asks a running rebuild to stop after the photos it is working on.
    pub fn cancel_rebuild(&self, event: EventId) {
        if let Some(cell) = self.rebuild_cell(event) {
            cell.lock().cancel();
        }
    }

    /// The live or final counts of the event's last rebuild; `Idle` with zeros if there was
    /// none.
    pub fn rebuild_status(&self, event: EventId) -> RebuildStatus {
        match self.rebuild_cell(event) {
            Some(cell) => cell.lock().status(),
            None => RebuildStatus {
                state: RebuildState::Idle,
                total: 0,
                done: 0,
                skipped: 0,
                message: None,
            },
        }
    }

    fn job(&self, event: EventId) -> Option<JobCell> {
        self.jobs.lock().get(&event).cloned()
    }

    fn rebuild_cell(&self, event: EventId) -> Option<RebuildCell> {
        self.rebuilds.lock().get(&event).cloned()
    }

    /// The job task: runs passes until one ends without a pending restart.
    async fn drive(
        self: Arc<Self>,
        event: EventId,
        cell: JobCell,
        analyzer: Arc<dyn FaceAnalyzer>,
    ) {
        let mut guard = StopGuard(Some(Arc::clone(&cell)));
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
            // Final state written: once the lock is released a new job may start on this
            // cell, and the guard must not touch it.
            guard.disarm();
            return;
        }
    }

    /// One pass: scan and diff, apply the guards, drop missing photos, index new and changed
    /// files.
    async fn run_once(
        &self,
        event: EventId,
        cell: &JobCell,
        analyzer: &Arc<dyn FaceAnalyzer>,
        cancel: Arc<Cancel>,
    ) -> Outcome {
        let store = self.deps.store.clone();
        let cache_dir = self.deps.cache_dir.clone();
        let scanned = blocking(move || scan(&store, event, &cache_dir)).await;
        let (dir, scanned) = match scanned {
            Ok(Scan::Ready { dir, scanned }) => (dir, scanned),
            Ok(Scan::Refused { message, indexed }) => {
                cell.lock()
                    .progress
                    .running(indexed, indexed, Instant::now());
                return Outcome::Failed(message);
            }
            Err(err) => return Outcome::Failed(format!("Indexing failed: {err}")),
        };
        let Scanned {
            diff,
            unreadable,
            stale_errors,
        } = scanned;
        let work: VecDeque<Work> = diff
            .new
            .into_iter()
            .map(|file| Work {
                file,
                replaces: None,
            })
            .chain(diff.changed.into_iter().map(|(id, file)| Work {
                file,
                replaces: Some(id),
            }))
            .collect();
        let total = diff.total_files;
        let accounted = total.saturating_sub(u32::try_from(work.len()).unwrap_or(u32::MAX));
        cell.lock()
            .progress
            .running(total, accounted, Instant::now());
        if cancel.is_cancelled() {
            return Outcome::Paused;
        }

        // Only files that are really gone are dropped up front. Changed files keep their
        // current version until the new one is indexed (`insert_photo` swaps them).
        let missing = diff.missing;
        let (store, registry, cache_dir) = (
            self.deps.store.clone(),
            Arc::clone(&self.deps.registry),
            self.deps.cache_dir.clone(),
        );
        let dropped = blocking(move || {
            let index = ensure_index_loaded(&store, &registry, event)?;
            store.delete_index_errors(event, &stale_errors)?;
            if !missing.is_empty() {
                // Index first, then rows, then files: nothing ever points at a deleted file.
                // If the row delete fails the index lacks photos the DB still has; the next
                // rescan finds them missing again and retries.
                index
                    .write()
                    .remove_photos(&missing.iter().copied().collect::<HashSet<_>>());
                store.delete_photos(&missing)?;
                for id in &missing {
                    remove_cache_files(&cache_dir, event, *id);
                }
            }
            Ok(())
        })
        .await;
        if let Err(err) = dropped {
            return Outcome::Failed(format!("Indexing failed: {err}"));
        }

        let mut transient = Transient::default();
        if !work.is_empty() {
            let workers = self.deps.threads.clamp(1, work.len());
            let ctx = Arc::new(RunCtx {
                event,
                dir: dir.clone(),
                store: self.deps.store.clone(),
                registry: Arc::clone(&self.deps.registry),
                gate: Arc::clone(&self.deps.gate),
                cache_dir: self.deps.cache_dir.clone(),
                analyzer: Arc::clone(analyzer),
                cancel,
                queue: Mutex::new(work),
                job: Arc::clone(cell),
                transient: Mutex::default(),
                folder_lost: AtomicBool::new(false),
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
            if ctx.folder_lost.load(Ordering::SeqCst) {
                return Outcome::Failed(format!("Photo folder not found: {}", dir.display()));
            }
            if !ctx.queue.lock().is_empty() {
                return Outcome::Paused;
            }
            transient = std::mem::take(&mut *ctx.transient.lock());
        }

        let mut problems = Vec::new();
        if transient.count > 0 {
            problems.push(format!(
                "{} could not be indexed and will be retried on the next scan (first error: {})",
                plural(transient.count, "photo"),
                transient.first.unwrap_or_default()
            ));
        }
        if unreadable > 0 {
            problems.push(format!(
                "{} in the photo folder could not be read; photos there were kept and will be \
                 checked again on the next scan",
                plural(unreadable, "item")
            ));
        }
        if problems.is_empty() {
            Outcome::Done
        } else {
            Outcome::Failed(problems.join(". "))
        }
    }
}

fn plural(n: u32, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

enum Scan {
    Ready {
        dir: PathBuf,
        scanned: Scanned,
    },
    /// A guard tripped; nothing was changed. `indexed` = photos currently in the index.
    Refused {
        message: String,
        indexed: u32,
    },
}

/// `cache_dir` (thumbnails, previews and JPEG copies) is never listed, even inside the photo
/// folder. A converted photo whose JPEG copy is missing (or empty, as a crash can leave it on a
/// filesystem that commits the rename before the data) is indexed again.
fn scan(store: &pf_store::Store, event: EventId, cache_dir: &Path) -> Result<Scan> {
    let row = store.get_event(event)?.ok_or(Error::NotFound)?;
    let known = store.list_photo_files(event)?;
    let errors = store.list_index_errors(event)?;
    let indexed = u32::try_from(known.len()).unwrap_or(u32::MAX);
    let dir = PathBuf::from(&row.photo_dir);
    let copy_missing = |p: &PhotoFile| {
        p.converted
            && !std::fs::metadata(full_copy_path(cache_dir, event, p.id))
                .is_ok_and(|m| m.is_file() && m.len() > 0)
    };
    let Ok(scanned) = scan::diff(&dir, Some(cache_dir), &known, &errors, &copy_missing) else {
        return Ok(Scan::Refused {
            message: format!("Photo folder not found: {}", row.photo_dir),
            indexed,
        });
    };
    if scanned.diff.total_files == 0 && !known.is_empty() {
        return Ok(Scan::Refused {
            message: "Photo folder is empty; index kept".into(),
            indexed,
        });
    }
    Ok(Scan::Ready { dir, scanned })
}

/// Marks the job stopped if its task ends without reaching a final state (a panic or an abort).
/// Disarmed when the job writes its final state, so it never stops a later job.
struct StopGuard(Option<JobCell>);

impl StopGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        let Some(cell) = self.0.take() else {
            return;
        };
        let mut job = cell.lock();
        if job.running {
            job.running = false;
            job.progress.finish(
                IndexState::Error,
                Some("Indexing stopped unexpectedly".into()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> JobCell {
        let mut progress = Progress::scanning(Instant::now());
        progress.running(3, 0, Instant::now());
        Arc::new(Mutex::new(Job {
            progress,
            running: true,
            restart: false,
            cancel: Arc::default(),
            handle: None,
        }))
    }

    /// A job that wrote its final state and released the cell may still be dropping its guard
    /// when the next job starts on the same cell: that guard must leave the new job alone
    /// (or a rebuild could start alongside it).
    #[test]
    fn a_finished_job_never_stops_the_next_one() {
        let cell = running();
        let mut guard = StopGuard(Some(Arc::clone(&cell)));
        {
            let mut job = cell.lock();
            job.progress.finish(IndexState::Done, None);
            job.running = false;
        }
        guard.disarm();
        // The next job starts before the old task's guard is dropped.
        {
            let mut job = cell.lock();
            job.running = true;
            job.progress = Progress::scanning(Instant::now());
        }
        drop(guard);
        let job = cell.lock();
        assert!(job.running);
        assert_eq!(job.progress.state, IndexState::Scanning);
    }

    #[test]
    fn an_armed_guard_stops_a_job_that_never_finished() {
        let cell = running();
        drop(StopGuard(Some(Arc::clone(&cell))));
        let job = cell.lock();
        assert!(!job.running);
        assert_eq!(job.progress.state, IndexState::Error);
    }
}
