//! SCRFD face detector (InsightFace `scrfd_*_bnkps`, 5 landmarks).
//!
//! Model inspection (ort 2.0.0-rc.15, ONNX Runtime, 2026-12-06), confirmed on this machine:
//! - `scrfd_10g_bnkps.onnx` (antelopev2): input `"input.1"` f32 `[1, 3, ?, ?]` (dynamic H/W).
//!   Nine f32 outputs, in this order: scores `"448"`, `"471"`, `"494"` `[N, 1]`; box distances
//!   `"451"`, `"474"`, `"497"` `[N, 4]`; landmark offsets `"454"`, `"477"`, `"500"` `[N, 10]`,
//!   for strides 8, 16, 32. The declared N (12800/3200/800) is the 640x640 value, but N follows
//!   the input at run time: 448x640 gives 8960/2240/560, 1440x1920 gives 86400/21600/5400,
//!   128x128 gives 512/128/32, i.e. `(H/s)·(W/s)·2`: two anchors per cell.
//! - `scrfd_2.5g_bnkps.onnx` (buffalo_m): same input and layout; outputs `"446"`, `"466"`,
//!   `"486"` (scores), `"449"`, `"469"`, `"489"` (boxes), `"452"`, `"472"`, `"492"` (landmarks),
//!   declared with a dynamic N.
//! - Both graphs start with `Conv(input.1, ...)`: no mean/std is baked in, so the caller
//!   normalizes. Scores come out of a sigmoid already (0..1).
//! - The 10G file also carries 149 `value_info` shapes inferred at 640x640. The CPU provider
//!   re-infers them, but DirectML trusts them and fails at `Reshape_223` (whose target shape is
//!   a dynamic `[-1, 10]`) for any other size. DirectML sessions therefore load the model with
//!   declared shapes stripped (`runtime::strip_declared_shapes`).
//!
//! Preprocessing follows InsightFace `SCRFD.detect`: resize keeping the aspect ratio (here: long
//! edge to `long_edge`, never upscaling), place top-left in a zero-byte canvas whose sides are
//! multiples of 32, RGB, `(pixel - 127.5) / 128.0`, NCHW. Decoding: anchor centres
//! `(x·stride, y·stride)` row-major, each repeated twice; box = centre ∓ distance·stride;
//! landmarks = centre + offset·stride; keep `score >= threshold`; NMS; divide by the scale.

use std::path::Path;
use std::time::Instant;

use image::RgbImage;
use image::imageops::{FilterType, resize};
use ort::session::Session;
use ort::value::Tensor;
use parking_lot::Mutex;
use pf_core::config::NMS_IOU;
use pf_core::traits::FaceDetector;
use pf_core::types::{BBox, DetectedFace};
use pf_core::{Error, Result};

use crate::runtime::{Provider, cpu_session, directml_session, ie};

const STRIDES: [u32; 3] = [8, 16, 32];
const ANCHORS_PER_CELL: usize = 2;
const PAD_MULTIPLE: u32 = 32;
const MEAN: f32 = 127.5;
const STD: f32 = 128.0;

/// How an image is scaled and padded into the detector input, and how to map back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    /// Detector pixels per image pixel (<= 1).
    pub scale: f32,
    pub resized_w: u32,
    pub resized_h: u32,
    /// Tensor size: the resized image padded right/bottom to multiples of 32.
    pub tensor_w: u32,
    pub tensor_h: u32,
}

impl Letterbox {
    pub fn new(img_w: u32, img_h: u32, long_edge: u32) -> Self {
        let long = img_w.max(img_h).max(1);
        let scale = if long_edge == 0 || long <= long_edge {
            1.0
        } else {
            long_edge as f32 / long as f32
        };
        let dim = |d: u32| ((d as f32 * scale).round() as u32).max(1);
        let (resized_w, resized_h) = (dim(img_w), dim(img_h));
        let pad = |d: u32| d.div_ceil(PAD_MULTIPLE) * PAD_MULTIPLE;
        Self {
            scale,
            resized_w,
            resized_h,
            tensor_w: pad(resized_w),
            tensor_h: pad(resized_h),
        }
    }

    /// Detector-input coordinates to image coordinates.
    pub fn to_image(&self, p: [f32; 2]) -> [f32; 2] {
        [p[0] / self.scale, p[1] / self.scale]
    }
}

