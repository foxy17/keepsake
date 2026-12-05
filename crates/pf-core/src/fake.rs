//! `FakeAnalyzer`: a deterministic stand-in for the face models.
//!
//! A pixel is quantized to bits `(r>=128, g>=128, b>=128)`; all-false means "no face".
//! Pixel `(0,0)` gives face A with bbox = left two-thirds of the image. Pixel `(w-1,0)` gives
//! face B with bbox = right third, only if its bits differ from A's. The embedding is one-hot
//! at index `r + 2g + 4b` (1..=7), `det_score` is 0.99, and faces whose bbox short side is
//! below `min_face_px` are dropped.

use crate::Result;
use crate::config::EMBED_DIM;
use crate::traits::FaceAnalyzer;
use crate::types::{AnalyzeOpts, AnalyzedFace, BBox};

#[derive(Clone, Copy, Debug, Default)]
pub struct FakeAnalyzer;

/// Identity index `r + 2g + 4b` of a pixel, 0 meaning no face.
fn identity(p: &image::Rgb<u8>) -> usize {
    let [r, g, b] = p.0.map(|c| usize::from(c >= 128));
    r + 2 * g + 4 * b
}

fn face(id: usize, bbox: BBox) -> AnalyzedFace {
    let mut embedding = vec![0.0; EMBED_DIM];
    embedding[id] = 1.0;
    AnalyzedFace {
        bbox,
        det_score: 0.99,
        embedding,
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
            faces.push(face(a, bbox));
        }
        if b != 0 && b != a {
            let x = wf * 2.0 / 3.0;
            let bbox = BBox {
                x,
                y: 0.0,
                w: wf - x,
                h: hf,
            };
            faces.push(face(b, bbox));
        }
        faces.retain(|f| f.bbox.w.min(f.bbox.h) >= opts.min_face_px as f32);
        Ok(faces)
    }
}
