//! The backfill ("Analyse photos"): fills in the analysis signals of photos that were indexed
//! before the analysis stage existed, or while the extra models were off.
//!
//! It never changes a photo id or a face id. Each photo is decoded again from its source (the
//! photo folder, or the approved uploads in the data folder) and faces are detected again;
//! each new detection gives its signals to the stored face it overlaps most (at least
//! `BACKFILL_IOU_MIN`, each used once). A stored face nobody overlaps keeps NULL signals, a
//! detection that overlaps no stored face is dropped, and no face row, box or embedding is ever
//! written. A source that is gone, no longer the indexed version, or cannot be decoded is
//! skipped and counted. When a run analysed at least one photo, the event's bursts are
//! regrouped ([`crate::recompute_cleanup`]), and then its people (the `regroup` callback
//! [`start`] is given). When no photo was analysed and at least one failed
//! in the analyzer or the database (not a skipped source), the run ends in `Error`.
//!
//! A run uses the same cell type as the thumbnail rebuild ([`Rebuild`]) and the same final
//! states: `Done`, `Cancelled` (stopped before the end) or `Error`.

use std::collections::VecDeque;
use std::fs::Metadata;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use parking_lot::Mutex;
use pf_core::api::RebuildState;
use pf_core::config::{BACKFILL_IOU_MIN, MAX_DECODE_PIXELS};
use pf_core::sources::is_upload;
use pf_core::types::{AnalyzeOpts, AnalyzedFace, BBox, EventId, FaceId, FaceSignals};
use pf_core::{Error, FaceAnalyzer, FaceGrader, InferenceGate};
use pf_store::{PhotoFile, Store};
use tokio::task::JoinSet;

use crate::rebuild::{Rebuild, RebuildCell};
use crate::scan::{mtime_ms, source_path};
use crate::signals::{face_signals, photo_signals};
use crate::worker::{Cancel, blocking, wait_gate};
use crate::{IndexerDeps, recompute_cleanup};

const STOPPED: &str = "Analysing photos stopped unexpectedly";

/// Starts a backfill of `event` on `cell` (locked as `current`, not running). `grader` is the
/// extra models as they are now: with them, analysed photos that were never graded are
/// listed too. `regroup` asks for a people regroup; it is called once, after the bursts, when
/// the run analysed a photo.
pub(crate) fn start(
    current: &mut Rebuild,
    cell: &RebuildCell,
    deps: &IndexerDeps,
    event: EventId,
    analyzer: Arc<dyn FaceAnalyzer>,
    grader: Option<Arc<dyn FaceGrader>>,
    regroup: Box<dyn FnOnce() + Send>,
) {
    let cancel = Arc::new(Cancel::default());
    *current = Rebuild {
        state: RebuildState::Running,
        running: true,
        cancel: Arc::clone(&cancel),
        ..Rebuild::new()
    };
    let ctx = Arc::new(Ctx {
        event,
        store: deps.store.clone(),
        gate: Arc::clone(&deps.gate),
        uploads_dir: deps.uploads_dir.clone(),
        threads: deps.threads.max(1),
        cancel,
        analyzer,
        grader,
        analysed: AtomicU32::new(0),
        failed: AtomicU32::new(0),
        first_failure: Mutex::new(None),
    });
    current.handle = Some(tokio::spawn(drive(ctx, Arc::clone(cell), regroup)));
}

/// What one run needs.
struct Ctx {
    event: EventId,
    store: Store,
    gate: Arc<InferenceGate>,
    /// `<data>/uploads`: approved uploads are read from below it.
    uploads_dir: PathBuf,
    threads: usize,
    cancel: Arc<Cancel>,
    analyzer: Arc<dyn FaceAnalyzer>,
    /// The extra models when the run started; `None` when they are off.
    grader: Option<Arc<dyn FaceGrader>>,
    /// Photos whose signals were written.
    analysed: AtomicU32,
    /// Photos that were read and decoded but failed while being analysed (an inference or
    /// database error), and the first such error.
    failed: AtomicU32,
    first_failure: Mutex<Option<String>>,
}

