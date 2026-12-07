//! The analysis stage of one photo: the signals stored per face and per photo.
//!
//! Tier 0 (always): landmarks, embedding norm and blur from the analyzer, pose from the
//! landmarks, and the size relative to the photo's largest face. Blur is measured on the aligned
//! crop, so a face cut off by the photo's edge (black border in the crop) reads sharper than it
//! is; that is accepted. Tier 1 (only with the extra models loaded): eyes, quality and smile.

use std::panic::{AssertUnwindSafe, catch_unwind};

use pf_core::FaceGrader;
use pf_core::config::GRADE_MIN_FACE_PX;
use pf_core::types::{AnalyzedFace, FaceExtras, FaceSignals, PhotoSignals};
use pf_imaging::RgbImage;

/// Signals for every face of one photo, and whether the grader ran. `rel_sizes` holds one
/// relative size per face, computed by the caller. `grader` is asked only for main subjects
/// (by `bg_face_ratio`) whose box short side is at least `GRADE_MIN_FACE_PX`. `graded` is true
/// when a grader was present and did not fail, even if no face was passed to it. A grader error
/// (or a wrong number of results, or a panic) is logged and gives `FaceExtras::default()` for
/// all, and `false`: the photo is still indexed.
pub(crate) fn face_signals(
    img: &RgbImage,
    faces: &[AnalyzedFace],
    rel_sizes: &[f32],
    grader: Option<&dyn FaceGrader>,
    bg_face_ratio: f32,
) -> (Vec<FaceSignals>, bool) {
    debug_assert_eq!(faces.len(), rel_sizes.len(), "one rel_size per face");
    let mut signals: Vec<FaceSignals> = faces
        .iter()
        .zip(rel_sizes)
        .map(|(f, &rel_size)| {
            let pose = pf_analysis::pose(&f.landmarks);
            FaceSignals {
                landmarks: f.landmarks,
                norm: f.norm,
                rel_size,
                blur: f.blur,
                roll: pose.roll,
                yaw: pose.yaw,
                pitch: pose.pitch,
                extras: FaceExtras::default(),
            }
        })
        .collect();
    let Some(grader) = grader else {
        return (signals, false);
    };

    let min_side = GRADE_MIN_FACE_PX as f32;
    let picked: Vec<usize> = faces
        .iter()
        .zip(rel_sizes)
        .enumerate()
        .filter(|(_, (f, rel))| {
            pf_analysis::is_main(**rel, bg_face_ratio) && f.bbox.w.min(f.bbox.h) >= min_side
        })
        .map(|(i, _)| i)
        .collect();
    if picked.is_empty() {
        return (signals, true);
    }
    let asked: Vec<_> = picked
        .iter()
        .map(|&i| (faces[i].bbox, faces[i].landmarks))
        .collect();
    let graded = catch_unwind(AssertUnwindSafe(|| grader.grade(img, &asked)));
    match graded {
        Ok(Ok(extras)) if extras.len() == picked.len() => {
            for (&i, e) in picked.iter().zip(extras) {
                signals[i].extras = e;
            }
            (signals, true)
        }
        Ok(Ok(extras)) => {
            tracing::warn!(
                "the extra models gave {} results for {} faces; this photo is not graded",
                extras.len(),
                picked.len()
            );
            (signals, false)
        }
        Ok(Err(err)) => {
            tracing::warn!("the extra models failed; this photo is not graded: {err}");
            (signals, false)
        }
        Err(_) => {
            tracing::warn!("the extra models panicked; this photo is not graded");
            (signals, false)
        }
    }
}

/// The photo's signals: the EXIF capture time when there is one, else the file's modified time
/// (in whole seconds); the dHash of the decoded pixels.
pub(crate) fn photo_signals(
    img: &RgbImage,
    exif_time: Option<i64>,
    mtime_ms: i64,
    graded: bool,
) -> PhotoSignals {
    let (taken_at, taken_exif) = match exif_time {
        Some(t) => (t, true),
        None => (mtime_ms.div_euclid(1000), false),
    };
    PhotoSignals {
        taken_at,
        taken_exif,
        dhash: pf_analysis::dhash(img),
        graded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_core::fake::{FakeAnalyzer, FakeGrader};
    use pf_core::types::{AnalyzeOpts, BBox};
    use pf_core::{FaceAnalyzer, Result};

    /// Two faces for `FakeAnalyzer`: red on the left two-thirds, green on the right third.
    fn two_face_image() -> RgbImage {
        RgbImage::from_fn(300, 180, |x, _| {
            if x < 200 { [255, 0, 0] } else { [0, 255, 0] }.into()
        })
    }

    struct Wrong;
    impl FaceGrader for Wrong {
        fn grade(&self, _: &RgbImage, _: &[(BBox, [[f32; 2]; 5])]) -> Result<Vec<FaceExtras>> {
            Ok(Vec::new())
        }
    }

    struct Panics;
    impl FaceGrader for Panics {
        fn grade(&self, _: &RgbImage, _: &[(BBox, [[f32; 2]; 5])]) -> Result<Vec<FaceExtras>> {
            panic!("model blew up")
        }
    }

    #[test]
    fn a_bad_grader_answer_means_not_graded() {
        let img = two_face_image();
        let faces = FakeAnalyzer.analyze(&img, &AnalyzeOpts::INDEX).unwrap();
        let rel = pf_analysis::rel_sizes(&faces.iter().map(|f| f.bbox).collect::<Vec<_>>());
        let (ok, graded) = face_signals(&img, &faces, &rel, Some(&FakeGrader), 0.33);
        assert!(graded);
        assert!(ok.iter().all(|s| s.extras.eye_ratio.is_some()));
        for bad in [&Wrong as &dyn FaceGrader, &Panics] {
            let (s, graded) = face_signals(&img, &faces, &rel, Some(bad), 0.33);
            assert!(!graded);
            assert!(s.iter().all(|s| s.extras == FaceExtras::default()));
            assert_eq!(s[0].blur, ok[0].blur, "tier 0 is kept");
        }
    }

    #[test]
    fn the_capture_time_prefers_exif() {
        let img = RgbImage::new(8, 8);
        let exif = photo_signals(&img, Some(42), 1_999, true);
        assert_eq!(
            (exif.taken_at, exif.taken_exif, exif.graded),
            (42, true, true)
        );
        let file = photo_signals(&img, None, 1_999, false);
        assert_eq!((file.taken_at, file.taken_exif), (1, false));
        // Before 1970 the seconds round down, not toward zero.
        assert_eq!(photo_signals(&img, None, -1, false).taken_at, -1);
    }
}
