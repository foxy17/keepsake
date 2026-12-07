//! The analysis stage of indexing: signals stored per photo and face, the extra models asked
//! only about large main subjects, and bursts regrouped after every run.

mod common;

use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use common::*;
use pf_core::api::{EventFeaturesPatch, IndexState, Strictness};
use pf_core::config::ANALYSIS_VERSION;
use pf_core::fake::{FakeAnalyzer, FakeGrader};
use pf_core::testing::write_signal_png;
use pf_core::types::{AnalyzeOpts, BBox, FaceExtras};
use pf_core::{Error, FaceAnalyzer, FaceGrader, Result};
use pf_imaging::RgbImage;
use pf_store::{AnalysisState, CleanupInput, EventUpdate};

/// 2023-11-14T22:13:43.456Z as a file time.
const FILE_TIME_MS: u64 = 1_700_000_023_456;

/// Writes a `w`x`h` fixture at `<photos>/rel` (see `write_signal_png`) with its modified time
/// set to `ms` after the epoch.
#[allow(clippy::too_many_arguments)]
fn fixture(
    e: &Env,
    rel: &str,
    (w, h): (u32, u32),
    left: [u8; 3],
    right: [u8; 3],
    left_sig: Option<[u8; 3]>,
    right_sig: Option<[u8; 3]>,
    ms: u64,
) {
    let path = e.photos.join(rel);
    write_signal_png(&path, w, h, left, right, left_sig, right_sig);
    set_mtime(&path, ms);
}

fn set_mtime(path: &Path, ms: u64) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_millis(ms))
        .unwrap();
}

/// The two-face photo: a 200x180 face (with `[200, 255, 255]` signals) and a 100x180 face
/// (no marker: the fake defaults), so the second is half the first.
fn two_faces(e: &Env, rel: &str) {
    fixture(
        e,
        rel,
        (300, 180),
        RED,
        GREEN,
        Some([200, 255, 255]),
        None,
        FILE_TIME_MS,
    );
}

fn set_grader(e: &Env, grader: Arc<dyn FaceGrader>) {
    *e.grader.write().unwrap() = Some(grader);
}

fn input(e: &Env, rel: &str) -> CleanupInput {
    e.store
        .cleanup_inputs(e.event)
        .unwrap()
        .into_iter()
        .find(|p| p.rel_path == rel)
        .unwrap_or_else(|| panic!("{rel} not indexed"))
}

fn state(e: &Env, rel: &str) -> AnalysisState {
    e.store
        .analysis_state(photo_id(e, rel))
        .unwrap()
        .expect("photo row")
}

fn decoded(e: &Env, rel: &str) -> RgbImage {
    pf_imaging::load_oriented(&e.photos.join(rel)).unwrap()
}

