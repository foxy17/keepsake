//! Rebuilding an event's thumbnails and previews from their sources (the photo folder, or the
//! approved uploads in the data folder), without face detection
//! and without touching photo ids, the database rows, the search index or the HEIC copies.
//!
//! Each file is written to `<name>.tmp`, synced and renamed over the old one, so a guest
//! reading it at any moment gets either the old file or the new one, whole. When a run that
//! replaced at least one file ends (finished, cancelled or failed), the phone cover is
//! removed (it is made again from the new preview) and the event's derivative revision goes
//! up, which changes the image addresses guests' phones have cached.

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use pf_core::api::{RebuildState, RebuildStatus};
use pf_core::types::EventId;
use pf_core::{Error, InferenceGate};
use pf_store::{PhotoFile, Store};
use tokio::task::{JoinHandle, JoinSet};

use crate::scan::{mtime_ms, source_path};
use crate::worker::{Cancel, blocking, tmp_path, wait_gate};
use crate::{IndexerDeps, cache_paths, cover_dir};

/// A failed rename is tried again this many times...
const RENAME_RETRIES: u32 = 3;
/// ...this far apart (a virus scanner or an indexer may hold the file for a moment).
const RENAME_RETRY_DELAY: Duration = Duration::from_millis(50);

/// One event's rebuild: the counts of the current or last run and the handle of its task.
/// The backfill (`crate::analyse`) keeps its runs in the same cell type.
pub(crate) struct Rebuild {
    pub(crate) state: RebuildState,
    pub(crate) total: u32,
    pub(crate) done: u32,
    pub(crate) skipped: u32,
    pub(crate) message: Option<String>,
    /// A run's task exists and has not reached its final state yet.
    pub running: bool,
    pub(crate) cancel: Arc<Cancel>,
    pub handle: Option<JoinHandle<()>>,
}

pub(crate) type RebuildCell = Arc<Mutex<Rebuild>>;

impl Rebuild {
    pub fn new() -> Self {
        Self {
            state: RebuildState::Idle,
            total: 0,
            done: 0,
            skipped: 0,
            message: None,
            running: false,
            cancel: Arc::default(),
            handle: None,
        }
    }

    /// Asks a running rebuild to stop after the photos it is working on.
    pub fn cancel(&self) {
        if self.running {
            self.cancel.cancel();
        }
    }

    /// Asks the run to stop (whether or not it is running) and hands over its task.
    pub fn stop(&mut self) -> Option<JoinHandle<()>> {
        self.cancel.cancel();
        self.handle.take()
    }

    pub fn status(&self) -> RebuildStatus {
        RebuildStatus {
            state: self.state,
            total: self.total,
            done: self.done,
            skipped: self.skipped,
            message: self.message.clone(),
        }
    }

    pub(crate) fn finish(&mut self, state: RebuildState, message: Option<String>) {
        self.state = state;
        self.message = message.filter(|_| state == RebuildState::Error);
        self.running = false;
    }
}

/// Starts a run of `event` on `cell` (locked as `rebuild`, not running).
pub(crate) fn start(rebuild: &mut Rebuild, cell: &RebuildCell, deps: &IndexerDeps, event: EventId) {
    let cancel = Arc::new(Cancel::default());
    *rebuild = Rebuild {
        state: RebuildState::Running,
        running: true,
        cancel: Arc::clone(&cancel),
        ..Rebuild::new()
    };
    let ctx = Arc::new(Ctx {
        event,
        store: deps.store.clone(),
        gate: Arc::clone(&deps.gate),
        cache_dir: deps.cache_dir.clone(),
        uploads_dir: deps.uploads_dir.clone(),
        threads: deps.threads.max(1),
        cancel,
        replaced: AtomicU32::new(0),
    });
    rebuild.handle = Some(tokio::spawn(drive(ctx, Arc::clone(cell))));
}

/// What one run needs.
struct Ctx {
    event: EventId,
    store: Store,
    gate: Arc<InferenceGate>,
    cache_dir: PathBuf,
    /// `<data>/uploads`: approved uploads are read from below it.
    uploads_dir: PathBuf,
    threads: usize,
    cancel: Arc<Cancel>,
    /// Files replaced so far (a thumbnail and a preview per rebuilt photo).
    replaced: AtomicU32,
}

/// What the workers of one run share.
struct Run {
    ctx: Arc<Ctx>,
    /// The event's photo folder.
    dir: PathBuf,
    queue: Mutex<VecDeque<PhotoFile>>,
    cell: RebuildCell,
}

