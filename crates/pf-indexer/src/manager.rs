//! `IndexManager`: one background job per event, with start/pause/resume and status, at most
//! one thumbnail rebuild and at most one backfill ("Analyse photos") per event, and never two
//! of these three running on one event at once.
//!
//! A job indexes two sources: the event's photo folder (read-only), and the guest uploads the
//! owner approved, which live in the data folder and are stored under `UPLOAD_PREFIX`
//! (`pf_core::sources`).
//!
//! After every pass that added or removed a photo, however it ended, the event's bursts are
//! regrouped ([`crate::recompute_cleanup`]), then its people ([`IndexManager::regroup`]). A
//! backfill that analysed a photo regroups both too.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use pf_core::api::{IndexState, IndexStatus, RebuildState, RebuildStatus};
use pf_core::config::UPLOAD_PREFIX;
use pf_core::sources::{approved_dir, is_upload};
use pf_core::types::EventId;
use pf_core::{Error, FaceGrader, Result};
use pf_store::{IndexErrorRow, PhotoFile};
use tokio::task::{JoinHandle, JoinSet};

use crate::analyse;
use crate::people;
use crate::progress::Progress;
use crate::rebuild::{self, Rebuild, RebuildCell};
use crate::scan::{self, Scanned};
use crate::worker::{self, Cancel, RunCtx, Transient, Work, blocking, remove_cache_files};
use crate::{IndexerDeps, ensure_index_loaded, full_copy_path, recompute_cleanup};

/// State of one event's job, shared by the manager, the job task and its workers.
pub(crate) struct Job {
    pub progress: Progress,
    /// A job task exists and has not reached its final state yet.
    running: bool,
    /// `start` arrived while a paused run was still winding down: run again instead of pausing.
    restart: bool,
    /// `start_when_free` arrived while a pass was running: after a pass that ends `Done`, run
    /// one more (it lists the folders again, so it sees files added since the last listing).
    again: bool,
    cancel: Arc<Cancel>,
    handle: Option<JoinHandle<()>>,
}

pub(crate) type JobCell = Arc<Mutex<Job>>;

/// How often a waiter of `start_when_free` tries to start indexing again.
const WAIT_RETRY: Duration = Duration::from_secs(2);

/// The regroup task of one event (`IndexManager::regroup`).
struct RegroupRun {
    /// Tells this task from a later one of the same event (after `forget`).
    id: u64,
    /// `regroup` was called while this one ran: run once more.
    again: bool,
    handle: JoinHandle<()>,
}

/// How one pass over the folder ended.
enum Outcome {
    Done,
    Paused,
    Failed(String),
}

/// Owns the background indexing jobs, thumbnail rebuilds and backfills, at most one of each
/// per event, and at most one of the three running on an event at a time.
///
/// Lock order: `waiters`, then `jobs`, then `rebuilds`, then `analyses`, then a single job,
/// rebuild or backfill cell. Starting any kind of job checks the others while holding `jobs`,
/// so two starts arriving together cannot both pass.
pub struct IndexManager {
    deps: IndexerDeps,
    jobs: Mutex<HashMap<EventId, JobCell>>,
    rebuilds: Mutex<HashMap<EventId, RebuildCell>>,
    /// The backfills; same cell type as the rebuilds.
    analyses: Mutex<HashMap<EventId, RebuildCell>>,
    /// At most one task per event waiting to start indexing (`start_when_free`).
    waiters: Mutex<HashMap<EventId, JoinHandle<()>>>,
    /// The people regroup task of each event that has one. Taken on its own, never with
    /// another lock.
    regroups: Mutex<HashMap<EventId, RegroupRun>>,
    next_regroup: AtomicU64,
    /// Regroups run so far (for tests).
    regroups_run: AtomicU64,
}

impl IndexManager {
    pub fn new(deps: IndexerDeps) -> Arc<Self> {
        Arc::new(Self {
            deps,
            jobs: Mutex::new(HashMap::new()),
            rebuilds: Mutex::new(HashMap::new()),
            analyses: Mutex::new(HashMap::new()),
            waiters: Mutex::new(HashMap::new()),
            regroups: Mutex::new(HashMap::new()),
            next_regroup: AtomicU64::new(0),
            regroups_run: AtomicU64::new(0),
        })
    }

