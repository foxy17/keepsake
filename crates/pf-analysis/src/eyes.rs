//! Whether a face's eyes are open, closed or can't be told.

use pf_core::api::EyeState;
use pf_core::config::{
    EYE_CLOSED_BELOW, EYE_OPEN_ABOVE, EYES_PITCH_MAX, EYES_PITCH_MIN, EYES_YAW_MAX,
    SMILE_SQUINT_ABOVE,
};

/// `Unknown` without a measured eye opening, for a face turned sideways or looking up or down,
/// and between the two thresholds. A turned or lowered face is never `Closed`: its eye contour
/// looks narrow whether or not the eyes are shut. A big smile (`smile` at least
/// `SMILE_SQUINT_ABOVE`) squints the eyes, so a narrow opening is `Unknown` too; a missing or
/// NaN smile changes nothing.
pub fn eye_state(eye_ratio: Option<f32>, smile: Option<f32>, yaw: f32, pitch: f32) -> EyeState {
    let Some(ratio) = eye_ratio else {
        return EyeState::Unknown;
    };
    // Written as "inside the limits" so that a NaN yaw or pitch is never frontal.
    let frontal = yaw.abs() <= EYES_YAW_MAX && (EYES_PITCH_MIN..=EYES_PITCH_MAX).contains(&pitch);
    if !frontal {
        return EyeState::Unknown;
    }
    if ratio < EYE_CLOSED_BELOW {
        // A NaN smile compares false: not a grin.
        if smile.is_some_and(|s| s >= SMILE_SQUINT_ABOVE) {
            EyeState::Unknown
        } else {
            EyeState::Closed
        }
    } else if ratio >= EYE_OPEN_ABOVE {
        EyeState::Open
    } else {
        EyeState::Unknown
    }
}