/// The run's task: works through the photos, then publishes what changed and records how
/// the run ended.
async fn drive(ctx: Arc<Ctx>, cell: RebuildCell) {
    let mut guard = StopGuard(Some(Arc::clone(&cell)));
    let mut message = run(&ctx, &cell).await.err();
    if let Some(msg) = &message {
        tracing::warn!(
            "rebuilding thumbnails of event {} stopped: {msg}",
            ctx.event
        );
    }
    if ctx.replaced.load(Ordering::SeqCst) > 0 {
        let c = Arc::clone(&ctx);
        if let Err(err) = blocking(move || publish(&c)).await {
            tracing::warn!(
                "could not raise the image revision of event {}: {err}",
                ctx.event
            );
            message.get_or_insert(format!(
                "Thumbnails were rebuilt, but guests may keep seeing the old ones: {err}"
            ));
        }
    }
    let mut rebuild = cell.lock();
    let unfinished = rebuild.done < rebuild.total;
    let state = if message.is_some() {
        RebuildState::Error
    } else if unfinished && ctx.cancel.is_cancelled() {
        RebuildState::Cancelled
    } else if unfinished {
        message = Some("Rebuilding thumbnails stopped unexpectedly".into());
        RebuildState::Error
    } else {
        RebuildState::Done
    };
    rebuild.finish(state, message);
    // Final state written: once the lock is released a new run may start on this cell, and
    // the guard must not touch it.
    guard.disarm();
}

/// Clears leftovers, lists the photos and runs the workers. `Err` carries the message shown
/// to the owner.
async fn run(ctx: &Arc<Ctx>, cell: &RebuildCell) -> Result<(), String> {
    let c = Arc::clone(ctx);
    let (dir, photos) = blocking(move || {
        remove_leftovers(&c.cache_dir, c.event);
        let row = c.store.get_event(c.event)?.ok_or(Error::NotFound)?;
        Ok((
            PathBuf::from(row.photo_dir),
            c.store.list_photo_files(c.event)?,
        ))
    })
    .await
    .map_err(|err| format!("Rebuilding thumbnails failed: {err}"))?;
    cell.lock().total = u32::try_from(photos.len()).unwrap_or(u32::MAX);
    if photos.is_empty() {
        return Ok(());
    }

    let workers = ctx.threads.min(photos.len());
    let run = Arc::new(Run {
        ctx: Arc::clone(ctx),
        dir,
        queue: Mutex::new(photos.into()),
        cell: Arc::clone(cell),
    });
    let mut set = JoinSet::new();
    for _ in 0..workers {
        set.spawn(work(Arc::clone(&run)));
    }
    while let Some(res) = set.join_next().await {
        if let Err(err) = res {
            tracing::warn!("a rebuild worker for event {} failed: {err}", ctx.event);
        }
    }
    Ok(())
}

/// Takes photos off the queue until it is empty or the run is cancelled. Selfie searches go
/// first: the worker waits for them before each photo.
async fn work(run: Arc<Run>) {
    while !run.ctx.cancel.is_cancelled() {
        let Some(photo) = run.queue.lock().pop_front() else {
            break;
        };
        if !wait_gate(&run.ctx.gate, &run.ctx.cancel).await {
            break;
        }
        let r = Arc::clone(&run);
        let rel_path = photo.rel_path.clone();
        let rebuilt = blocking(move || Ok(rebuild_photo(&r, &photo)))
            .await
            .unwrap_or_else(|err| {
                tracing::warn!("rebuilding the thumbnail of {rel_path} failed: {err}");
                false
            });
        let mut rebuild = run.cell.lock();
        rebuild.done += 1;
        if !rebuilt {
            rebuild.skipped += 1;
        }
    }
}

