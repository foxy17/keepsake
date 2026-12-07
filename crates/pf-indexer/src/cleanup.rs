//! Regrouping an event's bursts from the stored signals.

use parking_lot::Mutex;
use pf_analysis::{BurstFace, BurstPhoto, is_main, plan_cleanup};
use pf_core::types::{BBox, EventId};
use pf_core::{Error, Result};
use pf_store::{CleanupInput, CleanupUpdate, Store};

/// Held for a whole recompute (read, plan, write). Indexing's post-run regroup and a settings
/// save can recompute the same event at once; without it, the one that read the older settings
/// or photos could write its plan last. Process-wide is enough: a recompute is short.
static RECOMPUTE: Mutex<()> = Mutex::new(());

/// Recomputes the event's bursts, photo scores, best frames and hidden flags from the stored
/// signals, with the event's background-face ratio and cleanup strictness. Blocking. Photo and
/// face ids never change; only the four cleanup columns are written. Recomputes run one at a
/// time.
pub fn recompute_cleanup(store: &Store, event: EventId) -> Result<()> {
    let _one_at_a_time = RECOMPUTE.lock();
    let features = store.get_event(event)?.ok_or(Error::NotFound)?.features;
    let photos: Vec<BurstPhoto> = store
        .cleanup_inputs(event)?
        .into_iter()
        .map(|p| burst_photo(p, features.bg_face_ratio))
        .collect();
    let rows: Vec<CleanupUpdate> = plan_cleanup(&photos, features.cleanup_strictness)
        .into_iter()
        .map(|r| CleanupUpdate {
            id: r.id,
            burst_id: r.burst_id,
            burst_best: r.burst_best,
            score: r.score,
            auto_hidden: r.auto_hidden,
        })
        .collect();
    store.apply_cleanup(event, &rows)
}

/// A stored photo as burst grouping sees it: its main subjects only, boxes as fractions of the
/// photo's width and height.
fn burst_photo(p: CleanupInput, bg_face_ratio: f32) -> BurstPhoto {
    let (w, h) = (p.width.max(1) as f32, p.height.max(1) as f32);
    BurstPhoto {
        id: p.id,
        rel_path: p.rel_path,
        taken_at: p.taken_at,
        taken_exif: p.taken_exif,
        dhash: p.dhash,
        faces: p
            .faces
            .into_iter()
            .filter(|f| is_main(f.signals.rel_size, bg_face_ratio))
            .map(|f| BurstFace {
                bbox: BBox {
                    x: f.bbox.x / w,
                    y: f.bbox.y / h,
                    w: f.bbox.w / w,
                    h: f.bbox.h / h,
                },
                embedding: f.embedding,
                signals: f.signals,
            })
            .collect(),
    }
}