/// Decodes one anchor: returns the box `[x1, y1, x2, y2]` and five landmarks, in detector-input
/// pixels. `dist` and `kps` are the raw model outputs (in units of `stride`).
pub fn decode_anchor(
    centre: [f32; 2],
    stride: f32,
    dist: [f32; 4],
    kps: [f32; 10],
) -> ([f32; 4], [[f32; 2]; 5]) {
    let [cx, cy] = centre;
    let bbox = [
        cx - dist[0] * stride,
        cy - dist[1] * stride,
        cx + dist[2] * stride,
        cy + dist[3] * stride,
    ];
    let mut lms = [[0.0f32; 2]; 5];
    for (k, lm) in lms.iter_mut().enumerate() {
        *lm = [cx + kps[2 * k] * stride, cy + kps[2 * k + 1] * stride];
    }
    (bbox, lms)
}

fn iou(a: &BBox, b: &BBox) -> f32 {
    let ix = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let iy = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if ix <= 0.0 || iy <= 0.0 {
        return 0.0;
    }
    let inter = ix * iy;
    let union = a.w * a.h + b.w * b.h - inter;
    if union <= 0.0 { 0.0 } else { inter / union }
}

/// Greedy non-maximum suppression: highest score first, drops boxes whose IoU with a kept box
/// exceeds `iou_threshold`. Returns the kept faces by descending score.
pub fn nms(mut faces: Vec<DetectedFace>, iou_threshold: f32) -> Vec<DetectedFace> {
    faces.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<DetectedFace> = Vec::with_capacity(faces.len());
    for f in faces {
        if kept.iter().all(|k| iou(&k.bbox, &f.bbox) <= iou_threshold) {
            kept.push(f);
        }
    }
    kept
}

/// Builds the normalized NCHW input for `img` under `lb`.
fn input_tensor(img: &RgbImage, lb: &Letterbox) -> Vec<f32> {
    let resized;
    let src = if (lb.resized_w, lb.resized_h) == img.dimensions() {
        img
    } else {
        resized = resize(img, lb.resized_w, lb.resized_h, FilterType::Triangle);
        &resized
    };
    let (tw, th) = (lb.tensor_w as usize, lb.tensor_h as usize);
    let plane = tw * th;
    // Padding is zero bytes before normalization, as in InsightFace.
    let mut data = vec![(0.0 - MEAN) / STD; 3 * plane];
    let (rw, raw) = (src.width() as usize, src.as_raw());
    for y in 0..src.height() as usize {
        let row = &raw[y * rw * 3..(y + 1) * rw * 3];
        for (x, px) in row.as_chunks::<3>().0.iter().enumerate() {
            let i = y * tw + x;
            data[i] = (px[0] as f32 - MEAN) / STD;
            data[plane + i] = (px[1] as f32 - MEAN) / STD;
            data[2 * plane + i] = (px[2] as f32 - MEAN) / STD;
        }
    }
    data
}

/// SCRFD detector behind a mutex-guarded ONNX session.
pub struct ScrfdDetector {
    session: Mutex<Session>,
    provider: Provider,
}

impl ScrfdDetector {
    /// Loads the model on `provider` and runs one warm-up inference. Errors if either fails.
    pub fn new(path: &Path, provider: Provider, intra_threads: usize) -> Result<Self> {
        let session = match provider {
            Provider::DirectMl => directml_session(path, intra_threads)?,
            Provider::Cpu => cpu_session(path, intra_threads)?,
        };
        if session.inputs().len() != 1 || session.outputs().len() != 9 {
            return Err(Error::Inference(format!(
                "{}: expected 1 input and 9 outputs, found {} and {}",
                path.display(),
                session.inputs().len(),
                session.outputs().len()
            )));
        }
        let det = Self {
            session: Mutex::new(session),
            provider,
        };
        // Two input shapes, so a provider that only copes with one fails here, not later.
        det.detect(&RgbImage::new(640, 640), 640, 0.5)?;
        det.detect(&RgbImage::new(320, 224), 640, 0.5)?;
        Ok(det)
    }

