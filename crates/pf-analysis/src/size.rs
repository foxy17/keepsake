//! Face sizes within a photo, and box overlap.

use pf_core::types::BBox;

fn area(b: &BBox) -> f32 {
    b.w.max(0.0) * b.h.max(0.0)
}

/// Each box's area over the largest area (1.0 for the largest; empty in, empty out).
pub fn rel_sizes(boxes: &[BBox]) -> Vec<f32> {
    let largest = boxes.iter().map(area).fold(0.0, f32::max);
    if largest <= 0.0 {
        // Only degenerate boxes: none is smaller than another.
        return vec![1.0; boxes.len()];
    }
    boxes.iter().map(|b| area(b) / largest).collect()
}

/// A face is a main subject when it is at least `bg_face_ratio` of the photo's largest face.
pub fn is_main(rel_size: f32, bg_face_ratio: f32) -> bool {
    rel_size >= bg_face_ratio
}

/// Intersection over union of two boxes (0.0 when they do not overlap or both are empty).
pub fn iou(a: &BBox, b: &BBox) -> f32 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    let inter = w.max(0.0) * h.max(0.0);
    let union = area(a) + area(b) - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}
