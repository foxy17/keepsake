//! Photo folder scanning and background indexing.
//!
//! [`IndexManager`] runs at most one job per event. A job scans the event's photo folder,
//! diffs it against the database ([`scan_diff`]), drops photos that are gone or changed, then
//! indexes new and changed files on `threads` workers. Each photo is decoded once, its thumbnail
//! and preview are written to the cache, its faces go to the database and straight into the
//! loaded search index, so guests can search while indexing runs.
//!
//! A HEIC (found by content, whatever its extension) also gets a full-size JPEG copy at
//! [`full_copy_path`] and is stored as `converted`; guests are served that copy, and the photo
//! folder is never written to. The copy lives and dies with the photo id: it is replaced when
//! the source changes, deleted with the thumbnail and preview, and a converted photo whose copy
//! is missing is indexed again on the next scan. Files a build without HEIC support recorded as
//! errors ([`pf_imaging::HEIC_UNAVAILABLE`]) are retried once HEIC can be read.
//!
//! Indexing also runs the analysis stage on the decoded pixels (capture time, dHash, and per
//! face landmarks, pose, size, blur and, with the extra models, eyes, quality and smile), and
//! after every pass that changed the event's photos it regroups bursts ([`recompute_cleanup`]).
//!
//! People: while indexing, each new face is given at once the person of its nearest grouped
//! neighbour when one is close enough, and after every pass that changed the event's photos (and
//! every backfill that analysed one) the event's people are regrouped in the background
//! ([`IndexManager::regroup`]): clustered again from every face, with the owner's corrections
//! kept. Neither runs while the event's people grouping is off.
//!
//! An event's photos come from two sources: its photo folder (read-only), and the guest uploads
//! the owner approved, which live in the data folder under `.keepsake-uploads/`
//! (`pf_core::sources`). Indexing, the rebuild and the backfill all read from both.
//!
//! [`IndexManager::rebuild`] makes an indexed event's thumbnails and previews again from their
//! sources (no face detection, same photo ids), replacing each file atomically, then raises the
//! event's derivative revision so guests' phones fetch the new files.
//!
//! [`IndexManager::analyse`] (the backfill) fills in the analysis signals of photos indexed
//! before the analysis stage, or without the extra models: it decodes each source again and
//! gives each new detection's signals to the stored face it overlaps, never adding or removing
//! a photo or a face and never changing an id, a box or an embedding.

mod analyse;
mod cleanup;
mod manager;
mod people;
mod progress;
mod rebuild;
mod scan;
mod signals;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;
use pf_core::types::{EventId, PhotoId};
use pf_core::{AnalyzerSlot, GraderSlot, InferenceGate, Result};
use pf_search::{EventIndex, SearchRegistry};
use pf_store::{IndexErrorRow, PhotoFile, Store};

pub use cleanup::recompute_cleanup;
pub use manager::IndexManager;
#[doc(hidden)]
pub use people::note_regroup_write;
pub use people::people_generation;

/// Everything the indexer needs from the rest of the app.
pub struct IndexerDeps {
    pub store: Store,
    pub analyzer: AnalyzerSlot,
    pub registry: Arc<SearchRegistry>,
    pub gate: Arc<InferenceGate>,
    pub cache_dir: PathBuf,
    pub threads: std::sync::atomic::AtomicUsize,
    /// `<data>/uploads`: approved guest uploads are indexed from below it
    /// (`pf_core::sources::resolve`).
    pub uploads_dir: PathBuf,
    /// The extra models, when they are switched on and loaded.
    pub grader: GraderSlot,
}

impl IndexerDeps {
    fn threads(&self) -> usize {
        self.threads
            .load(std::sync::atomic::Ordering::Relaxed)
            .max(1)
    }
}

/// One image file found on disk, relative to the event's photo folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub rel_path: String,
    pub file_size: u64,
    pub mtime_ms: i64,
}

/// What changed in a photo folder since the last index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanDiff {
    pub new: Vec<FileEntry>,
    pub changed: Vec<(PhotoId, FileEntry)>,
    pub missing: Vec<PhotoId>,
    pub skipped_known_errors: u32,
    pub total_files: u32,
}

/// Walks `dir` and compares it with the indexed photos and the recorded errors.
///
/// Hidden entries and unsupported extensions are skipped; `rel_path`s use forward slashes. A
/// file is unchanged when path, size and mtime match a photo, *changed* when only the path
/// matches, and skipped when it matches a recorded error on all three. If part of the folder
/// cannot be read, `missing` is left empty so an unreadable subfolder never looks like deleted
/// photos. Fails when `dir` itself is missing or unreadable.
pub fn scan_diff(
    dir: &Path,
    known: &[PhotoFile],
    known_errors: &[IndexErrorRow],
) -> Result<ScanDiff> {
    scan::diff(dir, None, known, known_errors, &|_| false).map(|s| s.diff)
}

