//! ONNX Runtime face detection (SCRFD) and recognition (ArcFace).
//!
//! `FaceEngine` ties them together: detect, filter small faces, align to 112x112, embed.
//! On Windows the sessions can run on DirectML; anything that fails there falls back to CPU.

pub mod align;
pub mod arcface;
pub mod download;
pub mod engine;
pub mod runtime;
pub mod scrfd;

pub use align::{ARCFACE_TEMPLATE, align_face, estimate_similarity};
pub use arcface::ArcFaceEmbedder;
pub use download::{ensure_models, models_present};
pub use engine::{EngineConfig, FaceEngine, Timing};
pub use runtime::Provider;
pub use scrfd::ScrfdDetector;
