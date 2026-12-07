//! 5-point face alignment to the 112x112 ArcFace template (InsightFace `norm_crop`).

use image::{Rgb, RgbImage};

/// Side of the aligned crop.
pub const ALIGNED_SIZE: u32 = 112;

/// InsightFace `arcface_dst`: left eye, right eye, nose tip, left and right mouth corners.
pub const ARCFACE_TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

/// Least-squares similarity transform (rotation, uniform scale, translation; no reflection)
/// taking `src` onto `dst`, as a 2x3 matrix `[[a, -b, tx], [b, a, ty]]`.
///
/// This is Umeyama's method with the reflection correction (scikit-image
/// `SimilarityTransform.estimate`, which InsightFace uses). In 2-D it reduces to the complex
/// least-squares fit `dst ≈ c·src + t`, solved here in closed form.
pub fn estimate_similarity(src: &[[f32; 2]; 5], dst: &[[f32; 2]; 5]) -> [[f32; 3]; 2] {
    let n = src.len() as f64;
    let mean = |pts: &[[f32; 2]; 5]| {
        let (sx, sy) = pts
            .iter()
            .fold((0.0, 0.0), |(x, y), p| (x + p[0] as f64, y + p[1] as f64));
        (sx / n, sy / n)
    };
    let (smx, smy) = mean(src);
    let (dmx, dmy) = mean(dst);

    // c = Σ conj(s)·d / Σ |s|² over demeaned points.
    let (mut re, mut im, mut var) = (0.0f64, 0.0f64, 0.0f64);
    for (s, d) in src.iter().zip(dst.iter()) {
        let (sx, sy) = (s[0] as f64 - smx, s[1] as f64 - smy);
        let (dx, dy) = (d[0] as f64 - dmx, d[1] as f64 - dmy);
        re += sx * dx + sy * dy;
        im += sx * dy - sy * dx;
        var += sx * sx + sy * sy;
    }
    let (a, b) = if var > 0.0 {
        (re / var, im / var)
    } else {
        (1.0, 0.0)
    };
    let tx = dmx - (a * smx - b * smy);
    let ty = dmy - (b * smx + a * smy);
    [
        [a as f32, -b as f32, tx as f32],
        [b as f32, a as f32, ty as f32],
    ]
}

/// Warps `img` so that `landmarks` land on `ARCFACE_TEMPLATE`, producing a 112x112 crop.
pub fn align_face(img: &RgbImage, landmarks: &[[f32; 2]; 5]) -> RgbImage {
    let m = estimate_similarity(landmarks, &ARCFACE_TEMPLATE);
    warp_affine(img, &m, ALIGNED_SIZE, ALIGNED_SIZE)
}

/// Applies the 2x3 affine `m` (image pixels to output pixels) to `img`, producing a
/// `width`x`height` image.
///
/// Inverse-maps every output pixel into `img` and samples bilinearly with integer pixel
/// centres and a black border (OpenCV `warpAffine` defaults).
pub fn warp_affine(img: &RgbImage, m: &[[f32; 3]; 2], width: u32, height: u32) -> RgbImage {
    let [[a, b, c], [d, e, f]] = m.map(|r| r.map(|v| v as f64));
    let det = a * e - b * d;
    let mut out = RgbImage::new(width, height);
    if det.abs() < 1e-12 {
        return out;
    }
    // Inverse of [[a, b], [d, e]] and of the translation.
    let (ia, ib, id, ie) = (e / det, -b / det, -d / det, a / det);
    let (ic, i_f) = (-(ia * c + ib * f), -(id * c + ie * f));

    let (w, h) = (img.width() as i64, img.height() as i64);
    let raw = img.as_raw();
    let fetch = |x: i64, y: i64, ch: usize| -> f64 {
        if x < 0 || y < 0 || x >= w || y >= h {
            0.0
        } else {
            raw[((y * w + x) * 3) as usize + ch] as f64
        }
    };
    for oy in 0..height {
        for ox in 0..width {
            let (x, y) = (ox as f64, oy as f64);
            let sx = ia * x + ib * y + ic;
            let sy = id * x + ie * y + i_f;
            let (x0, y0) = (sx.floor(), sy.floor());
            let (fx, fy) = (sx - x0, sy - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            if x0 < -1 || y0 < -1 || x0 >= w || y0 >= h {
                continue;
            }
            let mut px = [0u8; 3];
            for (ch, v) in px.iter_mut().enumerate() {
                let top = fetch(x0, y0, ch) * (1.0 - fx) + fetch(x0 + 1, y0, ch) * fx;
                let bottom = fetch(x0, y0 + 1, ch) * (1.0 - fx) + fetch(x0 + 1, y0 + 1, ch) * fx;
                *v = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(ox, oy, Rgb(px));
        }
    }
    out
}
