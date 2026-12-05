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
    pub photos: usize,
    pub faces: usize,
    /// Mean decode (read + decode + orient) time per photo.
    pub decode_ms: f32,
    /// Mean detection time per photo (includes the detector's resize).
    pub detect_ms: f32,
    /// Alignment plus embedding time, divided by the number of faces.
    pub embed_ms_per_face: f32,
    /// Photos through the whole pipeline (decode, detect, embed) per second of wall time.
    pub photos_per_sec: f32,
}

/// Runs decode → detect → embed over the first `limit` photos under `photos` (sorted by
/// path), one photo at a time on the calling thread, with `AnalyzeOpts::INDEX`. The first
/// photo is analysed once untimed beforehand so one-off session setup is not counted.
pub fn run_speed(engine: &FaceEngine, photos: &Path, limit: usize) -> Result<SpeedReport> {
    let mut files = list_photos(photos)?;
    files.truncate(limit);
    let Some((_, first)) = files.first() else {
        return Err(Error::Invalid(format!(
            "no photos to time under {}",
            photos.display()
        )));
    };
    engine.analyze_timed(&pf_imaging::load_oriented(first)?, &AnalyzeOpts::INDEX)?;

    let (mut decode, mut detect, mut embed, mut faces) = (0.0f64, 0.0f64, 0.0f64, 0usize);
    let started = Instant::now();
    for (_, path) in &files {
        let t = Instant::now();
        let img = pf_imaging::load_oriented(path)?;
        decode += t.elapsed().as_secs_f64() * 1000.0;
        let (_, timing) = engine.analyze_timed(&img, &AnalyzeOpts::INDEX)?;
        detect += f64::from(timing.detect_ms);
        embed += f64::from(timing.embed_ms);
        faces += timing.faces;
    }
    let wall = started.elapsed().as_secs_f64();

    let n = files.len() as f64;
    Ok(SpeedReport {
        provider: engine.provider().as_str().to_string(),
        photos: files.len(),
        faces,
        decode_ms: (decode / n) as f32,
        detect_ms: (detect / n) as f32,
        embed_ms_per_face: if faces == 0 {
            0.0
        } else {
            (embed / faces as f64) as f32
        },
        photos_per_sec: if wall > 0.0 { (n / wall) as f32 } else { 0.0 },
    })
}
