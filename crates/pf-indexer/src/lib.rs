//! Photo folder scanning and background indexing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;
use pf_core::api::{IndexState, IndexStatus};
use pf_core::types::{EventId, PhotoId};
use pf_core::{AnalyzerSlot, Error, InferenceGate, Result};
use pf_search::{EventIndex, SearchRegistry};
use pf_store::{IndexErrorRow, PhotoFile, Store};

/// Everything the indexer needs from the rest of the app.
pub struct IndexerDeps {
    pub store: Store,
    pub analyzer: AnalyzerSlot,
    pub registry: Arc<SearchRegistry>,
    pub gate: Arc<InferenceGate>,
    pub cache_dir: PathBuf,
    pub threads: usize,
}

/// Owns the background indexing jobs, at most one per event.
pub struct IndexManager {
    deps: IndexerDeps,
}

impl IndexManager {
    pub fn new(deps: IndexerDeps) -> Arc<Self> {
        Arc::new(Self { deps })
    }

    /// Starts a background scan + index of `event`; a no-op if one is already running.
    /// `Err(Invalid("models_not_ready"))` if the analyzer slot is empty, `Err(NotFound)` for an
    /// unknown event.
    pub fn start(self: &Arc<Self>, event: EventId) -> Result<()> {
        let _ = event;
        Err(Error::Invalid("not_implemented".into()))
    }

    /// Asks the event's workers to finish their current photo, then stop.
    pub fn pause(&self, event: EventId) {
        let _ = event;
    }

    pub fn status(&self, event: EventId) -> IndexStatus {
        let counts = self.deps.store.event_counts(event).unwrap_or_default();
        IndexStatus {
            state: IndexState::Idle,
            total: counts.photos,
            done: counts.photos,
            faces: counts.faces,
            errors: 0,
            photos_per_sec: 0.0,
            eta_secs: None,
            message: None,
        }
    }

    /// Stops the event's job and waits for it to finish; call before deleting an event.
    pub async fn forget(&self, event: EventId) {
        let _ = event;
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
pub fn scan_diff(
    dir: &Path,
    known: &[PhotoFile],
    known_errors: &[IndexErrorRow],
) -> Result<ScanDiff> {
    let _ = (dir, known, known_errors);
    todo!("Task 13")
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
