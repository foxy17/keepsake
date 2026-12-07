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
    /// Left eye, right eye, nose tip, left and right mouth corner, in pixels of the image passed in.
    pub landmarks: [[f32; 2]; 5],
    /// L2 norm of the embedding before it was normalised.
    pub norm: f32,
    /// Laplacian variance of the 112x112 aligned crop (higher is sharper).
    pub blur: f32,
}

/// What the extra models say about one face. `None` = not run, or not sure.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceExtras {
    pub eye_ratio: Option<f32>,
    pub quality: Option<f32>,
    pub smile: Option<f32>,
}

/// Everything the analysis stage stores for one face.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceSignals {
    pub landmarks: [[f32; 2]; 5],
    pub norm: f32,
    /// Box area divided by the area of the photo's largest face (1.0 for the largest).
    pub rel_size: f32,
    pub blur: f32,
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub extras: FaceExtras,
}

/// What the analysis stage stores for one photo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PhotoSignals {
    /// Seconds. From EXIF DateTimeOriginal (as written, no time zone) or the file's modified time.
    pub taken_at: i64,
    pub taken_exif: bool,
    pub dhash: u64,
    /// The extra models were loaded when this photo was analysed.
    pub graded: bool,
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