    pub fn set_threads(&self, threads: usize) {
        self.deps.threads.store(threads.max(1), Ordering::Relaxed);
    }

    /// Starts a background scan + index of `event`; a no-op if one is already running.
    /// `Err(Invalid("models_not_ready"))` if the analyzer slot is empty, `Err(NotFound)` for an
    /// unknown event, `Err(Invalid("rebuild_running"))` while the event's thumbnails are being
    /// rebuilt, `Err(Invalid("analysis_running"))` while its photos are being analysed.
    pub fn start(self: &Arc<Self>, event: EventId) -> Result<()> {
        self.launch(event, false)
    }

    /// `start`; with `again`, a running pass is asked for one more pass instead of being left
    /// alone.
    fn launch(self: &Arc<Self>, event: EventId, again: bool) -> Result<()> {
        if self.deps.analyzer.get().is_none() {
            return Err(Error::Invalid("models_not_ready".into()));
        }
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
        if self.running_analysis(event) {
            return Err(Error::Invalid("analysis_running".into()));
        }
        let cell = Arc::clone(jobs.entry(event).or_insert_with(|| {
            Arc::new(Mutex::new(Job {
                progress: Progress::scanning(Instant::now()),
                running: false,
                restart: false,
                again: false,
                cancel: Arc::default(),
                handle: None,
            }))
        }));
        let mut job = cell.lock();
        if job.running {
            if again {
                // Never undoes a pause: `drive` ignores it after a pass that did not finish.
                job.again = true;
            } else if job.cancel.is_cancelled() {
                job.restart = true;
            }
            return Ok(());
        }
        job.running = true;
        job.restart = false;
        job.again = false;
        job.cancel = Arc::default();
        job.progress = Progress::scanning(Instant::now());
        let mgr = Arc::clone(self);
        let task_cell = Arc::clone(&cell);
        job.handle = Some(tokio::spawn(async move {
            mgr.drive(event, task_cell).await;
        }));
        Ok(())
    }

    /// Indexes `event` as soon as nothing else is running on it: starts now, or asks a running
    /// indexing job for one more pass, or waits for a rebuild or a backfill (any job that
    /// refuses indexing with `*_running`) to end, trying again every [`WAIT_RETRY`]. One waiter
    /// per event. Without models, or for an unknown event, the request is logged and dropped:
    /// the next manual start picks the files up.
    pub fn start_when_free(self: &Arc<Self>, event: EventId) {
        match self.launch(event, true) {
            Ok(()) => {}
            Err(Error::Invalid(code)) if code.ends_with("_running") => {
                if let Entry::Vacant(slot) = self.waiters.lock().entry(event) {
                    slot.insert(tokio::spawn(Arc::clone(self).wait_and_start(event)));
                }
            }
            Err(err) => tracing::info!("not indexing event {event} now: {err}"),
        }
    }

    /// True while a `start_when_free` waiter exists for `event`. For tests.
    #[doc(hidden)]
    pub fn waiting(&self, event: EventId) -> bool {
        self.waiters.lock().contains_key(&event)
    }

