//! Bursts of near-identical photos, their best frames, and which frames to hide.

use pf_core::api::{EyeState, Strictness};
use pf_core::config::{
    BLUR_MIN_EYE_PX, BLUR_SEVERE_BELOW, BURST_DHASH_MAX, BURST_FACE_COS_MIN, BURST_FACE_IOU_MIN,
    BURST_GAP_SECS, HIDE_MARGIN,
};
use pf_core::types::{BBox, FaceSignals, PhotoId};

use crate::dhash::hamming;
use crate::eyes::eye_state;
use crate::pose::eye_distance;
use crate::score::photo_score;
use crate::size::iou;

/// One main subject of a photo.
#[derive(Clone, Debug, PartialEq)]
pub struct BurstFace {
    /// Fractions of the photo's width and height.
    pub bbox: BBox,
    pub embedding: Vec<f32>,
    pub signals: FaceSignals,
}

/// What burst grouping needs to know about one photo.
#[derive(Clone, Debug, PartialEq)]
pub struct BurstPhoto {
    pub id: PhotoId,
    pub rel_path: String,
    pub taken_at: Option<i64>,
    pub taken_exif: bool,
    pub dhash: Option<u64>,
    /// Main subjects only.
    pub faces: Vec<BurstFace>,
}

/// The cleanup columns of one photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CleanupRow {
    pub id: PhotoId,
    /// Smallest photo id of the burst; `None` outside any burst.
    pub burst_id: Option<PhotoId>,
    pub burst_best: bool,
    pub score: Option<f32>,
    pub auto_hidden: bool,
}

/// Groups `photos` into bursts, picks each burst's best frame and decides which frames are
/// hidden. One row per input photo, in input order.
///
/// Photos are taken in `(taken_at, rel_path)` order; a photo without `taken_at` is in no burst.
/// Neighbours are linked when both have a time of the same kind (EXIF or file) and are at most
/// `BURST_GAP_SECS` apart. Two photos with EXIF times are then linked when their dHashes are
/// within the strictness's `BURST_DHASH_MAX`, or when they show the same people in about the
/// same places. Two photos with file times are linked only when their dHashes are within the
/// Strict limit, whatever the strictness. File times say little about when a photo was taken
/// (downloads and copies get them too), so only near copies count. A run of two or more linked
/// photos is a burst.
pub fn plan_cleanup(photos: &[BurstPhoto], strictness: Strictness) -> Vec<CleanupRow> {
    let idx = strictness.idx();
    let mut rows: Vec<CleanupRow> = photos
        .iter()
        .map(|p| CleanupRow {
            id: p.id,
            burst_id: None,
            burst_best: false,
            score: photo_score(&p.faces.iter().map(|f| f.signals).collect::<Vec<_>>()),
            auto_hidden: false,
        })
        .collect();

    let mut order: Vec<usize> = (0..photos.len())
        .filter(|&i| photos[i].taken_at.is_some())
        .collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&photos[a], &photos[b]);
        (a.taken_at, &a.rel_path, a.id).cmp(&(b.taken_at, &b.rel_path, b.id))
    });

    let mut start = 0;
    for end in 1..=order.len() {
        if end < order.len() && linked(&photos[order[end - 1]], &photos[order[end]], idx) {
            continue;
        }
        let run = &order[start..end];
        if run.len() >= 2 {
            mark_burst(photos, &mut rows, run, idx);
        }
        start = end;
    }

    for (row, p) in rows.iter_mut().zip(photos) {
        if row.burst_id.is_none() {
            // A lone photo is hidden only when every main subject is severely blurred (a face
            // too small for a blur verdict is not).
            row.auto_hidden =
                !p.faces.is_empty() && p.faces.iter().all(|f| severely_blurred(&f.signals, idx));
        }
    }
    rows
}

