//! InsightFace `2d106det` (buffalo_l): 106 face landmarks, used here for the eye contours.
//!
//! Preprocessing follows InsightFace `model_zoo/landmark.py` (`Landmark.get`): a 192x192 crop
//! by a similarity transform centred on the box centre with scale `192 / (max(w, h) * 1.5)` and
//! no rotation, black border, RGB, raw 0..=255 values, NCHW. The model normalises itself: its
//! graph starts with `Sub` (`_minusscalar0`) then `Mul` (`_mulscalar0`), which is why
//! InsightFace feeds it mean 0 and std 1. The output is 212 values; point `i` in crop pixels is
//! `((v[2i] + 1) * 96, (v[2i+1] + 1) * 96)`.

use std::ops::RangeInclusive;
use std::path::Path;

use image::RgbImage;
use ort::session::Session;
use parking_lot::Mutex;
use pf_core::types::BBox;
use pf_core::{Error, Result};

use crate::align::warp_affine;
use crate::runtime::{check_single_input, cpu_session, nchw, run_first_output};

/// Side of the model's input crop.
pub const INPUT_SIZE: u32 = 192;
/// Number of points the model gives.
pub const POINTS: usize = 106;

/// Contour of the eye SCRFD calls the left eye (landmark 0: the image's left on an upright
/// face). Checked on the six faces of `samples/t1.jpg` (`the_eye_ranges_are_the_eyes`):
/// all ten of these points, and all ten of `RIGHT_EYE`, lie within 0.3 eye distances of
/// their SCRFD eye on every face, and each range's centroid within 0.25.
pub const LEFT_EYE: RangeInclusive<usize> = 33..=42;
/// Contour of the eye SCRFD calls the right eye (landmark 1).
pub const RIGHT_EYE: RangeInclusive<usize> = 87..=96;

/// The crop's similarity transform: `crop = scale * (image - centre) + INPUT_SIZE / 2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropTransform {
    pub scale: f32,
    pub cx: f32,
    pub cy: f32,
}

impl CropTransform {
    /// The transform InsightFace uses for `bbox`.
    pub fn for_box(bbox: &BBox) -> Self {
        Self {
            scale: INPUT_SIZE as f32 / (bbox.w.max(bbox.h) * 1.5),
            cx: bbox.x + bbox.w / 2.0,
            cy: bbox.y + bbox.h / 2.0,
        }
    }

    /// Image pixels to crop pixels, as a 2x3 matrix.
    pub fn matrix(&self) -> [[f32; 3]; 2] {
        let half = INPUT_SIZE as f32 / 2.0;
        [
            [self.scale, 0.0, half - self.scale * self.cx],
            [0.0, self.scale, half - self.scale * self.cy],
        ]
    }

    /// A crop pixel back in image pixels.
    pub fn to_image(&self, p: [f32; 2]) -> [f32; 2] {
        let half = INPUT_SIZE as f32 / 2.0;
        [
            (p[0] - half) / self.scale + self.cx,
            (p[1] - half) / self.scale + self.cy,
        ]
    }
}

/// The `2d106det` model on a CPU session.
pub struct Landmark106 {
    session: Mutex<Session>,
}

impl Landmark106 {
    /// Loads the model on CPU and runs one warm-up inference.
    pub fn new(path: &Path, intra_threads: usize) -> Result<Self> {
        let session = cpu_session(path, intra_threads)?;
        check_single_input(&session, path)?;
        let model = Self {
            session: Mutex::new(session),
        };
        model.run(&RgbImage::new(INPUT_SIZE, INPUT_SIZE))?;
        Ok(model)
    }

    /// The 106 points of the face in `bbox` (image pixels), in pixels of the crop
    /// `CropTransform::for_box(bbox)` makes.
    pub fn points(&self, img: &RgbImage, bbox: &BBox) -> Result<[[f32; 2]; POINTS]> {
        let t = CropTransform::for_box(bbox);
        let crop = warp_affine(img, &t.matrix(), INPUT_SIZE, INPUT_SIZE);
        self.run(&crop)
    }

    fn run(&self, crop: &RgbImage) -> Result<[[f32; 2]; POINTS]> {
        let side = INPUT_SIZE as usize;
        let data = nchw(crop, |_, v| v as f32);
        let values = run_first_output(&self.session, [1, 3, side, side], data)?;
        if values.len() != 2 * POINTS {
            return Err(Error::Inference(format!(
                "2d106det returned {} values, expected {}",
                values.len(),
                2 * POINTS
            )));
        }
        let half = INPUT_SIZE as f32 / 2.0;
        let mut points = [[0.0f32; 2]; POINTS];
        for (p, v) in points.iter_mut().zip(values.as_chunks::<2>().0) {
            *p = [(v[0] + 1.0) * half, (v[1] + 1.0) * half];
        }
        Ok(points)
    }
}

/// Eye opening from the 106 points (crop pixels): the smaller of the two eyes' height / width.
///
/// Each eye's points are rotated by minus the angle of the line between the two eyes'
/// centroids, then measured by their bounding extent (0.0 when the width is 0). The order of
/// the points inside a range does not matter. NaN if any point of either range is not finite.
pub fn eye_ratio(points: &[[f32; 2]; 106]) -> f32 {
    // A bad model output must never read as "closed": NaN becomes `None` in the grader.
    let finite = LEFT_EYE
        .chain(RIGHT_EYE)
        .all(|i| points[i].iter().all(|v| v.is_finite()));
    if !finite {
        return f32::NAN;
    }
    let centroid = |range: RangeInclusive<usize>| {
        let n = range.clone().count() as f64;
        let (sx, sy) = range.fold((0.0f64, 0.0f64), |(x, y), i| {
            (x + points[i][0] as f64, y + points[i][1] as f64)
        });
        (sx / n, sy / n)
    };
    let (lx, ly) = centroid(LEFT_EYE);
    let (rx, ry) = centroid(RIGHT_EYE);
    let angle = (ry - ly).atan2(rx - lx);
    let (sin, cos) = (-angle).sin_cos();
    let ratio = |range: RangeInclusive<usize>| {
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for i in range {
            let [x, y] = points[i].map(|v| v as f64);
            let (u, v) = (x * cos - y * sin, x * sin + y * cos);
            x0 = x0.min(u);
            x1 = x1.max(u);
            y0 = y0.min(v);
            y1 = y1.max(v);
        }
        let w = x1 - x0;
        if w > 0.0 { (y1 - y0) / w } else { 0.0 }
    };
    ratio(LEFT_EYE).min(ratio(RIGHT_EYE)) as f32
}
