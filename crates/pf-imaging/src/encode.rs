//! JPEG encoding and the thumbnail/preview derivatives.

use image::codecs::jpeg::JpegEncoder;
use image::{ImageEncoder, RgbImage};
use pf_core::config::{
    FULL_JPEG_QUALITY, PREVIEW_LONG_EDGE, PREVIEW_QUALITY, THUMB_LONG_EDGE, THUMB_QUALITY,
};
use pf_core::{Error, Result};

use crate::heic::{HeicMeta, MAX_EXIF_BYTES};
use crate::resize::resize_long_edge;

/// The largest ICC profile a JPEG can carry: 255 APP2 chunks of 65,519 bytes.
const MAX_ICC_BYTES: usize = 255 * 65_519;

/// JPEG bytes (baseline, no EXIF) for the grid thumbnail and the full-screen preview.
#[derive(Debug, Clone)]
pub struct Derivatives {
    pub thumb: Vec<u8>,
    pub preview: Vec<u8>,
}

/// Encodes `img` as a JPEG at `quality` (clamped to 1..=100). No metadata is written.
pub fn encode_jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
        .encode_image(img)
        .map_err(|e| Error::Image(format!("cannot encode JPEG: {e}")))?;
    Ok(out)
}

/// JPEG for a thumbnail, preview or phone cover. No metadata is written.
pub fn encode_derivative(img: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    encode_jpeg(img, quality)
}

/// The full-size JPEG copy of a HEIC: quality [`FULL_JPEG_QUALITY`], with the HEIC's EXIF
/// (Orientation already 1) and ICC profile embedded. `img` must already be upright.
/// Metadata the JPEG cannot hold (EXIF over one segment, an ICC profile over 255 segments) is
/// left out rather than failing the copy.
pub fn encode_full_jpeg(img: &RgbImage, meta: &HeicMeta) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, FULL_JPEG_QUALITY);
    if let Some(exif) = meta.exif.as_ref().filter(|e| e.len() <= MAX_EXIF_BYTES) {
        let _ = enc.set_exif_metadata(exif.clone());
    }
    if let Some(icc) = meta.icc.as_ref().filter(|i| i.len() <= MAX_ICC_BYTES) {
        let _ = enc.set_icc_profile(icc.clone());
    }
    enc.encode_image(img)
        .map_err(|e| Error::Image(format!("cannot encode JPEG: {e}")))?;
    Ok(out)
}

/// Thumbnail (400 px long edge, q80) and preview (1920 px long edge, q85) of an upright image.
pub fn make_derivatives(img: &RgbImage) -> Result<Derivatives> {
    let preview = resize_long_edge(img, PREVIEW_LONG_EDGE);
    // The thumbnail is cut from the preview: same result at a fraction of the cost.
    let thumb = resize_long_edge(&preview, THUMB_LONG_EDGE);
    Ok(Derivatives {
        thumb: encode_derivative(&thumb, THUMB_QUALITY)?,
        preview: encode_derivative(&preview, PREVIEW_QUALITY)?,
    })
}
