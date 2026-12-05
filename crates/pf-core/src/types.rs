//! Core face types.

use crate::config::{DET_THRESHOLD, DETECT_LONG_EDGE, MIN_FACE_PX, SELFIE_DETECT_LONG_EDGE};

pub type EventId = i64;
pub type PhotoId = i64;
pub type FaceId = i64;
pub type GuestId = i64;

/// A box in pixels of the image passed in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedFace {
    pub bbox: BBox,
    pub score: f32,
    pub landmarks: [[f32; 2]; 5],
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnalyzedFace {
    pub bbox: BBox,
    pub det_score: f32,
    /// Length `EMBED_DIM` (512), L2-normalized.
    pub embedding: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnalyzeOpts {
    pub detect_long_edge: u32,
    pub min_face_px: u32,
    pub det_threshold: f32,
}

impl AnalyzeOpts {
    /// Indexing event photos: 1920, 40, 0.5.
    pub const INDEX: Self = Self {
        detect_long_edge: DETECT_LONG_EDGE,
        min_face_px: MIN_FACE_PX,
        det_threshold: DET_THRESHOLD,
    };
    /// A guest selfie: 640, 0, 0.5.
    pub const SELFIE: Self = Self {
        detect_long_edge: SELFIE_DETECT_LONG_EDGE,
        min_face_px: 0,
        det_threshold: DET_THRESHOLD,
    };
}
