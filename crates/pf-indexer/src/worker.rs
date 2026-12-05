//! One indexing worker: takes files off the shared queue until it is empty or the run is
//! cancelled, and indexes each one.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use pf_core::config::EMBED_DIM;
use pf_core::types::{AnalyzeOpts, EventId, PhotoId};
use pf_core::{Error, FaceAnalyzer, InferenceGate, Result};
use pf_search::SearchRegistry;
use pf_store::{IndexErrorRow, NewFace, NewPhoto, Store};
use tokio::sync::Notify;

use crate::manager::JobCell;
use crate::scan::abs_path;
use crate::{FileEntry, cache_paths};

/// A one-way stop signal that async code can wait on.
#[derive(Debug, Default)]
pub(crate) struct Cancel {
    flag: AtomicBool,
    notify: Notify,
}

impl Cancel {
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// Resolves once [`Cancel::cancel`] has been called.
    pub async fn cancelled(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            // Register before checking so a cancel between the check and the await is not lost.
            notified.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// Everything the workers of one run share.
pub(crate) struct RunCtx {
    pub event: EventId,
    pub dir: PathBuf,
    pub store: Store,
    pub registry: Arc<SearchRegistry>,
    pub gate: Arc<InferenceGate>,
    pub cache_dir: PathBuf,
    pub analyzer: Arc<dyn FaceAnalyzer>,
    pub cancel: Arc<Cancel>,
    pub queue: Mutex<VecDeque<FileEntry>>,
    pub job: JobCell,
}

enum Step {
    Indexed,
    /// Cancelled while waiting for the inference gate; the file was not touched.
    Abandoned,
}

/// Works through the queue. A file abandoned because of a cancel goes back on the queue, so the
/// run can tell "paused" from "finished".
pub(crate) async fn run(ctx: Arc<RunCtx>) {
    while !ctx.cancel.is_cancelled() {
        let Some(file) = ctx.queue.lock().pop_front() else {
            break;
        };
        match process(&ctx, &file).await {
            Ok(Step::Indexed) => {}
            Ok(Step::Abandoned) => {
                ctx.queue.lock().push_front(file);
                break;
            }
            Err(err) => record_error(&ctx, &file, &err).await,
        }
        ctx.job.lock().progress.file_done(Instant::now());
    }
}

/// `load_oriented` → `make_derivatives` → wait for the gate → analyze → insert → cache files →
/// registry.
async fn process(ctx: &Arc<RunCtx>, file: &FileEntry) -> Result<Step> {
    let path = abs_path(&ctx.dir, &file.rel_path);
    let (img, derivs) = blocking(move || {
        let img = pf_imaging::load_oriented(&path)?;
        let derivs = pf_imaging::make_derivatives(&img)?;
        Ok((img, derivs))
    })
    .await?;

    // Selfies pre-empt indexing. A pause or forget while waiting drops the file untouched;
    // once the gate is open the current photo is always finished.
    tokio::select! {
        biased;
        () = ctx.gate.wait_idle() => {}
        () = ctx.cancel.cancelled() => return Ok(Step::Abandoned),
    }

    let analyzer = Arc::clone(&ctx.analyzer);
    let (width, height) = img.dimensions();
    let faces = blocking(move || analyzer.analyze(&img, &AnalyzeOpts::INDEX)).await?;
    if let Some(bad) = faces.iter().find(|f| f.embedding.len() != EMBED_DIM) {
        return Err(Error::Inference(format!(
            "embedding has {} values, expected {EMBED_DIM}",
            bad.embedding.len()
        )));
    }

    let ctx2 = Arc::clone(ctx);
    let file = file.clone();
    blocking(move || {
        let ctx = ctx2;
        let faces: Vec<NewFace> = faces
            .into_iter()
            .map(|f| NewFace {
                bbox: f.bbox,
                det_score: f.det_score,
                embedding: f.embedding,
            })
            .collect();
        let (photo, face_ids) = ctx.store.insert_photo(
            NewPhoto {
                event_id: ctx.event,
                rel_path: file.rel_path,
                file_size: file.file_size,
                mtime_ms: file.mtime_ms,
                width,
                height,
                indexed_at: unix_secs(),
            },
            &faces,
        )?;
        if let Err(err) = write_cache(&ctx.cache_dir, ctx.event, photo, &derivs) {
            remove_cache_files(&ctx.cache_dir, ctx.event, photo);
            if let Err(del) = ctx.store.delete_photos(&[photo]) {
                tracing::warn!("could not remove photo {photo} after a cache write failure: {del}");
            }
            return Err(err);
        }
        // An index that is not loaded will be built from the database, which already has
        // these faces.
        if let Some(index) = ctx.registry.get(ctx.event) {
            let mut index = index.write();
            for (face_id, face) in face_ids.iter().zip(&faces) {
                index.push(*face_id, photo, &face.embedding);
            }
        }
        Ok(())
    })
    .await?;
    Ok(Step::Indexed)
}

async fn record_error(ctx: &Arc<RunCtx>, file: &FileEntry, err: &Error) {
    tracing::warn!("indexing {} failed: {err}", file.rel_path);
    let row = IndexErrorRow {
        rel_path: file.rel_path.clone(),
        file_size: file.file_size,
        mtime_ms: file.mtime_ms,
        message: err.to_string(),
        ts: unix_secs(),
    };
    let (store, event) = (ctx.store.clone(), ctx.event);
    if let Err(e) = blocking(move || store.record_index_error(event, row)).await {
        tracing::warn!(
            "could not record the index error for {}: {e}",
            file.rel_path
        );
    }
}

fn write_cache(
    cache_dir: &Path,
    event: EventId,
    photo: PhotoId,
    derivs: &pf_imaging::Derivatives,
) -> Result<()> {
    let (thumb, preview) = cache_paths(cache_dir, event, photo);
    for (path, bytes) in [(&thumb, &derivs.thumb), (&preview, &derivs.preview)] {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

/// Deletes a photo's thumbnail and preview; already-missing files are fine.
pub(crate) fn remove_cache_files(cache_dir: &Path, event: EventId, photo: PhotoId) {
    let (thumb, preview) = cache_paths(cache_dir, event, photo);
    for path in [thumb, preview] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("could not delete {}: {e}", path.display()),
        }
    }
}

/// Runs CPU or disk work off the async threads. A panic becomes an error for this file.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::Io(std::io::Error::other(format!("indexing task failed: {e}"))))?
}

fn unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
