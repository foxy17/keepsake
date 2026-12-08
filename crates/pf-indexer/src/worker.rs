//! One indexing worker: takes files off the shared queue until it is empty or the run is
//! cancelled, and indexes each one.
//!
//! Only a failure that belongs to the file itself (it cannot be decoded, and it is still there,
//! unchanged, afterwards) is recorded as an index error, which makes later scans skip it until
//! the file changes. Anything environmental (the file or folder vanished, a read, cache, database
//! or inference error) is counted as transient: nothing is recorded, a changed photo keeps its
//! previous version, and the next scan retries the file.

use std::collections::{HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use pf_core::config::{EMBED_DIM, MAX_DECODE_PIXELS};
use pf_core::sources::is_upload;
use pf_core::types::{AnalyzeOpts, EventId, FaceId, PhotoId};
use pf_core::{Error, FaceAnalyzer, FaceGrader, InferenceGate, Result};
use pf_imaging::RgbImage;
use pf_search::SearchRegistry;
use pf_store::{IndexErrorRow, NewFace, NewPhoto, Store};
use tokio::sync::Notify;

use crate::manager::JobCell;
use crate::people::{self, KnownPeople};
use crate::scan::{mtime_ms, source_path};
use crate::signals::{face_signals, photo_signals};
use crate::{FileEntry, cache_paths, ensure_index_loaded, full_copy_path};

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

/// A file to index. `replaces` is the photo indexed from an earlier version of the same file.
#[derive(Clone, Debug)]
pub(crate) struct Work {
    pub file: FileEntry,
    pub replaces: Option<PhotoId>,
}

/// Failures that were not recorded; reported in the final status.
#[derive(Debug, Default)]
pub(crate) struct Transient {
    pub count: u32,
    pub first: Option<String>,
}

/// Everything the workers of one run share.
pub(crate) struct RunCtx {
    pub event: EventId,
    /// The event's photo folder.
    pub dir: PathBuf,
    /// `<data>/uploads`: approved uploads are read from below it.
    pub uploads_dir: PathBuf,
    pub store: Store,
    pub registry: Arc<SearchRegistry>,
    pub gate: Arc<InferenceGate>,
    pub cache_dir: PathBuf,
    pub analyzer: Arc<dyn FaceAnalyzer>,
    /// The extra models as they were when the run started; `None` when they are off.
    pub grader: Option<Arc<dyn FaceGrader>>,
    /// The event's background-face ratio: only main subjects are graded.
    pub bg_face_ratio: f32,
    pub cancel: Arc<Cancel>,
    pub queue: Mutex<VecDeque<Work>>,
    pub job: JobCell,
    pub transient: Mutex<Transient>,
    /// The photo folder itself disappeared; the run stops.
    pub folder_lost: AtomicBool,
    /// A photo was added to or removed from the event: bursts need regrouping.
    pub changed: AtomicBool,
    /// Who the grouped faces belong to, for live attaching; shared by the workers.
    pub people: Mutex<KnownPeople>,
}

enum Step {
    Indexed,
    /// Cancelled while waiting for the inference gate; the file was not touched.
    Abandoned,
}

enum Failure {
    /// The bytes were read but are not a usable image.
    Content(Error),
    /// Anything else: reading, inference, database, cache.
    Environment(Error),
}

/// Works through the queue. A file that was not finished because of a cancel or a lost folder
/// goes back on the queue, so the run can tell "stopped" from "finished".
pub(crate) async fn run(ctx: Arc<RunCtx>) {
    while !ctx.cancel.is_cancelled() {
        let Some(work) = ctx.queue.lock().pop_front() else {
            break;
        };
        match process(&ctx, &work).await {
            Ok(Step::Indexed) => {}
            Ok(Step::Abandoned) => {
                ctx.queue.lock().push_front(work);
                break;
            }
            Err(failure) => {
                if !handle_failure(&ctx, &work, failure).await {
                    ctx.queue.lock().push_front(work);
                    ctx.folder_lost.store(true, Ordering::SeqCst);
                    ctx.cancel.cancel();
                    break;
                }
            }
        }
        ctx.job.lock().progress.file_done(Instant::now());
    }
}

/// Gate → read → decode + derivatives → gate → analyze + signals → insert → cache files →
/// registry → people (live attach).
async fn process(ctx: &Arc<RunCtx>, work: &Work) -> std::result::Result<Step, Failure> {
    // Cheap early yield so a selfie burst does not compete with full-size decodes.
    if !wait_gate(&ctx.gate, &ctx.cancel).await {
        return Ok(Step::Abandoned);
    }
    let (_, path) = source_path(&ctx.dir, &ctx.uploads_dir, ctx.event, &work.file.rel_path);
    let upload = is_upload(&work.file.rel_path);
    let bytes = blocking(move || Ok(std::fs::read(&path)?))
        .await
        .map_err(Failure::Environment)?;
    // One decode feeds the full JPEG copy (HEIC only), the derivatives and face analysis.
    // A panic while decoding counts as a bad file, as a decode error does.
    let Decoded {
        img,
        derivs,
        full,
        taken_at,
    } = blocking(move || Ok(decode(bytes, upload)))
        .await
        .map_err(Failure::Content)??;

    // Selfies pre-empt indexing. A pause or forget while waiting drops the file untouched;
    // once the gate is open the current photo is always finished.
    if !wait_gate(&ctx.gate, &ctx.cancel).await {
        return Ok(Step::Abandoned);
    }

    let analyzer = Arc::clone(&ctx.analyzer);
    let grader = ctx.grader.clone();
    let bg_face_ratio = ctx.bg_face_ratio;
    let mtime_ms = work.file.mtime_ms;
    let (width, height) = img.dimensions();
    let (faces, signals, analysis) = blocking(move || {
        let faces = analyzer.analyze(&img, &AnalyzeOpts::INDEX)?;
        if let Some(bad) = faces.iter().find(|f| f.embedding.len() != EMBED_DIM) {
            return Err(Error::Inference(format!(
                "embedding has {} values, expected {EMBED_DIM}",
                bad.embedding.len()
            )));
        }
        let boxes: Vec<_> = faces.iter().map(|f| f.bbox).collect();
        let rel_sizes = pf_analysis::rel_sizes(&boxes);
        let (signals, graded) =
            face_signals(&img, &faces, &rel_sizes, grader.as_deref(), bg_face_ratio);
        // The zip below pairs them up: a short list would silently drop faces.
        if signals.len() != faces.len() {
            return Err(Error::Inference(format!(
                "{} face signals for {} faces",
                signals.len(),
                faces.len()
            )));
        }
        let analysis = photo_signals(&img, taken_at, mtime_ms, graded);
        Ok((faces, signals, analysis))
    })
    .await
    .map_err(Failure::Environment)?;

    let ctx2 = Arc::clone(ctx);
    let work = work.clone();
    blocking(move || {
        let ctx = ctx2;
        let faces: Vec<NewFace> = faces
            .into_iter()
            .zip(signals)
            .map(|(f, s)| NewFace {
                bbox: f.bbox,
                det_score: f.det_score,
                embedding: f.embedding,
                signals: Some(s),
            })
            .collect();
        // Replaces the earlier row for this path (if any) in one transaction; the event cover
        // moves to the new id.
        let (photo, face_ids) = ctx.store.insert_photo(
            NewPhoto {
                event_id: ctx.event,
                rel_path: work.file.rel_path,
                file_size: work.file.file_size,
                mtime_ms: work.file.mtime_ms,
                width,
                height,
                indexed_at: unix_secs(),
                converted: full.is_some(),
                analysis: Some(analysis),
            },
            &faces,
        )?;
        ctx.changed.store(true, Ordering::SeqCst);
        let full = full.map(|bytes| (bytes, work.file.mtime_ms));
        if let Err(err) = write_cache(&ctx.cache_dir, ctx.event, photo, &derivs, full.as_ref()) {
            // Roll back. The earlier version's row was replaced, so drop it everywhere too;
            // with no row and no error recorded, the next scan indexes the file afresh.
            remove_cache_files(&ctx.cache_dir, ctx.event, photo);
            if let Err(del) = ctx.store.delete_photos(&[photo]) {
                tracing::warn!("could not remove photo {photo} after a cache write failure: {del}");
            }
            if let Some(old) = work.replaces {
                forget_photo_files(&ctx, old);
            }
            return Err(err);
        }
        // An index that is not loaded will be built from the database, which already has
        // these faces.
        if let Some(index) = ctx.registry.get(ctx.event) {
            let mut index = index.write();
            if let Some(old) = work.replaces {
                index.remove_photos(&HashSet::from([old]));
            }
            for (face_id, face) in face_ids.iter().zip(&faces) {
                index.push(*face_id, photo, &face.embedding);
            }
        }
        if let Some(old) = work.replaces {
            remove_cache_files(&ctx.cache_dir, ctx.event, old);
        }
        // The photo is indexed whatever happens here; the next regroup groups its faces.
        if let Err(err) = attach(&ctx, photo, &face_ids, &faces) {
            tracing::warn!(
                "could not give the faces of photo {photo} of event {} a person: {err}",
                ctx.event
            );
        }
        Ok(())
    })
    .await
    .map_err(Failure::Environment)?;
    Ok(Step::Indexed)
}

/// Gives the new faces of `photo` (already in the search index) a person where one is near.
fn attach(ctx: &RunCtx, photo: PhotoId, ids: &[FaceId], faces: &[NewFace]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    // Read now, not at the start of the run: the owner may switch people off or correct
    // someone while it runs.
    let event = ctx.store.get_event(ctx.event)?.ok_or(Error::NotFound)?;
    if !event.features.people_enabled {
        return Ok(());
    }
    let index = ensure_index_loaded(&ctx.store, &ctx.registry, ctx.event)?;
    let pairs: Vec<(FaceId, &NewFace)> = ids.iter().copied().zip(faces).collect();
    // `attach_new` read-locks the index only while it looks for neighbours.
    let mut known = ctx.people.lock();
    people::attach_new(&ctx.store, &index, &event, photo, &pairs, &mut known)
}

/// A decoded photo with what was made from it.
struct Decoded {
    img: RgbImage,
    derivs: pf_imaging::Derivatives,
    /// The full JPEG copy of a HEIC.
    full: Option<Vec<u8>>,
    /// EXIF capture time.
    taken_at: Option<i64>,
}

/// Decodes a photo once, then makes its full JPEG copy (HEIC only) and its derivatives from
/// the same pixels. The source bytes are dropped before the encodes to keep the peak down.
///
/// An approved guest upload (`upload`) was a JPEG or a PNG when it was taken; one that holds a
/// HEIC now (swapped on disk) is refused before any decoder runs, so guest bytes never reach
/// libheif.
fn decode(bytes: Vec<u8>, upload: bool) -> std::result::Result<Decoded, Failure> {
    if upload && pf_imaging::sniff_heic(&bytes) {
        return Err(Failure::Content(Error::Image(
            "a guest upload that is not a JPEG or PNG".into(),
        )));
    }
    let photo = pf_imaging::decode_photo(&bytes, MAX_DECODE_PIXELS).map_err(Failure::Content)?;
    drop(bytes);
    encode(photo)
}

/// The full JPEG copy (HEIC only) and the derivatives of a decoded photo.
fn encode(photo: pf_imaging::Photo) -> std::result::Result<Decoded, Failure> {
    let full = match &photo.heic {
        // Encoding fails only for pixels JPEG cannot hold (a side over 65535 px), which no
        // retry fixes: the file's fault, like a failed derivative.
        Some(meta) => {
            Some(pf_imaging::encode_full_jpeg(&photo.image, meta).map_err(Failure::Content)?)
        }
        None => None,
    };
    let derivs = pf_imaging::make_derivatives(&photo.image).map_err(Failure::Content)?;
    Ok(Decoded {
        img: photo.image,
        derivs,
        full,
        taken_at: photo.taken_at,
    })
}

/// Waits for pending selfies; `false` if the run was cancelled meanwhile. An open gate wins.
pub(crate) async fn wait_gate(gate: &InferenceGate, cancel: &Cancel) -> bool {
    tokio::select! {
        biased;
        () = gate.wait_idle() => true,
        () = cancel.cancelled() => false,
    }
}

/// Records or counts a failed file. Returns `false` if the photo folder itself is gone (judged
/// only for a file of the photo folder: a lost uploads folder fails just its own files).
async fn handle_failure(ctx: &Arc<RunCtx>, work: &Work, failure: Failure) -> bool {
    let file = &work.file;
    let (err, content) = match failure {
        Failure::Content(err) => (err, true),
        Failure::Environment(err) => (err, false),
    };
    let (source, path) = source_path(&ctx.dir, &ctx.uploads_dir, ctx.event, &file.rel_path);
    let unchanged = blocking(move || Ok(std::fs::metadata(&path)?))
        .await
        .is_ok_and(|m| m.is_file() && m.len() == file.file_size && mtime_ms(&m) == file.mtime_ms);

    if content && unchanged {
        tracing::warn!("cannot index {}: {err}", file.rel_path);
        let row = IndexErrorRow {
            rel_path: file.rel_path.clone(),
            file_size: file.file_size,
            mtime_ms: file.mtime_ms,
            message: err.to_string(),
            ts: unix_secs(),
        };
        let ctx2 = Arc::clone(ctx);
        let old = work.replaces;
        let recorded = blocking(move || {
            // The file now holds something unusable: its earlier version leaves the index.
            if let Some(old) = old {
                forget_photo(&ctx2, old)?;
                ctx2.changed.store(true, Ordering::SeqCst);
            }
            ctx2.store.record_index_error(ctx2.event, row)
        })
        .await;
        if let Err(e) = recorded {
            note_transient(ctx, file, &e);
        }
        return true;
    }

    if !is_upload(&file.rel_path)
        && blocking(move || Ok(std::fs::read_dir(&source)?))
            .await
            .is_err()
    {
        return false;
    }
    note_transient(ctx, file, &err);
    true
}

fn note_transient(ctx: &RunCtx, file: &FileEntry, err: &Error) {
    tracing::warn!(
        "indexing {} failed, will retry on the next scan: {err}",
        file.rel_path
    );
    let mut t = ctx.transient.lock();
    t.count += 1;
    if t.first.is_none() {
        t.first = Some(format!("{}: {err}", file.rel_path));
    }
}

/// Drops a photo from the search index, the database and the cache, in that order.
fn forget_photo(ctx: &RunCtx, photo: PhotoId) -> Result<()> {
    if let Some(index) = ctx.registry.get(ctx.event) {
        index.write().remove_photos(&HashSet::from([photo]));
    }
    ctx.store.delete_photos(&[photo])?;
    remove_cache_files(&ctx.cache_dir, ctx.event, photo);
    Ok(())
}

/// Drops a photo whose row is already gone from the search index and the cache.
fn forget_photo_files(ctx: &RunCtx, photo: PhotoId) {
    if let Some(index) = ctx.registry.get(ctx.event) {
        index.write().remove_photos(&HashSet::from([photo]));
    }
    remove_cache_files(&ctx.cache_dir, ctx.event, photo);
}

fn write_cache(
    cache_dir: &Path,
    event: EventId,
    photo: PhotoId,
    derivs: &pf_imaging::Derivatives,
    full: Option<&(Vec<u8>, i64)>,
) -> Result<()> {
    let (thumb, preview) = cache_paths(cache_dir, event, photo);
    for (path, bytes) in [(&thumb, &derivs.thumb), (&preview, &derivs.preview)] {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    if let Some((bytes, mtime_ms)) = full {
        write_full_copy(&full_copy_path(cache_dir, event, photo), bytes, *mtime_ms)?;
    }
    Ok(())
}

/// Writes the JPEG copy of a converted photo through `<id>.jpg.tmp` and a rename, so a crash
/// never leaves a partial copy under the final name (and a missing copy is regenerated). The
/// copy takes the source's mtime, which zip entries and `Last-Modified` show.
fn write_full_copy(path: &Path, bytes: &[u8], mtime_ms: i64) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = tmp_path(path);
    let written = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        let mtime = UNIX_EPOCH + Duration::from_millis(u64::try_from(mtime_ms).unwrap_or(0));
        file.set_modified(mtime)?;
        // On disk before the rename, so a crash cannot leave an empty or partial `<id>.jpg`.
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if let Err(err) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

/// `<id>.jpg.tmp` next to `<id>.jpg`.
pub(crate) fn tmp_path(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

/// Deletes a photo's thumbnail, preview and JPEG copy (and any half-written copy);
/// already-missing files are fine.
pub(crate) fn remove_cache_files(cache_dir: &Path, event: EventId, photo: PhotoId) {
    let (thumb, preview) = cache_paths(cache_dir, event, photo);
    let full = full_copy_path(cache_dir, event, photo);
    let full_tmp = tmp_path(&full);
    for path in [thumb, preview, full, full_tmp] {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// JPEG cannot hold a side over 65535 px. Encoding such a decoded HEIC fails the same way
    /// every time, so it is the file's fault (recorded, skipped until it changes), not a
    /// transient error retried on every scan.
    #[test]
    fn a_full_copy_that_cannot_be_encoded_is_a_content_failure() {
        let photo = pf_imaging::Photo {
            image: RgbImage::new(65_536, 1),
            heic: Some(pf_imaging::HeicMeta::default()),
            taken_at: None,
        };
        match encode(photo) {
            Err(Failure::Content(_)) => {}
            Err(Failure::Environment(e)) => panic!("environment failure: {e}"),
            Ok(_) => panic!("a 65536 px wide JPEG was encoded"),
        }
    }
}