/// Makes one photo's thumbnail and preview again; `true` when both files were replaced.
/// A source that is gone or no longer the indexed version, or cannot be decoded, is skipped.
fn rebuild_photo(run: &Run, photo: &PhotoFile) -> bool {
    let (_, src) = source_path(
        &run.dir,
        &run.ctx.uploads_dir,
        run.ctx.event,
        &photo.rel_path,
    );
    let unchanged = std::fs::metadata(&src)
        .is_ok_and(|m| m.is_file() && m.len() == photo.file_size && mtime_ms(&m) == photo.mtime_ms);
    if !unchanged {
        tracing::debug!("not rebuilding {}: the source changed", photo.rel_path);
        return false;
    }
    let derivs = match pf_imaging::load_photo(&src)
        .and_then(|decoded| pf_imaging::make_derivatives(&decoded.image))
    {
        Ok(derivs) => derivs,
        Err(err) => {
            tracing::warn!("cannot rebuild the thumbnail of {}: {err}", photo.rel_path);
            return false;
        }
    };
    let (thumb, preview) = cache_paths(&run.ctx.cache_dir, run.ctx.event, photo.id);
    let mut both = true;
    for (path, bytes) in [(&thumb, &derivs.thumb), (&preview, &derivs.preview)] {
        match replace_file(path, bytes) {
            Ok(()) => {
                run.ctx.replaced.fetch_add(1, Ordering::SeqCst);
            }
            Err(err) => {
                tracing::warn!("could not replace {}: {err}", path.display());
                both = false;
            }
        }
    }
    both
}

/// Writes `bytes` to `<path>.tmp`, syncs it and renames it over `path`. On failure the
/// temporary file is removed and `path` keeps its old content.
fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = tmp_path(path);
    let written = (|| {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        rename_with_retry(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut retries = 0;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(_) if retries < RENAME_RETRIES => {
                retries += 1;
                std::thread::sleep(RENAME_RETRY_DELAY);
            }
            Err(err) => return Err(err),
        }
    }
}

/// Deletes `*.jpg.tmp` files an interrupted run left in the event's `thumb` and `preview`
/// folders.
fn remove_leftovers(cache_dir: &Path, event: EventId) {
    let base = cache_dir.join(event.to_string());
    for folder in ["thumb", "preview"] {
        let Ok(entries) = std::fs::read_dir(base.join(folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(".jpg.tmp")
                && let Err(err) = std::fs::remove_file(entry.path())
            {
                tracing::warn!("could not delete {}: {err}", entry.path().display());
            }
        }
    }
}

/// After files were replaced: drops the phone cover (made again from the new preview), then
/// raises the event's derivative revision.
fn publish(ctx: &Ctx) -> pf_core::Result<()> {
    let covers = cover_dir(&ctx.cache_dir, ctx.event);
    match std::fs::remove_dir_all(&covers) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => tracing::warn!("could not delete {}: {err}", covers.display()),
    }
    ctx.store.bump_derivative_rev(ctx.event)?;
    Ok(())
}

/// Marks the run stopped if its task ends without reaching a final state (a panic or an
/// abort). Disarmed when the run writes its final state, so it never stops a later run.
struct StopGuard(Option<RebuildCell>);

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
        let mut rebuild = cell.lock();
        if rebuild.running {
            rebuild.finish(
                RebuildState::Error,
                Some("Rebuilding thumbnails stopped unexpectedly".into()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> Rebuild {
        Rebuild {
            state: RebuildState::Running,
            running: true,
            ..Rebuild::new()
        }
    }

    /// A run that wrote its final state and released the cell may still be dropping its guard
    /// when the next run starts on the same cell: that guard must leave the new run alone.
    #[test]
    fn a_finished_run_never_stops_the_next_one() {
        let cell: RebuildCell = Arc::new(Mutex::new(running()));
        let mut guard = StopGuard(Some(Arc::clone(&cell)));
        cell.lock().finish(RebuildState::Done, None);
        guard.disarm();
        // The next run starts before the old task's guard is dropped.
        *cell.lock() = running();
        drop(guard);
        let next = cell.lock();
        assert!(next.running);
        assert_eq!(next.status().state, RebuildState::Running);
    }

    #[test]
    fn an_armed_guard_stops_a_run_that_never_finished() {
        let cell: RebuildCell = Arc::new(Mutex::new(running()));
        drop(StopGuard(Some(Arc::clone(&cell))));
        let run = cell.lock();
        assert!(!run.running);
        assert_eq!(run.status().state, RebuildState::Error);
        assert!(run.status().message.is_some());
    }

    #[test]
    fn a_failed_rename_keeps_the_old_file_and_removes_the_tmp() {
        let tmp = tempfile::TempDir::new().unwrap();
        // A non-empty folder under the final name: no rename can replace it.
        let path = tmp.path().join("7.jpg");
        std::fs::create_dir_all(path.join("inside")).unwrap();
        assert!(replace_file(&path, b"new").is_err());
        assert!(path.join("inside").is_dir());
        assert!(!tmp_path(&path).exists());
    }

    #[test]
    fn replace_file_swaps_the_content() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("thumb").join("7.jpg");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"old").unwrap();
        replace_file(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(!tmp_path(&path).exists());
    }
}