    /// A waiter: tries to start indexing every [`WAIT_RETRY`] until it starts, or fails for
    /// another reason than a running job, or the waiter is dropped by `forget`. It holds
    /// `waiters` while it tries, so `forget` (which removes it first) never sees a job appear
    /// after it.
    async fn wait_and_start(self: Arc<Self>, event: EventId) {
        loop {
            tokio::time::sleep(WAIT_RETRY).await;
            let mut waiters = self.waiters.lock();
            if !waiters.contains_key(&event) {
                return;
            }
            match self.launch(event, true) {
                Err(Error::Invalid(code)) if code.ends_with("_running") => continue,
                Ok(()) => {}
                Err(err) => tracing::info!("not indexing event {event} after waiting: {err}"),
            }
            waiters.remove(&event);
            return;
        }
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

    /// Stops the event's indexing job, thumbnail rebuild and backfill, waits for them to
    /// finish, then waits for its people regroup (a run asked for after it is dropped); call
    /// before deleting an event.
    pub async fn forget(&self, event: EventId) {
        // The waiter first: once it is gone no new job can appear.
        let waiter = self.waiters.lock().remove(&event);
        if let Some(waiter) = waiter {
            waiter.abort();
            if let Err(err) = waiter.await
                && !err.is_cancelled()
            {
                tracing::warn!("index waiter for event {event} ended abnormally: {err}");
            }
        }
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
        let analysis = self
            .analyses
            .lock()
            .remove(&event)
            .and_then(|cell| cell.lock().stop());
        for (what, handle) in [
            ("index job", index),
            ("thumbnail rebuild", rebuild),
            ("backfill", analysis),
        ] {
            if let Some(handle) = handle
                && let Err(err) = handle.await
            {
                tracing::warn!("{what} for event {event} ended abnormally: {err}");
            }
        }
        // Last: the jobs above may have asked for a regroup as they ended.
        let regroup = self.regroups.lock().remove(&event).map(|r| r.handle);
        if let Some(handle) = regroup
            && let Err(err) = handle.await
        {
            tracing::warn!("people regroup for event {event} ended abnormally: {err}");
        }
    }

    /// Starts rebuilding the event's thumbnails and previews in the background; a no-op if one
    /// is already running. `Err(Invalid("indexing_running"))` while the event's indexing job is
    /// running (or still winding down after a pause), `Err(Invalid("analysis_running"))` while
    /// its photos are being analysed, `Err(NotFound)` for an unknown event.
    pub fn rebuild(self: &Arc<Self>, event: EventId) -> Result<()> {
        if self.deps.store.get_event(event)?.is_none() {
            return Err(Error::NotFound);
        }
        let jobs = self.jobs.lock();
        if jobs.get(&event).is_some_and(|cell| cell.lock().running) {
            return Err(Error::Invalid("indexing_running".into()));
        }
        let mut rebuilds = self.rebuilds.lock();
        if self.running_analysis(event) {
            return Err(Error::Invalid("analysis_running".into()));
        }
        let cell = Arc::clone(
            rebuilds
                .entry(event)
                .or_insert_with(|| Arc::new(Mutex::new(Rebuild::new()))),
        );
        let mut current = cell.lock();
        if !current.running {
            rebuild::start(&mut current, &cell, &self.deps, event);
        }
        drop(current);
        drop(rebuilds);
        drop(jobs);
        Ok(())
    }

    /// Starts the backfill ("Analyse photos") of the event in the background; a no-op if one is
    /// already running. `Err(Invalid("models_not_ready"))` if the analyzer slot is empty,
    /// `Err(NotFound)` for an unknown event, `Err(Invalid("indexing_running"))` while the
    /// event's indexing job is running (or still winding down after a pause),
    /// `Err(Invalid("rebuild_running"))` while its thumbnails are being rebuilt. The extra
    /// models are taken as they are now: when they are loaded, photos that were analysed
    /// without them are analysed again.
    pub fn analyse(self: &Arc<Self>, event: EventId) -> Result<()> {
        let analyzer = self
            .deps
            .analyzer
            .get()
            .ok_or_else(|| Error::Invalid("models_not_ready".into()))?;
        if self.deps.store.get_event(event)?.is_none() {
            return Err(Error::NotFound);
        }
        let grader = self.grader();
        let jobs = self.jobs.lock();
        if jobs.get(&event).is_some_and(|cell| cell.lock().running) {
            return Err(Error::Invalid("indexing_running".into()));
        }
        let rebuilds = self.rebuilds.lock();
        if rebuilds.get(&event).is_some_and(|cell| cell.lock().running) {
            return Err(Error::Invalid("rebuild_running".into()));
        }
        let cell = Arc::clone(
            self.analyses
                .lock()
                .entry(event)
                .or_insert_with(|| Arc::new(Mutex::new(Rebuild::new()))),
        );
        let mut current = cell.lock();
        if !current.running {
            let mgr = Arc::clone(self);
            let regroup = Box::new(move || mgr.regroup(event));
            analyse::start(
                &mut current,
                &cell,
                &self.deps,
                event,
                analyzer,
                grader,
                regroup,
            );
        }
        drop(current);
        drop(rebuilds);
        drop(jobs);
        Ok(())
    }

    /// Asks a running backfill to stop after the photos it is working on.
    pub fn cancel_analysis(&self, event: EventId) {
        if let Some(cell) = self.analysis_cell(event) {
            cell.lock().cancel();
        }
    }

    /// The live or final counts of the event's last backfill; `Idle` with zeros if there was
    /// none.
    pub fn analysis_status(&self, event: EventId) -> RebuildStatus {
        match self.analysis_cell(event) {
            Some(cell) => cell.lock().status(),
            None => idle_status(),
        }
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
            None => idle_status(),
        }
    }

