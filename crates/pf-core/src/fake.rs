//! `FakeAnalyzer` and `FakeGrader`: deterministic stand-ins for the face models.
//!
//! A pixel is quantized to bits `(r>=128, g>=128, b>=128)`; all-false means "no face".
//! Pixel `(0,0)` gives face A with bbox = left two-thirds of the image. Pixel `(w-1,0)` gives
//! face B with bbox = right third, only if its bits differ from A's. The embedding is one-hot
//! at index `r + 2g + 4b` (1..=7), `det_score` is 0.99, and faces whose bbox short side is
//! below `min_face_px` are dropped. Landmarks are the ArcFace template scaled into the box and
//! `norm` is 20.0.
//!
//! A face may carry a marker: the pixel at `(bbox.x, h - 1)` equal to [`SIGNAL_MARKER`] means
//! the pixel to its right holds `[blur, eyes, smile]`. Then `blur = blur as f32`, and
//! `FakeGrader` gives `eye_ratio = eyes / 255 * 0.5`, `smile = smile / 255` and
//! `quality = blur / 255`. Without the marker: `blur = 100.0`, `eye_ratio = 0.30`,
//! `smile = 0.5`, `quality = 0.8`. `testing::write_signal_png` writes such a fixture.

use crate::Result;
use crate::config::EMBED_DIM;
use crate::traits::{FaceAnalyzer, FaceGrader};
use crate::types::{AnalyzeOpts, AnalyzedFace, BBox, FaceExtras};

/// The marker pixel of a face that carries its own signals (see the module docs).
pub const SIGNAL_MARKER: [u8; 3] = [1, 2, 3];

/// InsightFace `arcface_dst` on a 112x112 crop: left eye, right eye, nose tip, mouth corners.
const ARCFACE_TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

#[derive(Clone, Copy, Debug, Default)]
pub struct FakeAnalyzer;

#[derive(Clone, Copy, Debug, Default)]
pub struct FakeGrader;

/// `[blur, eyes, smile]` of the face whose box starts at `bbox.x`, if it carries a marker.
fn marker(img: &image::RgbImage, bbox: &BBox) -> Option<[u8; 3]> {
    let (w, h) = img.dimensions();
    let x = bbox.x.max(0.0) as u32;
    if h == 0 || x + 1 >= w || img.get_pixel(x, h - 1).0 != SIGNAL_MARKER {
        return None;
    }
    Some(img.get_pixel(x + 1, h - 1).0)
}

/// Identity index `r + 2g + 4b` of a pixel, 0 meaning no face.
fn identity(p: &image::Rgb<u8>) -> usize {
    let [r, g, b] = p.0.map(|c| usize::from(c >= 128));
    r + 2 * g + 4 * b
}

fn face(img: &image::RgbImage, id: usize, bbox: BBox) -> AnalyzedFace {
    let mut embedding = vec![0.0; EMBED_DIM];
    embedding[id] = 1.0;
    let landmarks =
        ARCFACE_TEMPLATE.map(|[x, y]| [bbox.x + x / 112.0 * bbox.w, bbox.y + y / 112.0 * bbox.h]);
    AnalyzedFace {
        bbox,
        det_score: 0.99,
        embedding,
        landmarks,
        norm: 20.0,
        blur: marker(img, &bbox).map_or(100.0, |[blur, _, _]| f32::from(blur)),
    }
}

impl FaceAnalyzer for FakeAnalyzer {
    fn analyze(&self, img: &image::RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Ok(Vec::new());
        }
        let (wf, hf) = (w as f32, h as f32);
        let a = identity(img.get_pixel(0, 0));
        let b = identity(img.get_pixel(w - 1, 0));
        let mut faces = Vec::with_capacity(2);
        if a != 0 {
            let bbox = BBox {
                x: 0.0,
                y: 0.0,
                w: wf * 2.0 / 3.0,
                h: hf,
            };
            faces.push(face(img, a, bbox));
        }
        if b != 0 && b != a {
            let x = wf * 2.0 / 3.0;
            let bbox = BBox {
                x,
                y: 0.0,
                w: wf - x,
                h: hf,
            };
            faces.push(face(img, b, bbox));
        }
        faces.retain(|f| f.bbox.w.min(f.bbox.h) >= opts.min_face_px as f32);
        Ok(faces)
    }
}

impl FaceGrader for FakeGrader {
    fn grade(
        &self,
        img: &image::RgbImage,
        faces: &[(BBox, [[f32; 2]; 5])],
    ) -> Result<Vec<FaceExtras>> {
        Ok(faces
            .iter()
            .map(|(bbox, _)| match marker(img, bbox) {
                Some([blur, eyes, smile]) => FaceExtras {
                    eye_ratio: Some(f32::from(eyes) / 255.0 * 0.5),
                    quality: Some(f32::from(blur) / 255.0),
                    smile: Some(f32::from(smile) / 255.0),
                },
                None => FaceExtras {
                    eye_ratio: Some(0.30),
                    quality: Some(0.8),
                    smile: Some(0.5),
                },
            })
            .collect())
    }
}