/// What the workers of one run share.
struct Run {
    ctx: Arc<Ctx>,
    /// The event's photo folder.
    dir: PathBuf,
    /// The event's background-face ratio when the run started: only main subjects are graded.
    bg_face_ratio: f32,
    queue: Mutex<VecDeque<PhotoFile>>,
    cell: RebuildCell,
}

/// How one photo went.
enum Step {
    Analysed,
    /// Gone, changed, undecodable, or a failure while analysing it; nothing was written.
    Skipped,
    /// Cancelled while waiting for the inference gate; not counted.
    Abandoned,
}

/// The run's task: works through the photos, regroups the bursts and asks for a people regroup
/// if anything was analysed, then records how the run ended.
async fn drive(ctx: Arc<Ctx>, cell: RebuildCell, regroup: Box<dyn FnOnce() + Send>) {
    let mut guard = StopGuard(Some(Arc::clone(&cell)));
    let mut message = run(&ctx, &cell).await.err();
    if let Some(msg) = &message {
        tracing::warn!("analysing the photos of event {} stopped: {msg}", ctx.event);
    }
    if ctx.analysed.load(Ordering::SeqCst) > 0 {
        let (store, event) = (ctx.store.clone(), ctx.event);
        if let Err(err) = blocking(move || recompute_cleanup(&store, event)).await {
            tracing::warn!("could not regroup the bursts of event {event}: {err}");
            message.get_or_insert(format!(
                "Photos were analysed, but bursts could not be regrouped: {err}"
            ));
        }
        regroup();
    }
    // Every photo that got as far as the analyzer failed there: something is wrong with the
    // models or the database, not with the photos, so the run is not "done".
    if message.is_none()
        && ctx.analysed.load(Ordering::SeqCst) == 0
        && ctx.failed.load(Ordering::SeqCst) > 0
    {
        let first = ctx.first_failure.lock().take().unwrap_or_default();
        message = Some(format!("Photos could not be analysed. {first}"));
    }
    let mut current = cell.lock();
    let unfinished = current.done < current.total;
    let state = if message.is_some() {
        RebuildState::Error
    } else if unfinished && ctx.cancel.is_cancelled() {
        RebuildState::Cancelled
    } else if unfinished {
        message = Some(STOPPED.into());
        RebuildState::Error
    } else {
        RebuildState::Done
    };
    current.finish(state, message);
    // Final state written: once the lock is released a new run may start on this cell, and
    // the guard must not touch it.
    guard.disarm();
}

/// Lists the photos to analyse and runs the workers. `Err` carries the message shown to the
/// owner.
async fn run(ctx: &Arc<Ctx>, cell: &RebuildCell) -> Result<(), String> {
    let c = Arc::clone(ctx);
    let (dir, bg_face_ratio, photos) = blocking(move || {
        let row = c.store.get_event(c.event)?.ok_or(Error::NotFound)?;
        let photos = c.store.photos_to_analyse(c.event, c.grader.is_some())?;
        Ok((
            PathBuf::from(row.photo_dir),
            row.features.bg_face_ratio,
            photos,
        ))
    })
    .await
    .map_err(|err| format!("Analysing photos failed: {err}"))?;
    cell.lock().total = u32::try_from(photos.len()).unwrap_or(u32::MAX);
    if photos.is_empty() {
        return Ok(());
    }

    let workers = ctx.threads.min(photos.len());
    let run = Arc::new(Run {
        ctx: Arc::clone(ctx),
        dir,
        bg_face_ratio,
        queue: Mutex::new(photos.into()),
        cell: Arc::clone(cell),
    });
    let mut set = JoinSet::new();
    for _ in 0..workers {
        set.spawn(work(Arc::clone(&run)));
    }
    while let Some(res) = set.join_next().await {
        if let Err(err) = res {
            tracing::warn!("a backfill worker for event {} failed: {err}", ctx.event);
        }
    }
    Ok(())
}

/// Takes photos off the queue until it is empty or the run is cancelled. Selfie searches go
/// first: the worker waits for them before reading a photo and again before detecting.
async fn work(run: Arc<Run>) {
    while !run.ctx.cancel.is_cancelled() {
        let Some(photo) = run.queue.lock().pop_front() else {
            break;
        };
        if !wait_gate(&run.ctx.gate, &run.ctx.cancel).await {
            break;
        }
        let skipped = match analyse_photo(&run, photo).await {
            Step::Analysed => false,
            Step::Skipped => true,
            Step::Abandoned => break,
        };
        let mut current = run.cell.lock();
        current.done += 1;
        if skipped {
            current.skipped += 1;
        }
    }
}

