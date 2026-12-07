//! Photo analysis maths, with no I/O: perceptual hashes, face pose and size, eye state, scores,
//! bursts and which frames to hide. The thresholds live in `pf_core::config`. Everything public
//! is re-exported at the crate root.

mod bursts;
mod dhash;
mod eyes;
mod pose;
mod score;
mod size;

pub use bursts::{BurstFace, BurstPhoto, CleanupRow, plan_cleanup};
pub use dhash::{dhash, hamming};
pub use eyes::eye_state;
pub use pose::{Pose, eye_distance, pose};
pub use score::{face_score, photo_score};
pub use size::{iou, is_main, rel_sizes};