/// Returns the event's loaded search index, loading it from the database on first use.
pub fn ensure_index_loaded(
    store: &Store,
    registry: &SearchRegistry,
    event: EventId,
) -> Result<Arc<RwLock<EventIndex>>> {
    if let Some(index) = registry.get(event) {
        return Ok(index);
    }
    let faces = store.load_faces(event)?;
    let index = EventIndex::from_faces(
        faces
            .into_iter()
            .map(|f| (f.face_id, f.photo_id, f.embedding)),
    );
    Ok(registry.insert(event, index))
}

/// `(<cache>/<event>/thumb/<photo>.jpg, <cache>/<event>/preview/<photo>.jpg)`.
pub fn cache_paths(cache_dir: &Path, event: EventId, photo: PhotoId) -> (PathBuf, PathBuf) {
    let base = cache_dir.join(event.to_string());
    let file = format!("{photo}.jpg");
    (
        base.join("thumb").join(&file),
        base.join("preview").join(file),
    )
}

/// `<cache>/<event>/full/<photo>.jpg`: the JPEG copy of a converted (HEIC) photo.
pub fn full_copy_path(cache_dir: &Path, event: EventId, photo: PhotoId) -> PathBuf {
    cache_dir
        .join(event.to_string())
        .join("full")
        .join(format!("{photo}.jpg"))
}

/// `<cache>/<event>/cover`: the phone-sized cover lives here.
pub fn cover_dir(cache_dir: &Path, event: EventId) -> PathBuf {
    cache_dir.join(event.to_string()).join("cover")
}

/// `<cache>/<event>/cover/<photo>.v2.jpg`. The `v2` is the cover format: a cover stored under
/// an older name (`<photo>.jpg`, made from a preview the decoder misread, so its colours are
/// wrong) is never served, and is deleted when the new one is made.
pub fn cover_path(cache_dir: &Path, event: EventId, photo: PhotoId) -> PathBuf {
    cover_dir(cache_dir, event).join(format!("{photo}.v2.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_core::config::EMBED_DIM;
    use pf_core::types::BBox;
    use pf_store::{NewEvent, NewFace, NewPhoto};

    fn one_hot(i: usize) -> Vec<f32> {
        let mut v = vec![0.0; EMBED_DIM];
        v[i] = 1.0;
        v
    }

    fn add_photo(store: &Store, event: EventId, rel_path: &str, embedding: Vec<f32>) {
        store
            .insert_photo(
                NewPhoto {
                    event_id: event,
                    rel_path: rel_path.into(),
                    file_size: 10,
                    mtime_ms: 1,
                    width: 100,
                    height: 100,
                    indexed_at: 1,
                    converted: false,
                    analysis: None,
                },
                &[NewFace {
                    bbox: BBox {
                        x: 0.0,
                        y: 0.0,
                        w: 50.0,
                        h: 50.0,
                    },
                    det_score: 0.99,
                    embedding,
                    signals: None,
                }],
            )
            .unwrap();
    }

    #[test]
    fn cache_paths_layout() {
        let cache = Path::new("cache");
        let (thumb, preview) = cache_paths(cache, 7, 42);
        assert_eq!(thumb, cache.join("7").join("thumb").join("42.jpg"));
        assert_eq!(preview, cache.join("7").join("preview").join("42.jpg"));
    }

    #[test]
    fn full_copy_path_layout() {
        let cache = Path::new("cache");
        assert_eq!(
            full_copy_path(cache, 7, 42),
            cache.join("7").join("full").join("42.jpg")
        );
    }

    #[test]
    fn cover_path_layout() {
        let cache = Path::new("cache");
        assert_eq!(
            cover_path(cache, 7, 42),
            cache.join("7").join("cover").join("42.v2.jpg")
        );
        assert_eq!(cover_dir(cache, 7), cache.join("7").join("cover"));
    }

    #[test]
    fn ensure_index_loaded_reads_db_once() {
        let store = Store::open_in_memory().unwrap();
        let event = store
            .create_event(NewEvent {
                slug: "party".into(),
                name: "Party".into(),
                photo_dir: "C:/photos".into(),
                password_hash: "x".into(),
                created_at: 1,
            })
            .unwrap()
            .id;
        add_photo(&store, event, "a.jpg", one_hot(1));
        let registry = SearchRegistry::new();

        let first = ensure_index_loaded(&store, &registry, event).unwrap();
        assert_eq!(first.read().len(), 1);

        // A face added after the first load must not be picked up: the second call reuses
        // the registry entry instead of reading the database again.
        add_photo(&store, event, "b.jpg", one_hot(2));
        let second = ensure_index_loaded(&store, &registry, event).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(second.read().len(), 1);
    }
}
