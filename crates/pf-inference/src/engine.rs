//! `FaceEngine`: SCRFD detection + 5-point alignment + ArcFace embedding.

use std::path::PathBuf;
use std::time::Instant;

use image::RgbImage;
use pf_core::Result;
use pf_core::api::DetectorModel;
use pf_core::models::required;
use pf_core::traits::{FaceAnalyzer, FaceDetector, FaceEmbedder};
use pf_core::types::{AnalyzeOpts, AnalyzedFace};

use crate::align::align_face;
use crate::arcface::ArcFaceEmbedder;
use crate::runtime::Provider;
use crate::scrfd::ScrfdDetector;

pub struct EngineConfig {
    pub models_dir: PathBuf,
    pub detector: DetectorModel,
    pub use_directml: bool,
    pub intra_threads: usize,
}

/// Wall-clock time of one `analyze_timed` call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timing {
    pub detect_ms: f32,
    /// Alignment plus embedding.
    pub embed_ms: f32,
    pub faces: usize,
}

pub struct FaceEngine {
    detector: ScrfdDetector,
    embedder: ArcFaceEmbedder,
    provider: Provider,
}

impl FaceEngine {
    /// Loads both models. With `use_directml`, both sessions are built and warmed up on
    /// DirectML; if either fails, both are rebuilt on CPU and `provider()` reports `Cpu`.
    pub fn load(cfg: &EngineConfig) -> Result<Self> {
        let [det_file, rec_file] = required(cfg.detector);
        let det_path = cfg.models_dir.join(det_file.name);
        let rec_path = cfg.models_dir.join(rec_file.name);
        let threads = cfg.intra_threads;

        if cfg.use_directml {
            let dml = ScrfdDetector::new(&det_path, Provider::DirectMl, threads).and_then(|d| {
                ArcFaceEmbedder::new(&rec_path, Provider::DirectMl, threads).map(|e| (d, e))
            });
            match dml {
                Ok((detector, embedder)) => {
                    tracing::info!("face models loaded on DirectML");
                    return Ok(Self {
                        detector,
                        embedder,
                        provider: Provider::DirectMl,
                    });
                }
                Err(e) => tracing::warn!("DirectML unavailable, falling back to CPU: {e}"),
            }
        }
        let detector = ScrfdDetector::new(&det_path, Provider::Cpu, threads)?;
        let embedder = ArcFaceEmbedder::new(&rec_path, Provider::Cpu, threads)?;
        tracing::info!("face models loaded on CPU ({threads} threads)");
        Ok(Self {
            detector,
            embedder,
            provider: Provider::Cpu,
        })
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    /// `analyze` plus how long detection and embedding took.
    pub fn analyze_timed(
        &self,
        img: &RgbImage,
        opts: &AnalyzeOpts,
    ) -> Result<(Vec<AnalyzedFace>, Timing)> {
        let started = Instant::now();
        let mut dets = self
            .detector
            .detect(img, opts.detect_long_edge, opts.det_threshold)?;
        let min_side = opts.min_face_px as f32;
        dets.retain(|d| d.bbox.w.min(d.bbox.h) >= min_side);
        dets.sort_by(|a, b| (b.bbox.w * b.bbox.h).total_cmp(&(a.bbox.w * a.bbox.h)));
        let detect_ms = ms_since(started);

        let started = Instant::now();
        let embeddings = if dets.is_empty() {
            Vec::new()
        } else {
            let crops: Vec<RgbImage> = dets.iter().map(|d| align_face(img, &d.landmarks)).collect();
            self.embedder.embed(&crops)?
        };
        let embed_ms = ms_since(started);

        let faces: Vec<AnalyzedFace> = dets
            .into_iter()
            .zip(embeddings)
            .map(|(d, embedding)| AnalyzedFace {
                bbox: d.bbox,
                det_score: d.score,
                embedding,
            })
            .collect();
        let timing = Timing {
            detect_ms,
            embed_ms,
            faces: faces.len(),
        };
        Ok((faces, timing))
    }
}

fn ms_since(t: Instant) -> f32 {
    t.elapsed().as_secs_f32() * 1000.0
}

impl FaceAnalyzer for FaceEngine {
    fn analyze(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        self.analyze_timed(img, opts).map(|(faces, _)| faces)
    }
}
