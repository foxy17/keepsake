//! Per-photo and per-face timing of the indexing pipeline on one provider.

use std::path::Path;
use std::time::Instant;

use pf_core::types::AnalyzeOpts;
use pf_core::{Error, Result};
use pf_inference::FaceEngine;
use serde::Serialize;

use crate::folder::list_photos;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SpeedReport {
    /// The provider the engine actually runs on (`cpu` / `directml`).
    pub provider: String,
    /// Readable photos timed (at most `limit`).
    pub photos: usize,
    pub faces: usize,
    /// Mean decode (read + decode + orient) time per photo.
    pub decode_ms: f32,
    /// Mean detection time per photo (includes the detector's resize).
    pub detect_ms: f32,
    /// Alignment plus embedding time, divided by the number of faces.
    pub embed_ms_per_face: f32,
    /// Timed photos per second of wall time spent decoding and analysing them.
    pub photos_per_sec: f32,
}

/// Runs decode → detect → embed over the first `limit` readable photos under `photos`
/// (sorted by path), one photo at a time on the calling thread, with `AnalyzeOpts::INDEX`.
/// Files that cannot be decoded are reported on stderr and skipped. The first photo is also
/// analysed once untimed beforehand, so one-off session setup is not counted.
pub fn run_speed(engine: &FaceEngine, photos: &Path, limit: usize) -> Result<SpeedReport> {
    let files = list_photos(photos)?;
    let (mut decode, mut detect, mut embed, mut wall) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let (mut timed, mut faces) = (0usize, 0usize);
    for (_, path) in &files {
        if timed == limit {
            break;
        }
        let started = Instant::now();
        let img = match pf_imaging::load_oriented(path) {
            Ok(img) => img,
            Err(e) => {
                eprintln!("skipping unreadable photo: {e}");
                continue;
            }
        };
        let decode_ms = ms_since(started);
        if timed == 0 {
            engine.analyze_timed(&img, &AnalyzeOpts::INDEX)?; // warm-up, untimed
        }
        let started = Instant::now();
        let (_, timing) = engine.analyze_timed(&img, &AnalyzeOpts::INDEX)?;
        wall += decode_ms + ms_since(started);
        decode += decode_ms;
        detect += f64::from(timing.detect_ms);
        embed += f64::from(timing.embed_ms);
        faces += timing.faces;
        timed += 1;
    }
    if timed == 0 {
        return Err(Error::Invalid(format!(
            "no readable photos to time under {}",
            photos.display()
        )));
    }

    let n = timed as f64;
    Ok(SpeedReport {
        provider: engine.provider().as_str().to_string(),
        photos: timed,
        faces,
        decode_ms: (decode / n) as f32,
        detect_ms: (detect / n) as f32,
        embed_ms_per_face: if faces == 0 {
            0.0
        } else {
            (embed / faces as f64) as f32
        },
        photos_per_sec: if wall > 0.0 {
            (n * 1000.0 / wall) as f32
        } else {
            0.0
        },
    })
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}
