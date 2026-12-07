//! `FaceEngine`: SCRFD detection + 5-point alignment + ArcFace embedding, plus each face's
//! landmarks, embedding norm and the blur of its aligned crop.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use image::RgbImage;
use parking_lot::{Mutex, RwLock};
use pf_core::api::DetectorModel;
use pf_core::models::required;
use pf_core::traits::{FaceAnalyzer, FaceDetector};
use pf_core::types::{AnalyzeOpts, AnalyzedFace};
use pf_core::{Error, Result};

use crate::align::align_face;
use crate::arcface::ArcFaceEmbedder;
use crate::blur::laplacian_variance;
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

/// Both sessions, always on the same provider.
struct Models {
    detector: ScrfdDetector,
    embedder: ArcFaceEmbedder,
    provider: Provider,
}

impl Models {
    fn load(det: &Path, rec: &Path, provider: Provider, threads: usize) -> Result<Self> {
        Ok(Self {
            detector: ScrfdDetector::new(det, provider, threads)?,
            embedder: ArcFaceEmbedder::new(rec, provider, threads)?,
            provider,
        })
    }
}

pub struct FaceEngine {
    /// Swapped once, from DirectML to CPU, if a DirectML run fails after load.
    models: RwLock<Arc<Models>>,
    /// Serializes the DirectML -> CPU switch.
    switching: Mutex<()>,
    det_path: PathBuf,
    rec_path: PathBuf,
    threads: usize,
    fail_next_run: AtomicBool,
}

impl FaceEngine {
    /// Loads both models. With `use_directml`, both sessions are built and warmed up on
    /// DirectML; if either fails, both are rebuilt on CPU and `provider()` reports `Cpu`.
    pub fn load(cfg: &EngineConfig) -> Result<Self> {
        let [det_file, rec_file] = required(cfg.detector);
        let det_path = cfg.models_dir.join(det_file.name);
        let rec_path = cfg.models_dir.join(rec_file.name);
        let threads = cfg.intra_threads;

        let mut models = None;
        if cfg.use_directml {
            match Models::load(&det_path, &rec_path, Provider::DirectMl, threads) {
                Ok(m) => {
                    tracing::info!("face models loaded on DirectML");
                    models = Some(m);
                }
                Err(e) => tracing::warn!("DirectML unavailable, falling back to CPU: {e}"),
            }
        }
        let models = match models {
            Some(m) => m,
            None => {
                let m = Models::load(&det_path, &rec_path, Provider::Cpu, threads)?;
                tracing::info!("face models loaded on CPU ({threads} threads)");
                m
            }
        };
        Ok(Self {
            models: RwLock::new(Arc::new(models)),
            switching: Mutex::new(()),
            det_path,
            rec_path,
            threads,
            fail_next_run: AtomicBool::new(false),
        })
    }

    /// The provider the next call will use. Becomes `Cpu` after a DirectML run failure.
    pub fn provider(&self) -> Provider {
        self.models.read().provider
    }

    /// `analyze` plus how long detection and embedding took.
    ///
    /// If a DirectML run fails, the engine rebuilds both sessions on CPU (once, for the
    /// life of the engine), logs a warning, and retries this call on CPU.
    pub fn analyze_timed(
        &self,
        img: &RgbImage,
        opts: &AnalyzeOpts,
    ) -> Result<(Vec<AnalyzedFace>, Timing)> {
        let models = self.models.read().clone();
        match self.run(&models, img, opts) {
            Err(e) if models.provider == Provider::DirectMl => {
                tracing::warn!("DirectML inference failed, switching to CPU: {e}");
                let cpu = self.switch_to_cpu()?;
                self.run(&cpu, img, opts)
            }
            result => result,
        }
    }

    /// Test hook: makes the next DirectML run fail as if the device had failed.
    #[doc(hidden)]
    pub fn fail_next_run_for_tests(&self) {
        self.fail_next_run.store(true, Ordering::SeqCst);
    }

    /// Returns the CPU models, building and installing them unless another call already did.
    fn switch_to_cpu(&self) -> Result<Arc<Models>> {
        let _guard = self.switching.lock();
        let current = self.models.read().clone();
        if current.provider == Provider::Cpu {
            return Ok(current);
        }
        let cpu = Arc::new(Models::load(
            &self.det_path,
            &self.rec_path,
            Provider::Cpu,
            self.threads,
        )?);
        *self.models.write() = cpu.clone();
        tracing::warn!("face models now on CPU ({} threads)", self.threads);
        Ok(cpu)
    }

    fn run(
        &self,
        models: &Models,
        img: &RgbImage,
        opts: &AnalyzeOpts,
    ) -> Result<(Vec<AnalyzedFace>, Timing)> {
        if models.provider == Provider::DirectMl && self.fail_next_run.swap(false, Ordering::SeqCst)
        {
            return Err(Error::Inference("injected DirectML failure".into()));
        }
        let started = Instant::now();
        let mut dets = models
            .detector
            .detect(img, opts.detect_long_edge, opts.det_threshold)?;
        let min_side = opts.min_face_px as f32;
        dets.retain(|d| d.bbox.w.min(d.bbox.h) >= min_side);
        dets.sort_by(|a, b| (b.bbox.w * b.bbox.h).total_cmp(&(a.bbox.w * a.bbox.h)));
        let detect_ms = ms_since(started);

        let started = Instant::now();
        let (crops, embeddings) = if dets.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let crops: Vec<RgbImage> = dets.iter().map(|d| align_face(img, &d.landmarks)).collect();
            let embeddings = models.embedder.embed_with_norms(&crops)?;
            (crops, embeddings)
        };
        let embed_ms = ms_since(started);

        let faces: Vec<AnalyzedFace> = dets
            .into_iter()
            .zip(crops.iter().zip(embeddings))
            .map(|(d, (crop, (embedding, norm)))| AnalyzedFace {
                bbox: d.bbox,
                det_score: d.score,
                embedding,
                landmarks: d.landmarks,
                norm,
                blur: laplacian_variance(crop),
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
