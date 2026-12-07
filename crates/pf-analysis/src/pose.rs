//! Head pose from the five detection landmarks.

/// `roll` in degrees (positive when the right eye is lower in the image). `yaw` is the nose's
/// sideways offset from the eye midpoint in eye distances (about 0 when facing the camera).
/// `pitch` is how far down the nose sits between the eyes and the mouth (about 0.49 when level).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
}

/// Pose of a face from its landmarks: left eye, right eye, nose tip, left and right mouth corner.
pub fn pose(landmarks: &[[f32; 2]; 5]) -> Pose {
    let [l, r, n, ml, mr] = *landmarks;
    let roll = (r[1] - l[1]).atan2(r[0] - l[0]);
    let e = [(l[0] + r[0]) / 2.0, (l[1] + r[1]) / 2.0];
    // Rotate by -roll about the eye midpoint, so the eyes lie on a horizontal line through `e`.
    let (sin, cos) = (-roll).sin_cos();
    let level = |p: [f32; 2]| {
        let (dx, dy) = (p[0] - e[0], p[1] - e[1]);
        [e[0] + cos * dx - sin * dy, e[1] + sin * dx + cos * dy]
    };
    let (n, ml, mr) = (level(n), level(ml), level(mr));
    let m_y = (ml[1] + mr[1]) / 2.0;
    let d = eye_distance(landmarks);
    let yaw = if d == 0.0 { 0.0 } else { (n[0] - e[0]) / d };
    let below = m_y - e[1];
    let pitch = if below == 0.0 {
        0.0
    } else {
        (n[1] - e[1]) / below
    };
    Pose {
        roll: roll.to_degrees(),
        yaw,
        pitch,
    }
}

/// Distance between the two eye landmarks, in the landmarks' units.
pub fn eye_distance(landmarks: &[[f32; 2]; 5]) -> f32 {
    let [l, r, ..] = *landmarks;
    (r[0] - l[0]).hypot(r[1] - l[1])
}
