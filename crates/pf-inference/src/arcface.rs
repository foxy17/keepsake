//! ArcFace recognizer (InsightFace antelopev2 `glintr100`, ResNet-100 trained on Glint360K).
//!
//! Model inspection (ort 2.0.0-rc.15, ONNX Runtime, 2026-12-06), confirmed on this machine:
//! - Input `"input.1"` f32 `[?, 3, 112, 112]` (dynamic batch). Output `"1333"` f32, declared
//!   `[1, 512]`, but the batch follows the input at run time: batches of 1, 2 and 4 give
//!   `[1, 512]`, `[2, 512]`, `[4, 512]`. So crops are embedded in batches. DirectML trusts the
//!   declared `[1, 512]` and fails on batches > 1 at `BatchNormalization_254`; with the declared
//!   output shape stripped (`runtime::strip_declared_shapes`) it batches like the CPU.
//! - The graph starts with `Conv(input.1, ...)` then `PRelu`: no `Sub`/`Mul` normalization is
//!   baked in, so (as InsightFace `ArcFaceONNX` does for such models) the caller normalizes with
//!   mean 127.5 and std 127.5.
//!
//! Preprocessing follows InsightFace: the 5-point aligned 112x112 crop (`align::align_face`),
//! RGB order, `(pixel - 127.5) / 127.5`, NCHW. The output is L2-normalized here.

use std::path::Path;

use image::RgbImage;
use ort::session::Session;
use ort::value::Tensor;
use parking_lot::Mutex;
use pf_core::config::EMBED_DIM;
use pf_core::traits::FaceEmbedder;
use pf_core::{Error, Result};

use crate::align::ALIGNED_SIZE;
use crate::runtime::{Provider, cpu_session, directml_session, ie};

const MEAN: f32 = 127.5;
const STD: f32 = 127.5;
/// Largest batch per run (bounds memory on photos with many faces).
const MAX_BATCH: usize = 32;

/// ArcFace embedder behind a mutex-guarded ONNX session.
pub struct ArcFaceEmbedder {
    session: Mutex<Session>,
    provider: Provider,
}

impl ArcFaceEmbedder {
    /// Loads the model on `provider` and runs warm-up inferences. Errors if either fails.
    ///
    /// On DirectML the warm-up covers batch 1 and the largest batch `embed` sends
    /// (`MAX_BATCH`), so shape or memory problems show up here and the engine can fall back
    /// to CPU at load.
    pub fn new(path: &Path, provider: Provider, intra_threads: usize) -> Result<Self> {
        let session = match provider {
            Provider::DirectMl => directml_session(path, intra_threads)?,
            Provider::Cpu => cpu_session(path, intra_threads)?,
        };
        if session.inputs().len() != 1 || session.outputs().len() != 1 {
            return Err(Error::Inference(format!(
                "{}: expected 1 input and 1 output, found {} and {}",
                path.display(),
                session.inputs().len(),
                session.outputs().len()
            )));
        }
        let emb = Self {
            session: Mutex::new(session),
            provider,
        };
        let blank = RgbImage::new(ALIGNED_SIZE, ALIGNED_SIZE);
        emb.embed(std::slice::from_ref(&blank))?;
        if provider == Provider::DirectMl {
            emb.embed(&vec![blank; MAX_BATCH])?;
        }
        Ok(emb)
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    /// Like `embed`, plus each embedding's L2 norm before it was normalised.
    pub fn embed_with_norms(&self, aligned: &[RgbImage]) -> Result<Vec<(Vec<f32>, f32)>> {
        let mut out = Vec::with_capacity(aligned.len());
        for chunk in aligned.chunks(MAX_BATCH) {
            out.extend(self.embed_batch(chunk)?);
        }
        Ok(out)
    }

    fn embed_batch(&self, crops: &[RgbImage]) -> Result<Vec<(Vec<f32>, f32)>> {
        let side = ALIGNED_SIZE as usize;
        let plane = side * side;
        let mut data = vec![0f32; crops.len() * 3 * plane];
        for (n, crop) in crops.iter().enumerate() {
            if crop.dimensions() != (ALIGNED_SIZE, ALIGNED_SIZE) {
                return Err(Error::Inference(format!(
                    "ArcFace needs {ALIGNED_SIZE}x{ALIGNED_SIZE} crops, got {:?}",
                    crop.dimensions()
                )));
            }
            let base = n * 3 * plane;
            for (i, px) in crop.as_raw().as_chunks::<3>().0.iter().enumerate() {
                data[base + i] = (px[0] as f32 - MEAN) / STD;
                data[base + plane + i] = (px[1] as f32 - MEAN) / STD;
                data[base + 2 * plane + i] = (px[2] as f32 - MEAN) / STD;
            }
        }
        let input = Tensor::from_array(([crops.len(), 3, side, side], data)).map_err(ie)?;
        let mut session = self.session.lock();
        let outputs = session.run(ort::inputs![input]).map_err(ie)?;
        let (_, values) = outputs[0].try_extract_tensor::<f32>().map_err(ie)?;
        if values.len() != crops.len() * EMBED_DIM {
            return Err(Error::Inference(format!(
                "ArcFace returned {} values for {} crops",
                values.len(),
                crops.len()
            )));
        }
        Ok(values
            .as_chunks::<EMBED_DIM>()
            .0
            .iter()
            .map(|v| l2_normalize(v))
            .collect())
    }
}

/// `v` scaled to unit length, and its length before.
fn l2_normalize(v: &[f32]) -> (Vec<f32>, f32) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        (v.iter().map(|x| x / norm).collect(), norm)
    } else {
        (v.to_vec(), norm)
    }
}

impl FaceEmbedder for ArcFaceEmbedder {
    fn embed(&self, aligned: &[RgbImage]) -> Result<Vec<Vec<f32>>> {
        Ok(self
            .embed_with_norms(aligned)?
            .into_iter()
            .map(|(embedding, _)| embedding)
            .collect())
    }
}
