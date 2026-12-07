//! Difference hash: a 64-bit fingerprint of a photo's coarse brightness layout.

use image::RgbImage;

const COLS: usize = 9;
const ROWS: usize = 8;

/// Differences smaller than this (in luma levels) count as equal, so rounding in the box
/// filter cannot turn a flat area into noise bits.
const EQUAL_WITHIN: f64 = 1e-6;

/// 64-bit difference hash: greyscale (Rec. 601 luma), resized to 9x8 with a box filter, one bit
/// per horizontally adjacent pair (left brighter = 1), row by row, most significant bit first.
pub fn dhash(img: &RgbImage) -> u64 {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return 0;
    }
    let cols = coverage(w, COLS);
    let rows = coverage(h, ROWS);
    // Weighted luma sums per cell; every cell has the same area, divided out at the end so the
    // tolerance is in luma levels.
    let mut cells = [[0f64; COLS]; ROWS];
    let mut line = [0f64; COLS];
    for (pixels, row_weights) in img.rows().zip(&rows) {
        line.fill(0.0);
        for (p, col_weights) in pixels.zip(&cols) {
            let p = p.0;
            let luma = 0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2]);
            for &(c, wt) in col_weights {
                line[c] += luma * wt;
            }
        }
        for &(r, wt) in row_weights {
            for (cell, v) in cells[r].iter_mut().zip(line) {
                *cell += v * wt;
            }
        }
    }
    let area = f64::from(w) / COLS as f64 * f64::from(h) / ROWS as f64;
    let mut hash = 0u64;
    for row in &cells {
        for pair in row.windows(2) {
            let brighter = (pair[0] - pair[1]) / area > EQUAL_WITHIN;
            hash = (hash << 1) | u64::from(brighter);
        }
    }
    hash
}

/// For each of `src` source pixels, the output cells it overlaps and by how much, when `src`
/// pixels are squeezed (or stretched) into `dst` equal cells.
fn coverage(src: u32, dst: usize) -> Vec<Vec<(usize, f64)>> {
    let scale = dst as f64 / f64::from(src);
    (0..src)
        .map(|i| {
            // Source pixel i spans [i, i + 1), which is [a, b) in cell units.
            let (a, b) = (f64::from(i) * scale, f64::from(i + 1) * scale);
            let first = a.floor() as usize;
            let last = ((b.ceil() as usize).max(first + 1)).min(dst);
            (first..last)
                .filter_map(|c| {
                    let overlap = b.min(c as f64 + 1.0) - a.max(c as f64);
                    (overlap > 0.0).then_some((c, overlap / scale))
                })
                .collect()
        })
        .collect()
}

/// Number of bits in which two hashes differ.
pub fn hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}