/// Sets the burst id, the best frame and the hidden flags of one burst (`run`, in burst order).
fn mark_burst(photos: &[BurstPhoto], rows: &mut [CleanupRow], run: &[usize], idx: usize) {
    let burst_id = run.iter().map(|&i| photos[i].id).min();
    // `None` ranks lowest; a later frame must beat the best so far to replace it.
    let rank = |i: usize| {
        rows[i]
            .score
            .filter(|s| !s.is_nan())
            .unwrap_or(f32::NEG_INFINITY)
    };
    let mut best = run[0];
    for &i in &run[1..] {
        if rank(i) > rank(best) {
            best = i;
        }
    }
    let best_score = rows[best].score;
    for &i in run {
        let row = &mut rows[i];
        row.burst_id = burst_id;
        row.burst_best = i == best;
        row.auto_hidden = match (row.score, best_score) {
            (Some(s), Some(b)) if i != best => {
                has_fault(&photos[i], idx) && b - s >= HIDE_MARGIN[idx]
            }
            _ => false,
        };
    }
}

/// A main subject has closed eyes or is severely blurred (see [`severely_blurred`]).
fn has_fault(p: &BurstPhoto, idx: usize) -> bool {
    p.faces.iter().any(|f| {
        let s = &f.signals;
        eye_state(s.extras.eye_ratio, s.extras.smile, s.yaw, s.pitch) == EyeState::Closed
            || severely_blurred(s, idx)
    })
}

/// The face reads as severely blurred and is large enough for that reading to mean something.
/// A face whose eyes are under `BLUR_MIN_EYE_PX` apart is upscaled into its aligned crop, which
/// reads as blur however sharp it is, so it gets no blur verdict.
fn severely_blurred(s: &FaceSignals, idx: usize) -> bool {
    eye_distance(&s.landmarks) >= BLUR_MIN_EYE_PX && s.blur < BLUR_SEVERE_BELOW[idx]
}

/// Whether two photos next to each other in capture order belong to one burst.
fn linked(a: &BurstPhoto, b: &BurstPhoto, idx: usize) -> bool {
    let (Some(ta), Some(tb)) = (a.taken_at, b.taken_at) else {
        return false;
    };
    if a.taken_exif != b.taken_exif || ta.abs_diff(tb) > BURST_GAP_SECS.unsigned_abs() {
        return false;
    }
    // File times: near copies only, at the Strict limit; never by the people in them.
    let limit = if a.taken_exif {
        BURST_DHASH_MAX[idx]
    } else {
        BURST_DHASH_MAX[Strictness::Strict.idx()]
    };
    let alike = match (a.dhash, b.dhash) {
        (Some(ha), Some(hb)) => hamming(ha, hb) <= limit,
        _ => false,
    };
    alike || (a.taken_exif && same_people(&a.faces, &b.faces))
}

/// Both photos have the same number of faces (at least one), and a greedy one-to-one matching,
/// best cosine first, over the pairs that are alike enough (cosine at least
/// `BURST_FACE_COS_MIN`, box overlap at least `BURST_FACE_IOU_MIN`) pairs every face.
fn same_people(a: &[BurstFace], b: &[BurstFace]) -> bool {
    if a.is_empty() || a.len() != b.len() {
        return false;
    }
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (i, fa) in a.iter().enumerate() {
        for (j, fb) in b.iter().enumerate() {
            let cos = cosine(&fa.embedding, &fb.embedding);
            if cos >= BURST_FACE_COS_MIN && iou(&fa.bbox, &fb.bbox) >= BURST_FACE_IOU_MIN {
                pairs.push((cos, i, j));
            }
        }
    }
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
    let (mut used_a, mut used_b) = (vec![false; a.len()], vec![false; b.len()]);
    let mut matched = 0;
    for (_, i, j) in pairs {
        if !used_a[i] && !used_b[j] {
            used_a[i] = true;
            used_b[j] = true;
            matched += 1;
        }
    }
    matched == a.len()
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}
