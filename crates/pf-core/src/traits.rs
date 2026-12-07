//! Face model traits. The real engine and the fake analyzer both implement `FaceAnalyzer`.

use crate::Result;
use crate::types::{AnalyzeOpts, AnalyzedFace, BBox, DetectedFace, FaceExtras};

pub trait FaceDetector: Send + Sync {
    /// Detects on a copy downscaled to `long_edge`; returns coordinates in `img` pixels.
    fn detect(
        &self,
        img: &image::RgbImage,
        long_edge: u32,
        det_threshold: f32,
    ) -> Result<Vec<DetectedFace>>;
}

pub trait FaceEmbedder: Send + Sync {
    /// Input: aligned 112x112 crops. Output: one L2-normalized 512-vector each.
    fn embed(&self, aligned: &[image::RgbImage]) -> Result<Vec<Vec<f32>>>;
}

pub trait FaceAnalyzer: Send + Sync {
    /// Detect, drop faces whose bbox short side < `min_face_px`, align, embed.
    fn analyze(&self, img: &image::RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>>;
}

/// Filled once the face models are loaded (or with the fake analyzer).
pub type AnalyzerSlot = std::sync::Arc<std::sync::OnceLock<std::sync::Arc<dyn FaceAnalyzer>>>;

/// The extra models: eye contours, face quality and expression.
pub trait FaceGrader: Send + Sync {
    /// Eyes, quality and smile for the listed faces of `img` (box and landmarks in `img`
    /// pixels). One result per face, in order.
    fn grade(
        &self,
        img: &image::RgbImage,
        faces: &[(BBox, [[f32; 2]; 5])],
    ) -> Result<Vec<FaceExtras>>;
}

/// Empty until the extra models are loaded; emptied again when they are switched off.
pub type GraderSlot = std::sync::Arc<std::sync::RwLock<Option<std::sync::Arc<dyn FaceGrader>>>>;
