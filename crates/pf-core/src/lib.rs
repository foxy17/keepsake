//! photofinder shared contract: constants, core types and traits, DTOs, the inference gate,
//! the fake models used by tests, the model manifest and where stored photo files live.

pub mod api;
pub mod config;
pub mod error;
pub mod fake;
pub mod fetch;
pub mod gate;
pub mod models;
pub mod phone;
pub mod sources;
pub mod testing;
pub mod traits;
pub mod types;

pub use error::{Error, Result};
pub use gate::{InferenceGate, SelfieGuard};
pub use traits::{AnalyzerSlot, FaceAnalyzer, FaceDetector, FaceEmbedder, FaceGrader, GraderSlot};
