//! ONNX Runtime sessions: one environment per process, DirectML with CPU fallback.

use std::fmt::Display;
use std::path::Path;
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::{GraphOptimizationLevel, SessionBuilder};
use pf_core::{Error, Result};

/// Where a session's work runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
    DirectMl,
    Cpu,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::DirectMl => "directml",
            Provider::Cpu => "cpu",
        }
    }
}

/// Maps any ONNX Runtime (or other) error into `Error::Inference`.
pub(crate) fn ie(e: impl Display) -> Error {
    Error::Inference(e.to_string())
}

/// The process-wide ONNX Runtime environment, created on first use.
fn environment() -> Result<&'static Environment> {
    static ENV: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        ort::init()
            .with_name("photofinder")
            .build()
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| Error::Inference(format!("onnx runtime init: {e}")))
}

fn base_builder(intra_threads: usize) -> Result<SessionBuilder> {
    Session::builder(environment()?)
        .map_err(ie)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(ie)?
        .with_intra_threads(intra_threads.max(1))
        .map_err(ie)
}

/// Builds a CPU session for the model at `path`.
pub(crate) fn cpu_session(path: &Path, intra_threads: usize) -> Result<Session> {
    base_builder(intra_threads)?
        .commit_from_file(path)
        .map_err(|e| Error::Inference(format!("{}: {e}", path.display())))
}

/// Runs a one-input session on an NCHW `f32` tensor and returns its first output, flattened.
pub(crate) fn run_first_output(
    session: &parking_lot::Mutex<Session>,
    shape: [usize; 4],
    data: Vec<f32>,
) -> Result<Vec<f32>> {
    let input = ort::value::Tensor::from_array((shape, data)).map_err(ie)?;
    let mut session = session.lock();
    let outputs = session.run(ort::inputs![input]).map_err(ie)?;
    let (_, values) = outputs[0].try_extract_tensor::<f32>().map_err(ie)?;
    Ok(values.to_vec())
}

/// `img` as a 1x3xHxW `f32` tensor (RGB planes), each byte mapped through `f(channel, byte)`.
pub(crate) fn nchw(img: &image::RgbImage, f: impl Fn(usize, u8) -> f32) -> Vec<f32> {
    let plane = (img.width() * img.height()) as usize;
    let mut data = vec![0f32; 3 * plane];
    for (i, px) in img.as_raw().as_chunks::<3>().0.iter().enumerate() {
        for (c, &v) in px.iter().enumerate() {
            data[c * plane + i] = f(c, v);
        }
    }
    data
}

/// Errors unless the session has exactly one input and at least one output.
pub(crate) fn check_single_input(session: &Session, path: &Path) -> Result<()> {
    if session.inputs().len() != 1 || session.outputs().is_empty() {
        return Err(Error::Inference(format!(
            "{}: expected 1 input and at least 1 output, found {} and {}",
            path.display(),
            session.inputs().len(),
            session.outputs().len()
        )));
    }
    Ok(())
}

/// Builds a DirectML session for the model at `path`. Fails if the DirectML execution provider
/// cannot be registered (e.g. no DirectX 12 device).
///
/// The model is loaded with its declared intermediate and output shapes removed (see
/// [`strip_declared_shapes`]): DirectML trusts them, and both antelopev2 models declare shapes
/// that only hold for one input size (SCRFD-10G: 640x640; glintr100: batch 1). With them,
/// DirectML fails on any other size at `Reshape_223` / `BatchNormalization_254`.
///
/// The device is DXGI adapter 0 (the primary adapter; ONNX Runtime's own default). Without an
/// explicit id, `ort` selects through DirectML device options, which on a Ryzen 9900X + RX 9070 XT
/// picked the integrated GPU whatever the performance preference: ~7x slower than adapter 0 and
/// ~2x slower than the CPU.
#[cfg(windows)]
pub(crate) fn directml_session(path: &Path, intra_threads: usize) -> Result<Session> {
    use ort::ep::{self, ExecutionProvider};
    if !ep::DirectML::is_available().map_err(ie)? {
        return Err(Error::Inference(
            "DirectML is not available in this ONNX Runtime build".into(),
        ));
    }
    let bytes = std::fs::read(path)?;
    let model = strip_declared_shapes(&bytes).ok_or_else(|| {
        Error::Inference(format!("{}: not a readable ONNX model", path.display()))
    })?;
    drop(bytes);
    base_builder(intra_threads)?
        // DirectML requirements: no memory pattern, sequential execution.
        .with_memory_pattern(false)
        .map_err(ie)?
        .with_parallel_execution(false)
        .map_err(ie)?
        .with_execution_providers([ep::DirectML::default()
            .with_device_id(0)
            .build()
            .error_on_failure()])
        .map_err(ie)?
        .commit_from_memory(&model)
        .map_err(|e| Error::Inference(format!("{}: {e}", path.display())))
}