fn set_bg_face_ratio(e: &Env, ratio: f32) {
    e.store
        .update_event(
            e.event,
            EventUpdate {
                features: Some(EventFeaturesPatch {
                    bg_face_ratio: Some(ratio),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
}

/// `FakeGrader` that records the boxes it was asked about.
#[derive(Default)]
struct RecordingGrader(Mutex<Vec<BBox>>);

impl FaceGrader for RecordingGrader {
    fn grade(&self, img: &RgbImage, faces: &[(BBox, [[f32; 2]; 5])]) -> Result<Vec<FaceExtras>> {
        self.0.lock().unwrap().extend(faces.iter().map(|(b, _)| *b));
        FakeGrader.grade(img, faces)
    }
}

struct FailingGrader;

impl FaceGrader for FailingGrader {
    fn grade(&self, _: &RgbImage, _: &[(BBox, [[f32; 2]; 5])]) -> Result<Vec<FaceExtras>> {
        Err(Error::Inference("the extra models failed".into()))
    }
}

/// Checks the signals every analysed face has, with or without the extra models: landmarks,
/// norm and blur from the analyzer, pose from the landmarks, `rel_size` 1.0 then 0.5.
fn assert_tier0(e: &Env, rel: &str, got: &CleanupInput) {
    let expected = FakeAnalyzer
        .analyze(&decoded(e, rel), &AnalyzeOpts::INDEX)
        .unwrap();
    assert_eq!(got.faces.len(), 2, "both faces have signals");
    for ((face, want), rel_size) in got.faces.iter().zip(&expected).zip([1.0, 0.5]) {
        let s = &face.signals;
        assert_eq!(face.bbox, want.bbox);
        assert_eq!(s.landmarks, want.landmarks);
        assert_eq!(s.norm, want.norm);
        assert_eq!(s.blur, want.blur);
        assert!(
            (s.rel_size - rel_size).abs() < 1e-3,
            "rel_size {}",
            s.rel_size
        );
        let pose = pf_analysis::pose(&want.landmarks);
        assert_eq!((s.roll, s.yaw, s.pitch), (pose.roll, pose.yaw, pose.pitch));
    }
    assert_eq!(got.faces[0].signals.blur, 200.0, "the marker's blur");
    assert_eq!(got.faces[1].signals.blur, 100.0, "the default blur");
}

#[tokio::test]
async fn indexing_stores_signals_for_every_face() {
    let e = env();
    set_grader(&e, Arc::new(FakeGrader));
    two_faces(&e, "a.png");
    index(&e).await;

    let got = input(&e, "a.png");
    assert_tier0(&e, "a.png", &got);
    assert_eq!(
        got.faces[0].signals.extras,
        FaceExtras {
            eye_ratio: Some(0.5),
            quality: Some(200.0 / 255.0),
            smile: Some(1.0),
        }
    );
    assert_eq!(
        got.faces[1].signals.extras,
        FaceExtras {
            eye_ratio: Some(0.30),
            quality: Some(0.8),
            smile: Some(0.5),
        }
    );
    assert_eq!(
        got.taken_at,
        Some(1_700_000_023),
        "the file time, in seconds"
    );
    assert!(!got.taken_exif);
    assert_eq!(got.dhash, Some(pf_analysis::dhash(&decoded(&e, "a.png"))));
    let st = state(&e, "a.png");
    assert_eq!(st.analysis_ver, ANALYSIS_VERSION);
    assert!(st.graded);
    assert_eq!(e.store.event_counts(e.event).unwrap().unanalysed, 0);
}

#[tokio::test]
async fn without_a_grader_extras_are_null() {
    let e = env();
    two_faces(&e, "a.png");
    let status = index(&e).await;
    assert_eq!(status.state, IndexState::Done);

    let got = input(&e, "a.png");
    assert_tier0(&e, "a.png", &got);
    for face in &got.faces {
        assert_eq!(face.signals.extras, FaceExtras::default());
    }
    assert_eq!(got.taken_at, Some(1_700_000_023));
    assert!(got.dhash.is_some());
    let st = state(&e, "a.png");
    assert_eq!(st.analysis_ver, ANALYSIS_VERSION);
    assert!(!st.graded);
}

#[tokio::test]
async fn only_large_main_subjects_are_graded() {
    let e = env();
    let grader = Arc::new(RecordingGrader::default());
    set_grader(&e, Arc::clone(&grader) as Arc<dyn FaceGrader>);
    set_bg_face_ratio(&e, 0.6);
    two_faces(&e, "a.png");
    // One 40x90 face: a main subject, but its short side is under GRADE_MIN_FACE_PX.
    fixture(
        &e,
        "small.png",
        (60, 90),
        BLUE,
        BLUE,
        None,
        None,
        FILE_TIME_MS,
    );
    index(&e).await;

    let asked = grader.0.lock().unwrap().clone();
    let a = input(&e, "a.png");
    assert_eq!(
        asked,
        vec![a.faces[0].bbox],
        "only the larger face of a.png"
    );
    assert!(a.faces[0].signals.extras.eye_ratio.is_some());
    assert_eq!(a.faces[1].signals.extras, FaceExtras::default());

    let small = input(&e, "small.png");
    assert_eq!(small.faces.len(), 1);
    assert_eq!(small.faces[0].signals.extras, FaceExtras::default());
    // The grader was there and did not fail, even though no face was passed to it.
    assert!(state(&e, "small.png").graded);
    assert!(state(&e, "a.png").graded);
}

#[tokio::test]
async fn a_grader_error_does_not_fail_the_photo() {
    let e = env();
    set_grader(&e, Arc::new(FailingGrader));
    two_faces(&e, "a.png");
    let status = index(&e).await;
    assert_eq!((status.state, status.errors), (IndexState::Done, 0));

    assert_eq!(photo_count(&e), 1);
    assert_eq!(error_count(&e), 0);
    let got = input(&e, "a.png");
    assert_tier0(&e, "a.png", &got);
    for face in &got.faces {
        assert_eq!(face.signals.extras, FaceExtras::default());
    }
    let st = state(&e, "a.png");
    assert_eq!(st.analysis_ver, ANALYSIS_VERSION);
    assert!(!st.graded);
}

/// One 200x180 face per frame (the same person), with optional `[blur, eyes, smile]` signals.
fn frame(e: &Env, rel: &str, sig: Option<[u8; 3]>, secs_after: u64) {
    fixture(
        e,
        rel,
        (300, 180),
        RED,
        RED,
        sig,
        None,
        FILE_TIME_MS + secs_after * 1000,
    );
}

#[tokio::test]
async fn bursts_are_recomputed_after_each_run() {
    let e = env();
    set_grader(&e, Arc::new(FakeGrader));
    frame(&e, "a.png", None, 0);
    // Eyes byte 0: closed eyes.
    frame(&e, "b.png", Some([100, 0, 128]), 1);
    // Sharp, eyes open, smiling.
    frame(&e, "c.png", Some([255, 255, 255]), 2);
    index(&e).await;

    let burst = [
        photo_id(&e, "a.png"),
        photo_id(&e, "b.png"),
        photo_id(&e, "c.png"),
    ];
    let first = *burst.iter().min().unwrap();
    for rel in ["a.png", "b.png", "c.png"] {
        assert_eq!(
            state(&e, rel).burst_id,
            Some(first),
            "{rel} is in the burst"
        );
    }
    assert!(state(&e, "c.png").burst_best);
    assert!(!state(&e, "a.png").burst_best && !state(&e, "b.png").burst_best);
    assert!(state(&e, "b.png").auto_hidden, "the blink is hidden");
    assert!(!state(&e, "a.png").auto_hidden && !state(&e, "c.png").auto_hidden);

    frame(&e, "d.png", None, 3);
    frame(&e, "e.png", None, 63);
    index(&e).await;
    assert_eq!(
        state(&e, "d.png").burst_id,
        Some(first),
        "d joins the burst"
    );
    assert_eq!(
        state(&e, "e.png").burst_id,
        None,
        "a minute later is no burst"
    );
    assert!(state(&e, "c.png").burst_best);
    assert!(!state(&e, "d.png").burst_best);

    // A run that only drops photos regroups too: d is left alone.
    for rel in ["a.png", "b.png", "c.png"] {
        std::fs::remove_file(e.photos.join(rel)).unwrap();
    }
    index(&e).await;
    assert_eq!(state(&e, "d.png").burst_id, None);
    assert!(!state(&e, "d.png").burst_best);
}

#[tokio::test]
async fn ids_do_not_change_when_bursts_are_recomputed() {
    let e = env();
    set_grader(&e, Arc::new(FakeGrader));
    frame(&e, "a.png", None, 0);
    frame(&e, "b.png", Some([100, 0, 128]), 1);
    two_faces(&e, "c.png");
    index(&e).await;

    let ids = |e: &Env| {
        let photos = photo_paths(e);
        let faces: Vec<(i64, i64)> = e
            .store
            .load_faces(e.event)
            .unwrap()
            .into_iter()
            .map(|f| (f.face_id, f.photo_id))
            .collect();
        (photos, faces)
    };
    let before = ids(&e);
    assert_eq!(before.1.len(), 4);
    pf_indexer::recompute_cleanup(&e.store, e.event).unwrap();
    assert_eq!(ids(&e), before);
    assert!(state(&e, "a.png").burst_id.is_some(), "a burst was written");

    e.store
        .update_event(
            e.event,
            EventUpdate {
                features: Some(EventFeaturesPatch {
                    cleanup_strictness: Some(Strictness::Loose),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    pf_indexer::recompute_cleanup(&e.store, e.event).unwrap();
    assert_eq!(ids(&e), before);
}
