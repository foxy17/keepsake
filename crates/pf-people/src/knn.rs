//! Exact k-nearest-neighbour search over unit-length face embeddings.
//!
//! Brute force: a wedding has some thousands to tens of thousands of faces, few enough to compare
//! every pair. Query rows are taken in blocks so each candidate is read from memory once per block
//! rather than once per row, and the rows are split over threads with `std::thread::scope`. The
//! result does not depend on the thread count: each pair's cosine is computed the same way
//! wherever it is computed, and ties go to the lower index.

/// Query rows compared against every candidate in one pass (64 rows of 512 floats is 128 KiB).
const BLOCK: usize = 64;

/// For each vector its `k` nearest others by cosine, best first (the vectors are unit length).
pub fn knn(embeddings: &[&[f32]], k: usize, threads: usize) -> Vec<Vec<(u32, f32)>> {
    // One contiguous copy, rows padded to the longest vector.
    let dim = embeddings.iter().map(|e| e.len()).max().unwrap_or(0).max(1);
    let mut flat = vec![0.0f32; embeddings.len() * dim];
    for (row, e) in flat.chunks_exact_mut(dim).zip(embeddings) {
        row[..e.len()].copy_from_slice(e);
    }
    knn_flat(&flat, dim, k, threads)
}

/// `knn` over vectors stored back to back, `dim` floats each, used where they are already in one
/// buffer so no second copy is made.
pub(crate) fn knn_flat(flat: &[f32], dim: usize, k: usize, threads: usize) -> Vec<Vec<(u32, f32)>> {
    let dim = dim.max(1);
    let n = flat.len() / dim;
    let k = k.min(n.saturating_sub(1));
    let mut out = vec![Vec::new(); n];
    if k == 0 {
        return out;
    }
    let per = n.div_ceil(threads.clamp(1, n));
    std::thread::scope(|scope| {
        for (t, rows) in out.chunks_mut(per).enumerate() {
            scope.spawn(move || {
                for (b, block) in rows.chunks_mut(BLOCK).enumerate() {
                    search_block(flat, dim, t * per + b * BLOCK, block, k);
                }
            });
        }
    });
    out
}

/// Fills `out` with the neighbours of rows `first..first + out.len()`.
fn search_block(flat: &[f32], dim: usize, first: usize, out: &mut [Vec<(u32, f32)>], k: usize) {
    let mut best: Vec<TopK> = (0..out.len()).map(|_| TopK::new(k)).collect();
    let queries = &flat[first * dim..(first + out.len()) * dim];
    for (j, cand) in flat.chunks_exact(dim).enumerate() {
        for (r, (query, top)) in queries.chunks_exact(dim).zip(&mut best).enumerate() {
            if first + r != j {
                top.offer(j as u32, emb_dot(query, cand));
            }
        }
    }
    for (o, top) in out.iter_mut().zip(best) {
        *o = top.items;
    }
}

/// The best `k` seen so far, best first. Candidates arrive in ascending index, so on equal
/// cosines the one already held (the lower index) stays ahead.
struct TopK {
    k: usize,
    items: Vec<(u32, f32)>,
}

impl TopK {
    fn new(k: usize) -> Self {
        Self {
            k,
            items: Vec::with_capacity(k + 1),
        }
    }

    fn offer(&mut self, j: u32, s: f32) {
        if s.is_nan() || (self.items.len() == self.k && s <= self.items[self.k - 1].1) {
            return;
        }
        let at = self.items.partition_point(|e| e.1 >= s);
        self.items.insert(at, (j, s));
        self.items.truncate(self.k);
    }
}

/// Dot product with a fixed summation order (16 lanes, then the tail), which the compiler turns
/// into SIMD. `emb_dot(a, b) == emb_dot(b, a)` exactly.
pub(crate) fn emb_dot(a: &[f32], b: &[f32]) -> f32 {
    const L: usize = 16;
    let len = a.len().min(b.len());
    let (a, b) = (&a[..len], &b[..len]);
    let mut acc = [0.0f32; L];
    let ((ca, ra), (cb, rb)) = (a.as_chunks::<L>(), b.as_chunks::<L>());
    let tail: f32 = ra.iter().zip(rb).map(|(x, y)| x * y).sum();
    for (x, y) in ca.iter().zip(cb) {
        for ((s, x), y) in acc.iter_mut().zip(x).zip(y) {
            *s += x * y;
        }
    }
    acc.iter().sum::<f32>() + tail
}

/// `v` scaled to unit length; a zero vector stays zero.
pub(crate) fn emb_unit(v: &[f32]) -> Vec<f32> {
    let norm = emb_dot(v, v).sqrt();
    if norm > 0.0 && norm.is_finite() {
        v.iter().map(|x| x / norm).collect()
    } else {
        vec![0.0; v.len()]
    }
}