#[cfg(not(windows))]
pub(crate) fn directml_session(_path: &Path, _intra_threads: usize) -> Result<Session> {
    Err(Error::Inference(
        "DirectML is only available on Windows".into(),
    ))
}

// ------------------------------------------------------------ ONNX shape stripping
//
// A minimal protobuf rewriter: fields are copied through byte for byte except the few that are
// dropped or rewritten. ONNX field numbers (onnx.proto3):
//   ModelProto.graph = 7
//   GraphProto.output = 12, GraphProto.value_info = 13
//   ValueInfoProto.type = 2;  TypeProto.tensor_type = 1;  TypeProto.Tensor.shape = 2

const MODEL_GRAPH: u64 = 7;
const GRAPH_OUTPUT: u64 = 12;
const GRAPH_VALUE_INFO: u64 = 13;
const VALUE_INFO_TYPE: u64 = 2;
const TYPE_TENSOR: u64 = 1;
const TENSOR_SHAPE: u64 = 2;

/// Returns a copy of an ONNX model without `graph.value_info` and without the shapes of the
/// graph outputs, so ONNX Runtime infers them from the actual input. `None` if the bytes do
/// not parse as protobuf.
pub fn strip_declared_shapes(model: &[u8]) -> Option<Vec<u8>> {
    rewrite(model, &|field, payload| match field {
        MODEL_GRAPH => Some(Edit::Replace(rewrite(
            payload,
            &|field, payload| match field {
                GRAPH_VALUE_INFO => Some(Edit::Drop),
                GRAPH_OUTPUT => Some(Edit::Replace(strip_value_info_shape(payload)?)),
                _ => Some(Edit::Keep),
            },
        )?)),
        _ => Some(Edit::Keep),
    })
}

fn strip_value_info_shape(value_info: &[u8]) -> Option<Vec<u8>> {
    rewrite(value_info, &|field, payload| match field {
        VALUE_INFO_TYPE => Some(Edit::Replace(rewrite(
            payload,
            &|field, payload| match field {
                TYPE_TENSOR => Some(Edit::Replace(rewrite(payload, &|field, _| {
                    Some(if field == TENSOR_SHAPE {
                        Edit::Drop
                    } else {
                        Edit::Keep
                    })
                })?)),
                _ => Some(Edit::Keep),
            },
        )?)),
        _ => Some(Edit::Keep),
    })
}

enum Edit {
    Keep,
    Drop,
    Replace(Vec<u8>),
}

fn read_varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*i)?;
        *i += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(v);
        }
    }
    None
}

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Copies `msg`, asking `edit` what to do with each length-delimited field `(number, payload)`.
/// Fields of other wire types are always kept.
fn rewrite(msg: &[u8], edit: &dyn Fn(u64, &[u8]) -> Option<Edit>) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(msg.len());
    let mut i = 0;
    while i < msg.len() {
        let start = i;
        let key = read_varint(msg, &mut i)?;
        let (field, wire) = (key >> 3, key & 7);
        match wire {
            0 => {
                read_varint(msg, &mut i)?;
            }
            1 => i += 8,
            5 => i += 4,
            2 => {
                let len = usize::try_from(read_varint(msg, &mut i)?).ok()?;
                let end = i.checked_add(len).filter(|&e| e <= msg.len())?;
                let payload = &msg[i..end];
                i = end;
                match edit(field, payload)? {
                    Edit::Keep => {}
                    Edit::Drop => continue,
                    Edit::Replace(new) => {
                        write_varint(&mut out, key);
                        write_varint(&mut out, new.len() as u64);
                        out.extend_from_slice(&new);
                        continue;
                    }
                }
            }
            _ => return None,
        }
        if i > msg.len() {
            return None;
        }
        out.extend_from_slice(&msg[start..i]);
    }
    Some(out)
}
