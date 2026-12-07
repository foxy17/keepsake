//! `Grader`: the three optional models (eye contours, face quality, smile) behind
//! `FaceGrader`. They always run on CPU sessions, whatever the DirectML setting.

use std::path::Path;

use image::RgbImage;
use pf_core::Result;
use pf_core::models::{EDIFFIQA_TINY, HSEMOTION_B0, LANDMARK_2D106};
use pf_core::traits::FaceGrader;
use pf_core::types::{BBox, FaceExtras};

use crate::align::align_face;
use crate::fiqa::Fiqa;
use crate::landmark106::{Landmark106, eye_ratio};
use crate::smile::Smile;

/// The extra models, each on its own mutex-guarded CPU session.
pub struct Grader {
    landmarks: Landmark106,
    fiqa: Fiqa,
    smile: Smile,
}

impl Grader {
    /// Loads the three models from `models_dir` (file names from `pf_core::models::EXTRA`)
    /// and warms each one up.
    pub fn load(models_dir: &Path, intra_threads: usize) -> Result<Self> {
        Ok(Self {
            landmarks: Landmark106::new(&models_dir.join(LANDMARK_2D106.name), intra_threads)?,
            fiqa: Fiqa::new(&models_dir.join(EDIFFIQA_TINY.name), intra_threads)?,
            smile: Smile::new(&models_dir.join(HSEMOTION_B0.name), intra_threads)?,
        })
    }

    fn grade_one(
        &self,
        img: &RgbImage,
        bbox: &BBox,
        landmarks: &[[f32; 2]; 5],
    ) -> Result<FaceExtras> {
        let usable = [bbox.x, bbox.y, bbox.w, bbox.h]
            .iter()
            .all(|v| v.is_finite())
            && bbox.w > 0.0
            && bbox.h > 0.0;
        if !usable {
            return Ok(FaceExtras::default());
        }
        let points = self.landmarks.points(img, bbox)?;
        let quality = if landmarks.iter().flatten().all(|v| v.is_finite()) {
            Some(self.fiqa.quality(&align_face(img, landmarks))?)
        } else {
            None
        };
        let smile = self.smile.smile(img, bbox)?;
        let finite = |v: f32| v.is_finite().then_some(v);
        Ok(FaceExtras {
            eye_ratio: finite(eye_ratio(&points)),
            quality: quality.and_then(finite),
            smile: smile.and_then(finite),
        })
    }
}

impl FaceGrader for Grader {
    fn grade(&self, img: &RgbImage, faces: &[(BBox, [[f32; 2]; 5])]) -> Result<Vec<FaceExtras>> {
        faces
            .iter()
            .map(|(bbox, landmarks)| self.grade_one(img, bbox, landmarks))
            .collect()
    }
}
