//! Sharpness of a face crop: variance of the Laplacian.

use image::RgbImage;

/// Variance of the 3x3 Laplacian (kernel 0 1 0 / 1 -4 1 / 0 1 0) over the luma of `img`, border pixels left out.
///
/// Luma is Rec. 601 (`0.299 R + 0.587 G + 0.114 B`), on the 0..=255 scale. Images smaller than
/// 3x3 give 0.0.
pub fn laplacian_variance(img: &RgbImage) -> f32 {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < 3 || h < 3 {
        return 0.0;
    }
    let luma: Vec<f64> = img
        .as_raw()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64)
        .collect();
    let (mut sum, mut sum_sq) = (0.0f64, 0.0f64);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let c = luma[i];
            // Written as differences so a flat image gives exactly 0.
            let v = (luma[i - w] - c) + (luma[i + w] - c) + (luma[i - 1] - c) + (luma[i + 1] - c);
            sum += v;
            sum_sq += v * v;
        }
    }
    let n = ((w - 2) * (h - 2)) as f64;
    let mean = sum / n;
    (sum_sq / n - mean * mean).max(0.0) as f32
}