/// Decode → gate → detect, match and store. Once the gate is open the photo is always finished.
async fn analyse_photo(run: &Arc<Run>, photo: PhotoFile) -> Step {
    let r = Arc::clone(run);
    let p = photo.clone();
    let Some(decoded) = blocking(move || Ok(read_source(&r, &p)))
        .await
        .ok()
        .flatten()
    else {
        return Step::Skipped;
    };
    if !wait_gate(&run.ctx.gate, &run.ctx.cancel).await {
        return Step::Abandoned;
    }
    let r = Arc::clone(run);
    let rel_path = photo.rel_path.clone();
    match blocking(move || analyse_decoded(&r, &photo, decoded)).await {
        Ok(()) => {
            run.ctx.analysed.fetch_add(1, Ordering::SeqCst);
            Step::Analysed
        }
        Err(err) => {
            tracing::warn!("analysing {rel_path} failed: {err}");
            run.ctx.failed.fetch_add(1, Ordering::SeqCst);
            run.ctx
                .first_failure
                .lock()
                .get_or_insert_with(|| format!("{rel_path}: {err}"));
            Step::Skipped
        }
    }
}

/// The decoded source of `photo`; `None` (logged) when it is gone, is no longer the indexed
/// version (size or modified time differ), or cannot be decoded.
fn read_source(run: &Run, photo: &PhotoFile) -> Option<pf_imaging::Photo> {
    let (_, src) = source_path(
        &run.dir,
        &run.ctx.uploads_dir,
        run.ctx.event,
        &photo.rel_path,
    );
    let unchanged =
        |m: &Metadata| m.is_file() && m.len() == photo.file_size && mtime_ms(m) == photo.mtime_ms;
    if !std::fs::metadata(&src).is_ok_and(|m| unchanged(&m)) {
        tracing::debug!("not analysing {}: the source changed", photo.rel_path);
        return None;
    }
    let bytes = match std::fs::read(&src) {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::warn!("cannot read {}: {err}", photo.rel_path);
            return None;
        }
    };
    // Rewritten while it was read.
    if bytes.len() as u64 != photo.file_size
        || !std::fs::metadata(&src).is_ok_and(|m| unchanged(&m))
    {
        tracing::debug!("not analysing {}: the source changed", photo.rel_path);
        return None;
    }
    // Guest bytes never reach the HEIC decoder: an approved upload is a JPEG or a PNG.
    if is_upload(&photo.rel_path) && pf_imaging::sniff_heic(&bytes) {
        tracing::warn!("not analysing {}: not a JPEG or PNG", photo.rel_path);
        return None;
    }
    match pf_imaging::decode_photo(&bytes, MAX_DECODE_PIXELS) {
        Ok(decoded) => Some(decoded),
        Err(err) => {
            tracing::warn!("cannot analyse {}: {err}", photo.rel_path);
            None
        }
    }
}

/// Detects the faces of a decoded photo again, gives each match's signals to its stored face
/// and stores the photo's signals. `rel_size` is measured over the stored boxes.
fn analyse_decoded(
    run: &Run,
    photo: &PhotoFile,
    decoded: pf_imaging::Photo,
) -> pf_core::Result<()> {
    let img = decoded.image;
    let detected = run.ctx.analyzer.analyze(&img, &AnalyzeOpts::INDEX)?;
    let stored = run.ctx.store.stored_faces(photo.id)?;
    let stored_boxes: Vec<BBox> = stored.iter().map(|(_, b)| *b).collect();
    let detected_boxes: Vec<BBox> = detected.iter().map(|f| f.bbox).collect();
    let pairs = match_faces(&detected_boxes, &stored_boxes);
    let stored_sizes = pf_analysis::rel_sizes(&stored_boxes);
    let faces: Vec<AnalyzedFace> = pairs.iter().map(|&(d, _)| detected[d].clone()).collect();
    let rel_sizes: Vec<f32> = pairs.iter().map(|&(_, s)| stored_sizes[s]).collect();
    let (signals, graded) = face_signals(
        &img,
        &faces,
        &rel_sizes,
        run.ctx.grader.as_deref(),
        run.bg_face_ratio,
    );
    // The zip below pairs them up: a short list would silently leave faces unfilled.
    if signals.len() != pairs.len() {
        return Err(Error::Inference(format!(
            "{} face signals for {} faces",
            signals.len(),
            pairs.len()
        )));
    }
    let filled: Vec<(FaceId, FaceSignals)> = pairs
        .iter()
        .zip(signals)
        .map(|(&(_, s), signals)| (stored[s].0, signals))
        .collect();
    let analysis = photo_signals(&img, decoded.taken_at, photo.mtime_ms, graded);
    run.ctx.store.set_analysis(photo.id, analysis, &filled)
}

