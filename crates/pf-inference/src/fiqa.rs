//! eDifFIQA(T) (OpenCV model zoo, `ediffiqa_tiny_jun2024`): face image quality.
//!
//! Preprocessing follows the zoo's `ediffiqa.py`: the ArcFace-aligned 112x112 crop
//! (`align::align_face`), RGB, `(x / 255 - 0.5) / 0.5`, NCHW. The output is one value, clamped
//! here to 0..=1 (higher is better).

use std::path::Path;

use image::RgbImage;
use ort::session::Session;
use parking_lot::Mutex;
use pf_core::{Error, Result};

use crate::align::ALIGNED_SIZE;
use crate::runtime::{check_single_input, cpu_session, nchw, run_first_output};

/// The eDifFIQA(T) model on a CPU session.
pub struct Fiqa {
    session: Mutex<Session>,
}

impl Fiqa {
    /// Loads the model on CPU and runs one warm-up inference.
    pub fn new(path: &Path, intra_threads: usize) -> Result<Self> {
        let session = cpu_session(path, intra_threads)?;
        check_single_input(&session, path)?;
        let model = Self {
            session: Mutex::new(session),
        };
        model.quality(&RgbImage::new(ALIGNED_SIZE, ALIGNED_SIZE))?;
        Ok(model)
    }

    /// Quality of an aligned 112x112 face crop, in 0..=1.
    pub fn quality(&self, aligned: &RgbImage) -> Result<f32> {
        if aligned.dimensions() != (ALIGNED_SIZE, ALIGNED_SIZE) {
            return Err(Error::Inference(format!(
                "eDifFIQA needs {ALIGNED_SIZE}x{ALIGNED_SIZE} crops, got {:?}",
                aligned.dimensions()
            )));
        }
        let side = ALIGNED_SIZE as usize;
        let data = nchw(aligned, |_, v| (v as f32 / 255.0 - 0.5) / 0.5);
        let values = run_first_output(&self.session, [1, 3, side, side], data)?;
        match values.as_slice() {
            [q] => Ok(q.clamp(0.0, 1.0)),
            other => Err(Error::Inference(format!(
                "eDifFIQA returned {} values, expected 1",
                other.len()
            ))),
        }
    }
}
