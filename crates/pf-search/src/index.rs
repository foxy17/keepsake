//! Flat per-event face index with cosine search and query expansion.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use pf_core::config::{EMBED_DIM, EXPAND_MIN_SCORE, EXPAND_TOP_K};
use pf_core::types::{FaceId, PhotoId};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhotoMatch {
    pub photo_id: PhotoId,
    pub score: f32,
}

/// All face embeddings of one event. Embeddings are stored back to back in one
/// `Vec<f32>` (`len * EMBED_DIM`), with face and photo ids in parallel vectors.
/// Embeddings and queries are expected to be L2-normalized, so a dot product is the
/// cosine similarity.
#[derive(Default)]
pub struct EventIndex {
    embeddings: Vec<f32>,
    face_ids: Vec<FaceId>,
    photo_ids: Vec<PhotoId>,
}

impl EventIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_faces(rows: impl IntoIterator<Item = (FaceId, PhotoId, Vec<f32>)>) -> Self {
        let mut index = Self::new();
        for (face, photo, embedding) in rows {
            index.push(face, photo, &embedding);
        }
        index
    }

    /// Panics if `embedding` is not `EMBED_DIM` long.
    pub fn push(&mut self, face: FaceId, photo: PhotoId, embedding: &[f32]) {
        assert_eq!(embedding.len(), EMBED_DIM, "embedding length");
        self.embeddings.extend_from_slice(embedding);
        self.face_ids.push(face);
        self.photo_ids.push(photo);
    }

    /// Drops every face that belongs to one of `ids`.
    pub fn remove_photos(&mut self, ids: &HashSet<PhotoId>) {
        if ids.is_empty() {
            return;
        }
        let mut kept = 0;
        for i in 0..self.len() {
            if ids.contains(&self.photo_ids[i]) {
                continue;
            }
            if kept != i {
                self.face_ids[kept] = self.face_ids[i];
                self.photo_ids[kept] = self.photo_ids[i];
                self.embeddings
                    .copy_within(i * EMBED_DIM..(i + 1) * EMBED_DIM, kept * EMBED_DIM);
            }
            kept += 1;
        }
        self.face_ids.truncate(kept);
        self.photo_ids.truncate(kept);
        self.embeddings.truncate(kept * EMBED_DIM);
    }

    /// Number of faces.
    pub fn len(&self) -> usize {
        self.face_ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.face_ids.is_empty()
    }

    /// Photos with a face scoring at least `threshold` against `query`, each with its best
    /// face's score, sorted by score descending then photo id ascending.
    pub fn search(&self, query: &[f32], threshold: f32) -> Vec<PhotoMatch> {
        let scores = self.scores(query);
        let mut best = HashMap::new();
        self.collect_best(&scores, threshold, &mut best);
        sorted(best)
    }

    /// `normalize(query + the EXPAND_TOP_K best faces scoring >= EXPAND_MIN_SCORE)`,
    /// or `query` unchanged when no face qualifies.
    pub fn expand_query(&self, query: &[f32]) -> Vec<f32> {
        let scores = self.scores(query);
        self.expand_from_scores(query, &scores)
            .unwrap_or_else(|| query.to_vec())
    }

    /// Union of `search(selfie)` and `search(expand_query(selfie))`, keeping the higher
    /// score per photo.
    pub fn search_expanded(&self, selfie: &[f32], threshold: f32) -> Vec<PhotoMatch> {
        self.search_expanded_excluding(selfie, threshold, &HashSet::new())
    }

    /// `search_expanded` as if no face of a photo in `excluded` were in the index: those faces
    /// neither match nor feed the query expansion. The index itself is not changed.
    pub fn search_expanded_excluding(
        &self,
        selfie: &[f32],
        threshold: f32,
        excluded: &HashSet<PhotoId>,
    ) -> Vec<PhotoMatch> {
        let scores = self.scores_excluding(selfie, excluded);
        let mut best = HashMap::new();
        self.collect_best(&scores, threshold, &mut best);
        if let Some(expanded) = self.expand_from_scores(selfie, &scores) {
            let scores = self.scores_excluding(&expanded, excluded);
            self.collect_best(&scores, threshold, &mut best);
        }
        sorted(best)
    }

    /// Direct matches close enough to the best face to matter for identity ambiguity.
    pub fn closest_candidates(&self, query: &[f32], minimum: f32, margin: f32) -> Vec<FaceId> {
        let scores = self.scores(query);
        let best = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        if best < minimum {
            return Vec::new();
        }
        self.face_ids
            .iter()
            .zip(scores)
            .filter_map(|(&id, score)| (best - score <= margin).then_some(id))
            .collect()
    }

    /// The `k` stored faces nearest to `query` by cosine, best first. Equal cosines go to the
    /// lower face id; a NaN score never makes the list.
    pub fn nearest_faces(&self, query: &[f32], k: usize) -> Vec<(FaceId, PhotoId, f32)> {
        if k == 0 || self.is_empty() {
            return Vec::new();
        }
        let scores = self.scores(query);
        let mut top: Vec<(f32, usize)> = scores
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_nan())
            .map(|(i, &s)| (s, i))
            .collect();
        let by_rank = |a: &(f32, usize), b: &(f32, usize)| {
            b.0.total_cmp(&a.0)
                .then_with(|| self.face_ids[a.1].cmp(&self.face_ids[b.1]))
        };
        if top.len() > k {
            top.select_nth_unstable_by(k - 1, by_rank);
            top.truncate(k);
        }
        top.sort_unstable_by(by_rank);
        top.into_iter()
            .map(|(s, i)| (self.face_ids[i], self.photo_ids[i], s))
            .collect()
    }

    /// Cosine score of every face against `query`, in storage order.
    fn scores(&self, query: &[f32]) -> Vec<f32> {
        assert_eq!(query.len(), EMBED_DIM, "query length");
        self.embeddings
            .as_chunks::<EMBED_DIM>()
            .0
            .iter()
            .map(|face| dot(face, query))
            .collect()
    }

    /// `scores`, with NaN for every face of an excluded photo. NaN compares false against any
    /// threshold, so such a face can neither match nor be picked for expansion.
    fn scores_excluding(&self, query: &[f32], excluded: &HashSet<PhotoId>) -> Vec<f32> {
        let mut scores = self.scores(query);
        if !excluded.is_empty() {
            for (score, photo) in scores.iter_mut().zip(&self.photo_ids) {
                if excluded.contains(photo) {
                    *score = f32::NAN;
                }
            }
        }
        scores
    }

    /// Merges faces scoring >= `threshold` into `best`, keeping the max per photo.
    fn collect_best(&self, scores: &[f32], threshold: f32, best: &mut HashMap<PhotoId, f32>) {
        for (&score, &photo) in scores.iter().zip(&self.photo_ids) {
            if score >= threshold {
                best.entry(photo)
                    .and_modify(|s: &mut f32| *s = s.max(score))
                    .or_insert(score);
            }
        }
    }

    /// The expanded query, or `None` when no face scores >= `EXPAND_MIN_SCORE`.
    fn expand_from_scores(&self, query: &[f32], scores: &[f32]) -> Option<Vec<f32>> {
        let mut top: Vec<(f32, usize)> = scores
            .iter()
            .enumerate()
            .filter(|&(_, &s)| s >= EXPAND_MIN_SCORE)
            .map(|(i, &s)| (s, i))
            .collect();
        if top.is_empty() {
            return None;
        }
        // Highest score first; ties go to the lower face id so the pick is deterministic.
        let by_rank = |a: &(f32, usize), b: &(f32, usize)| {
            b.0.total_cmp(&a.0)
                .then_with(|| self.face_ids[a.1].cmp(&self.face_ids[b.1]))
        };
        if top.len() > EXPAND_TOP_K {
            top.select_nth_unstable_by(EXPAND_TOP_K - 1, by_rank);
            top.truncate(EXPAND_TOP_K);
        }
        let mut sum = query.to_vec();
        for &(_, i) in &top {
            let face = &self.embeddings[i * EMBED_DIM..(i + 1) * EMBED_DIM];
            for (s, f) in sum.iter_mut().zip(face) {
                *s += f;
            }
        }
        Some(normalize(sum))
    }
}

fn sorted(best: HashMap<PhotoId, f32>) -> Vec<PhotoMatch> {
    let mut out: Vec<PhotoMatch> = best
        .into_iter()
        .map(|(photo_id, score)| PhotoMatch { photo_id, score })
        .collect();
    out.sort_unstable_by(|a, b| match b.score.total_cmp(&a.score) {
        Ordering::Equal => a.photo_id.cmp(&b.photo_id),
        o => o,
    });
    out
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = dot(&v, &v).sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

/// Dot product with eight independent accumulators so the compiler can vectorize it.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 8;
    let mut acc = [0.0f32; LANES];
    let (a_chunks, a_tail) = a.as_chunks::<LANES>();
    let (b_chunks, b_tail) = b.as_chunks::<LANES>();
    let tail: f32 = a_tail.iter().zip(b_tail).map(|(x, y)| x * y).sum();
    for (x, y) in a_chunks.iter().zip(b_chunks) {
        for ((acc, x), y) in acc.iter_mut().zip(x).zip(y) {
            *acc += x * y;
        }
    }
    acc.iter().sum::<f32>() + tail
}
