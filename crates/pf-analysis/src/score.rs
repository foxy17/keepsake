//! Face and photo scores, compared only between frames of one burst.

use pf_core::api::EyeState;
use pf_core::config::{BLUR_SHARP_AT, SCORE_BLINK_PENALTY, SCORE_WEIGHTS};
use pf_core::types::FaceSignals;

use crate::eyes::eye_state;

fn eyes(s: &FaceSignals) -> EyeState {
    eye_state(s.extras.eye_ratio, s.extras.smile, s.yaw, s.pitch)
}

/// Weighted mean of the components that are present (weights renormalised), in the order of
/// `SCORE_WEIGHTS`: quality (clamped to 0..=1), eyes (1 open, 0 closed, absent when "can't
/// tell"), smile, and sharpness (`blur / BLUR_SHARP_AT` clamped to 0..=1, always present).
pub fn face_score(s: &FaceSignals) -> f32 {
    let eyes = match eyes(s) {
        EyeState::Open => Some(1.0),
        EyeState::Closed => Some(0.0),
        EyeState::Unknown => None,
    };
    let sharpness = (s.blur / BLUR_SHARP_AT).clamp(0.0, 1.0);
    let components = [
        s.extras.quality.map(|q| q.clamp(0.0, 1.0)),
        eyes,
        s.extras.smile,
        Some(sharpness),
    ];
    let (sum, weight) = components
        .iter()
        .zip(SCORE_WEIGHTS)
        .filter_map(|(c, w)| c.map(|c| (c * w, w)))
        .fold((0.0, 0.0), |(s, t), (cw, w)| (s + cw, t + w));
    // Sharpness is always present, so `weight` is never zero.
    sum / weight
}

/// Mean of the main subjects' face scores weighted by `sqrt(rel_size)`, minus
/// `SCORE_BLINK_PENALTY` when any of them has closed eyes. Not clamped. `None` when `main` is
/// empty.
pub fn photo_score(main: &[FaceSignals]) -> Option<f32> {
    if main.is_empty() {
        return None;
    }
    let (sum, weight) = main.iter().fold((0.0, 0.0), |(s, t), f| {
        let w = f.rel_size.max(0.0).sqrt();
        (s + face_score(f) * w, t + w)
    });
    let mean = if weight > 0.0 {
        sum / weight
    } else {
        main.iter().map(face_score).sum::<f32>() / main.len() as f32
    };
    let blink = main.iter().any(|f| eyes(f) == EyeState::Closed);
    Some(if blink {
        mean - SCORE_BLINK_PENALTY
    } else {
        mean
    })
}