/// `(detection, stored face)` index pairs: pairs taken in order of falling overlap, each
/// detection and each stored face used once, none overlapping less than `BACKFILL_IOU_MIN`.
fn match_faces(detected: &[BBox], stored: &[BBox]) -> Vec<(usize, usize)> {
    let mut candidates: Vec<(f32, usize, usize)> = Vec::new();
    for (d, db) in detected.iter().enumerate() {
        for (s, sb) in stored.iter().enumerate() {
            let overlap = pf_analysis::iou(db, sb);
            if overlap >= BACKFILL_IOU_MIN {
                candidates.push((overlap, d, s));
            }
        }
    }
    // Stable: equal overlaps keep detection, then stored-face order.
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut used_d, mut used_s) = (vec![false; detected.len()], vec![false; stored.len()]);
    let mut pairs = Vec::new();
    for (_, d, s) in candidates {
        if !used_d[d] && !used_s[s] {
            used_d[d] = true;
            used_s[s] = true;
            pairs.push((d, s));
        }
    }
    pairs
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
        let mut current = cell.lock();
        if current.running {
            current.finish(RebuildState::Error, Some(STOPPED.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x: f32, y: f32, w: f32, h: f32) -> BBox {
        BBox { x, y, w, h }
    }

    #[test]
    fn the_best_overlap_is_matched_first_and_each_face_once() {
        let stored = [b(0.0, 0.0, 100.0, 100.0), b(20.0, 0.0, 100.0, 100.0)];
        // Overlaps stored[0] by 0.85 and stored[1] by 0.79...
        let d0 = b(8.0, 0.0, 100.0, 100.0);
        // ...but this one overlaps stored[0] by 0.96 (and stored[1] by 0.69), so it takes
        // stored[0] and d0 gets stored[1], although d0 comes first.
        let d1 = b(2.0, 0.0, 100.0, 100.0);
        assert_eq!(match_faces(&[d0, d1], &stored), vec![(1, 0), (0, 1)]);
        // A third detection over the same place finds both stored faces taken.
        assert_eq!(match_faces(&[d0, d1, d1], &stored), vec![(1, 0), (0, 1)]);
    }

    #[test]
    fn an_overlap_below_the_minimum_is_no_match() {
        let stored = [b(0.0, 0.0, 100.0, 100.0)];
        // Half of the box overlaps: iou = 50 / 150.
        assert!(match_faces(&[b(50.0, 0.0, 100.0, 100.0)], &stored).is_empty());
        assert!(match_faces(&[], &stored).is_empty());
        assert!(match_faces(&[b(0.0, 0.0, 10.0, 10.0)], &[]).is_empty());
        assert_eq!(match_faces(&[stored[0]], &stored), vec![(0, 0)]);
    }

    #[test]
    fn an_overlap_of_exactly_the_minimum_is_a_match() {
        let stored = [b(0.0, 0.0, 100.0, 100.0)];
        // Half of the stored box, inside it: iou = 5000 / 10000, exactly the minimum.
        let half = b(0.0, 0.0, 50.0, 100.0);
        assert_eq!(pf_analysis::iou(&half, &stored[0]), BACKFILL_IOU_MIN);
        assert_eq!(match_faces(&[half], &stored), vec![(0, 0)]);
    }
}