    /// Loads on DirectML when asked and possible, otherwise on CPU.
    pub fn load(path: &Path, use_directml: bool, intra_threads: usize) -> Result<Self> {
        if use_directml {
            match Self::new(path, Provider::DirectMl, intra_threads) {
                Ok(d) => return Ok(d),
                Err(e) => tracing::warn!("SCRFD on DirectML failed, using CPU: {e}"),
            }
        }
        Self::new(path, Provider::Cpu, intra_threads)
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    /// Runs the model; returns candidates in detector-input pixels, before NMS.
    fn run(&self, data: Vec<f32>, lb: &Letterbox, threshold: f32) -> Result<Vec<DetectedFace>> {
        let (tw, th) = (lb.tensor_w as usize, lb.tensor_h as usize);
        let input = Tensor::from_array(([1usize, 3, th, tw], data)).map_err(ie)?;
        let mut session = self.session.lock();
        let outputs = session.run(ort::inputs![input]).map_err(ie)?;
        let mut tensors: Vec<&[f32]> = Vec::with_capacity(9);
        for idx in 0..9 {
            tensors.push(outputs[idx].try_extract_tensor::<f32>().map_err(ie)?.1);
        }
        let mut faces = Vec::new();
        for (level, &stride) in STRIDES.iter().enumerate() {
            let (fw, fh) = (tw / stride as usize, th / stride as usize);
            let n = fw * fh * ANCHORS_PER_CELL;
            for (idx, width) in [(level, 1), (level + 3, 4), (level + 6, 10)] {
                if tensors[idx].len() != n * width {
                    return Err(Error::Inference(format!(
                        "SCRFD output {idx}: {} values, expected {n}x{width}",
                        tensors[idx].len()
                    )));
                }
            }
            let (scores, dists, kps) = (tensors[level], tensors[level + 3], tensors[level + 6]);
            for (i, &score) in scores.iter().enumerate() {
                if score < threshold {
                    continue;
                }
                let cell = i / ANCHORS_PER_CELL;
                let centre = [
                    ((cell % fw) as u32 * stride) as f32,
                    ((cell / fw) as u32 * stride) as f32,
                ];
                let d: [f32; 4] = dists[i * 4..i * 4 + 4].try_into().expect("4 values");
                let k: [f32; 10] = kps[i * 10..i * 10 + 10].try_into().expect("10 values");
                let (b, lms) = decode_anchor(centre, stride as f32, d, k);
                faces.push(DetectedFace {
                    bbox: BBox {
                        x: b[0],
                        y: b[1],
                        w: b[2] - b[0],
                        h: b[3] - b[1],
                    },
                    score,
                    landmarks: lms,
                });
            }
        }
        Ok(faces)
    }
}

impl FaceDetector for ScrfdDetector {
    fn detect(
        &self,
        img: &RgbImage,
        long_edge: u32,
        det_threshold: f32,
    ) -> Result<Vec<DetectedFace>> {
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Ok(Vec::new());
        }
        let started = Instant::now();
        let lb = Letterbox::new(w, h, long_edge);
        let data = input_tensor(img, &lb);
        let candidates = self.run(data, &lb, det_threshold)?;
        let (wf, hf) = (w as f32, h as f32);
        let faces: Vec<DetectedFace> = nms(candidates, NMS_IOU)
            .into_iter()
            .map(|f| {
                let [x1, y1] = lb.to_image([f.bbox.x, f.bbox.y]);
                let [x2, y2] = lb.to_image([f.bbox.x + f.bbox.w, f.bbox.y + f.bbox.h]);
                let (x1, y1) = (x1.clamp(0.0, wf), y1.clamp(0.0, hf));
                let (x2, y2) = (x2.clamp(0.0, wf), y2.clamp(0.0, hf));
                DetectedFace {
                    bbox: BBox {
                        x: x1,
                        y: y1,
                        w: x2 - x1,
                        h: y2 - y1,
                    },
                    score: f.score,
                    landmarks: f.landmarks.map(|p| lb.to_image(p)),
                }
            })
            .collect();
        tracing::trace!(
            "SCRFD {}x{} -> {}x{}: {} faces in {:?}",
            w,
            h,
            lb.tensor_w,
            lb.tensor_h,
            faces.len(),
            started.elapsed()
        );
        Ok(faces)
    }
}
