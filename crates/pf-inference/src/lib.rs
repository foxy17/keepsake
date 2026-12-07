//! ONNX Runtime face detection (SCRFD) and recognition (ArcFace).
//!
//! `FaceEngine` ties them together: detect, filter small faces, align to 112x112, embed.
//! On Windows the sessions can run on DirectML; anything that fails there falls back to CPU.
//!
//! `Grader` runs the three optional models (2d106det eye contours, eDifFIQA(T) quality,
//! HSEmotion smile) on chosen faces, always on CPU.

pub mod align;
pub mod arcface;
pub mod blur;
pub mod download;
pub mod engine;
pub mod fiqa;
pub mod grader;
pub mod landmark106;
pub mod runtime;
pub mod scrfd;
pub mod smile;

pub use align::{ARCFACE_TEMPLATE, align_face, estimate_similarity, warp_affine};
pub use arcface::ArcFaceEmbedder;
pub use blur::laplacian_variance;
pub use download::{ensure_extras, ensure_models, extras_present, models_present};
pub use engine::{EngineConfig, FaceEngine, Timing};
pub use grader::Grader;
pub use runtime::Provider;
pub use scrfd::ScrfdDetector;