    /// Regroups the event's people in the background. While one runs, another call asks for one
    /// more run after it. One regroup per event at a time, on the blocking pool; nothing is
    /// written while the event's people grouping is off. A failure is logged; the next call
    /// tries again.
    pub fn regroup(self: &Arc<Self>, event: EventId) {
        let mut regroups = self.regroups.lock();
        match regroups.entry(event) {
            Entry::Occupied(mut run) => run.get_mut().again = true,
            Entry::Vacant(slot) => {
                let id = self.next_regroup.fetch_add(1, Ordering::SeqCst);
                let mgr = Arc::clone(self);
                slot.insert(RegroupRun {
                    id,
                    again: false,
                    handle: tokio::spawn(mgr.run_regroups(event, id)),
                });
            }
        }
    }

    /// Whether a regroup of the event's people is running or waiting to run.
    pub fn regrouping(&self, event: EventId) -> bool {
        self.regroups.lock().contains_key(&event)
    }

    /// Regroups this manager has run, over all events. For tests.
    #[doc(hidden)]
    pub fn regroup_runs(&self) -> u64 {
        self.regroups_run.load(Ordering::SeqCst)
    }

    /// The regroup task `id` of `event`: runs until no more run was asked for, or `forget`
    /// dropped it.
    async fn run_regroups(self: Arc<Self>, event: EventId, id: u64) {
        let mut guard = RegroupGuard {
            mgr: &self,
            event,
            id,
            armed: true,
        };
        loop {
            let (store, threads) = (self.deps.store.clone(), self.deps.threads());
            if let Err(err) = blocking(move || people::regroup_once(&store, event, threads)).await {
                tracing::warn!("could not regroup the people of event {event}: {err}");
            }
            self.regroups_run.fetch_add(1, Ordering::SeqCst);
            let mut regroups = self.regroups.lock();
            match regroups.get_mut(&event) {
                Some(run) if run.id == id && run.again => run.again = false,
                Some(run) if run.id == id => {
                    regroups.remove(&event);
                    guard.armed = false;
                    return;
                }
                // Dropped by `forget` (and maybe replaced by a later task).
                _ => {
                    guard.armed = false;
                    return;
                }
            }
        }
    }

