//! HSEmotion EfficientNet-B0 (`enet_b0_8_va_mtl`, EmotiEffLib): smile from facial expression.
//!
//! Preprocessing follows EmotiEffLib's ONNX recogniser: the face box (clamped to the image)
//! stretched to 224x224, RGB, `(x / 255 - mean) / std` with the ImageNet mean and std, NCHW.
//! The output is 10 values: 8 emotion logits (Anger, Contempt, Disgust, Fear, Happiness,
//! Neutral, Sadness, Surprise), then valence and arousal. `smile` is the softmax probability of
//! Happiness among the 8.

use std::path::Path;

use image::RgbImage;
use image::imageops::{self, FilterType};
use ort::session::Session;
use parking_lot::Mutex;
use pf_core::types::BBox;
use pf_core::{Error, Result};

use crate::runtime::{check_single_input, cpu_session, nchw, run_first_output};

/// Side of the model's input.
pub const INPUT_SIZE: u32 = 224;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
const EMOTIONS: usize = 8;
/// The 8 emotion logits, then valence and arousal.
const OUTPUTS: usize = EMOTIONS + 2;
const HAPPINESS: usize = 4;

/// The HSEmotion model on a CPU session.
pub struct Smile {
    session: Mutex<Session>,
}

impl Smile {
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

    /// Probability that the face in `bbox` (image pixels) is smiling, in 0..=1. `None` when
    /// the box has no pixels inside the image.
    pub fn smile(&self, img: &RgbImage, bbox: &BBox) -> Result<Option<f32>> {
        match face_crop(img, bbox) {
            Some(crop) => self.run(&crop).map(Some),
            None => Ok(None),
        }
    }

    fn run(&self, crop: &RgbImage) -> Result<f32> {
        let side = INPUT_SIZE as usize;
        let data = nchw(crop, |c, v| (v as f32 / 255.0 - MEAN[c]) / STD[c]);
        let values = run_first_output(&self.session, [1, 3, side, side], data)?;
        if values.len() != OUTPUTS {
            return Err(Error::Inference(format!(
                "HSEmotion returned {} values, expected {OUTPUTS}",
                values.len()
            )));
        }
        Ok(happiness(&values[..EMOTIONS]))
    }
}

/// The face box clamped to the image and stretched to 224x224; `None` if nothing is left.
pub fn face_crop(img: &RgbImage, bbox: &BBox) -> Option<RgbImage> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x0 = bbox.x.max(0.0).floor();
    let y0 = bbox.y.max(0.0).floor();
    let x1 = (bbox.x + bbox.w).min(w).ceil();
    let y1 = (bbox.y + bbox.h).min(h).ceil();
    if !(x1 > x0 && y1 > y0) {
        return None;
    }
    let face = imageops::crop_imm(
        img,
        x0 as u32,
        y0 as u32,
        (x1 - x0) as u32,
        (y1 - y0) as u32,
    );
    Some(imageops::resize(
        &face.to_image(),
        INPUT_SIZE,
        INPUT_SIZE,
        FilterType::Triangle,
    ))
}

/// Softmax probability of Happiness (index 4) over the 8 emotion logits. NaN if `logits` is
/// not exactly 8 values.
pub fn happiness(logits: &[f32]) -> f32 {
    if logits.len() != EMOTIONS {
        return f32::NAN;
    }
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let exp: Vec<f32> = logits.iter().map(|v| (v - max).exp()).collect();
    exp[HAPPINESS] / exp.iter().sum::<f32>()
}