    /// The extra models as they are now (a snapshot for one run).
    fn grader(&self) -> Option<Arc<dyn FaceGrader>> {
        match self.deps.grader.read() {
            Ok(slot) => slot.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Regroups the event's bursts on the blocking pool. A failure is logged and changes
    /// nothing else: the next run tries again.
    async fn regroup_bursts(&self, event: EventId) {
        let store = self.deps.store.clone();
        if let Err(err) = blocking(move || recompute_cleanup(&store, event)).await {
            tracing::warn!("could not regroup the bursts of event {event}: {err}");
        }
    }

    fn job(&self, event: EventId) -> Option<JobCell> {
        self.jobs.lock().get(&event).cloned()
    }

    fn rebuild_cell(&self, event: EventId) -> Option<RebuildCell> {
        self.rebuilds.lock().get(&event).cloned()
    }

    fn analysis_cell(&self, event: EventId) -> Option<RebuildCell> {
        self.analyses.lock().get(&event).cloned()
    }

    /// A backfill of `event` is running. Takes `analyses`, then its cell.
    fn running_analysis(&self, event: EventId) -> bool {
        self.analysis_cell(event)
            .is_some_and(|cell| cell.lock().running)
    }

    /// The job task: runs passes until one ends without a pending restart.
    async fn drive(self: Arc<Self>, event: EventId, cell: JobCell) {
        let mut guard = StopGuard(Some(Arc::clone(&cell)));
        loop {
            let cancel = Arc::clone(&cell.lock().cancel);
            let outcome = self.run_once(event, &cell, cancel).await;
            let mut job = cell.lock();
            if job.restart {
                job.restart = false;
                job.again = false;
                job.cancel = Arc::default();
                job.progress = Progress::scanning(Instant::now());
                continue;
            }
            if job.again && matches!(outcome, Outcome::Done) && !job.cancel.is_cancelled() {
                job.again = false;
                job.progress = Progress::scanning(Instant::now());
                continue;
            }
            job.again = false;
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
    /// files, then regroup bursts and people if any photo was added or removed.
    async fn run_once(
        self: &Arc<Self>,
        event: EventId,
        cell: &JobCell,
        cancel: Arc<Cancel>,
    ) -> Outcome {
        let Some(analyzer) = self.deps.analyzer.get() else {
            return Outcome::Failed("Face models are unavailable.".into());
        };
        let threads = self.deps.threads();
        let grader = self.grader();
        let store = self.deps.store.clone();
        let cache_dir = self.deps.cache_dir.clone();
        let uploads_dir = self.deps.uploads_dir.clone();
        let scanned = blocking(move || scan(&store, event, &cache_dir, &uploads_dir)).await;
        let (dir, scanned, bg_face_ratio) = match scanned {
            Ok(Scan::Ready {
                dir,
                scanned,
                bg_face_ratio,
            }) => (dir, scanned, bg_face_ratio),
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
            unreadable_uploads,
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
        let dropping = !missing.is_empty();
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

        let mut changed = dropping;
        let mut stopped = None;
        let mut transient = Transient::default();
        if !work.is_empty() {
            let workers = threads.min(work.len());
            let ctx = Arc::new(RunCtx {
                event,
                dir: dir.clone(),
                uploads_dir: self.deps.uploads_dir.clone(),
                store: self.deps.store.clone(),
                registry: Arc::clone(&self.deps.registry),
                gate: Arc::clone(&self.deps.gate),
                cache_dir: self.deps.cache_dir.clone(),
                analyzer,
                grader,
                bg_face_ratio,
                cancel,
                queue: Mutex::new(work),
                job: Arc::clone(cell),
                transient: Mutex::default(),
                folder_lost: AtomicBool::new(false),
                changed: AtomicBool::new(false),
                people: Mutex::default(),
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
            changed |= ctx.changed.load(Ordering::SeqCst);
            if ctx.folder_lost.load(Ordering::SeqCst) {
                stopped = Some(Outcome::Failed(format!(
                    "Photo folder not found: {}",
                    dir.display()
                )));
            } else if !ctx.queue.lock().is_empty() {
                stopped = Some(Outcome::Paused);
            } else {
                transient = std::mem::take(&mut *ctx.transient.lock());
            }
        }
        if changed {
            self.regroup_bursts(event).await;
            self.regroup(event);
        }
        if let Some(outcome) = stopped {
            return outcome;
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
        if unreadable_uploads > 0 {
            problems.push(
                "Part of the guest uploads folder could not be read; uploaded photos were kept \
                 and will be checked again on the next scan"
                    .into(),
            );
        }
        if problems.is_empty() {
            Outcome::Done
        } else {
            Outcome::Failed(problems.join(". "))
        }
    }
}

/// The status of a rebuild or backfill that never ran.
fn idle_status() -> RebuildStatus {
    RebuildStatus {
        state: RebuildState::Idle,
        total: 0,
        done: 0,
        skipped: 0,
        message: None,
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
        /// The event's background-face ratio when the pass started.
        bg_face_ratio: f32,
    },
    /// A guard tripped; nothing was changed. `indexed` = photos currently in the index.
    Refused { message: String, indexed: u32 },
}

/// Lists the photo folder and the approved uploads and diffs each against the photos and
/// errors of its own source. The guards are judged on the photo folder alone, as before uploads
/// existed. `cache_dir` and `uploads_dir` (the app's own files) are never listed as photo-folder
/// files, even inside it. A converted photo whose JPEG copy is missing (or empty, as a crash can
/// leave it on a filesystem that commits the rename before the data) is indexed again.
fn scan(
    store: &pf_store::Store,
    event: EventId,
    cache_dir: &Path,
    uploads_dir: &Path,
) -> Result<Scan> {
    let row = store.get_event(event)?.ok_or(Error::NotFound)?;
    let (uploads, known): (Vec<PhotoFile>, Vec<PhotoFile>) = store
        .list_photo_files(event)?
        .into_iter()
        .partition(|p| is_upload(&p.rel_path));
    let (upload_errors, errors): (Vec<IndexErrorRow>, Vec<IndexErrorRow>) = store
        .list_index_errors(event)?
        .into_iter()
        .partition(|e| is_upload(&e.rel_path));
    let indexed = u32::try_from(known.len() + uploads.len()).unwrap_or(u32::MAX);
    let dir = PathBuf::from(&row.photo_dir);
    let copy_missing = |p: &PhotoFile| {
        p.converted
            && !std::fs::metadata(full_copy_path(cache_dir, event, p.id))
                .is_ok_and(|m| m.is_file() && m.len() > 0)
    };
    let Ok(listing) = scan::list_files(&dir, &[cache_dir, uploads_dir]) else {
        return Ok(Scan::Refused {
            message: format!("Photo folder not found: {}", row.photo_dir),
            indexed,
        });
    };
    if listing.files.is_empty() && !known.is_empty() {
        return Ok(Scan::Refused {
            message: "Photo folder is empty; index kept".into(),
            indexed,
        });
    }
    let folder = scan::diff_listing(listing, &refs(&known), &refs(&errors), &copy_missing);
    let approved = scan_uploads(
        &approved_dir(uploads_dir, event),
        &refs(&uploads),
        &refs(&upload_errors),
        &copy_missing,
    );
    Ok(Scan::Ready {
        dir,
        scanned: folder.merge(approved),
        bg_face_ratio: row.features.bg_face_ratio,
    })
}

/// The approved uploads folder `approved`, diffed against the upload photos and errors. When it
/// does not exist (nothing approved yet) or cannot be read, nothing is listed and no upload is
/// reported missing, as for an unreadable part of the photo folder. Unreadable items are
/// counted in `unreadable_uploads` only.
fn scan_uploads(
    approved: &Path,
    known: &[&PhotoFile],
    errors: &[&IndexErrorRow],
    redo: &dyn Fn(&PhotoFile) -> bool,
) -> Scanned {
    match scan::list_files(approved, &[]) {
        Ok(listing) => {
            let mut s = scan::diff_listing(listing.prefixed(UPLOAD_PREFIX), known, errors, redo);
            // An unreadable part of the uploads folder is not one of the photo folder.
            s.unreadable_uploads = std::mem::take(&mut s.unreadable);
            s
        }
        Err(Error::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            if !known.is_empty() {
                tracing::warn!(
                    "{} is gone; its {} indexed photos are kept",
                    approved.display(),
                    known.len()
                );
            }
            Scanned::default()
        }
        Err(err) => {
            tracing::warn!("cannot read {}: {err}", approved.display());
            Scanned {
                unreadable_uploads: 1,
                ..Scanned::default()
            }
        }
    }
}

fn refs<T>(items: &[T]) -> Vec<&T> {
    items.iter().collect()
}

/// Removes a regroup task's entry if the task ends without doing so itself (a panic), so the
/// event does not look like it is regrouping for ever.
struct RegroupGuard<'a> {
    mgr: &'a IndexManager,
    event: EventId,
    id: u64,
    armed: bool,
}

impl Drop for RegroupGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut regroups = self.mgr.regroups.lock();
        if regroups.get(&self.event).is_some_and(|r| r.id == self.id) {
            regroups.remove(&self.event);
        }
    }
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
            again: false,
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
