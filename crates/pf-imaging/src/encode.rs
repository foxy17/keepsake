//! JPEG encoding and the thumbnail/preview derivatives.

use image::RgbImage;
use image::codecs::jpeg::JpegEncoder;
use pf_core::config::{PREVIEW_LONG_EDGE, PREVIEW_QUALITY, THUMB_LONG_EDGE, THUMB_QUALITY};
use pf_core::{Error, Result};

use crate::resize::resize_long_edge;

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

/// Thumbnail (400 px long edge, q80) and preview (1920 px long edge, q85) of an upright image.
pub fn make_derivatives(img: &RgbImage) -> Result<Derivatives> {
    let preview = resize_long_edge(img, PREVIEW_LONG_EDGE);
    // The thumbnail is cut from the preview: same result at a fraction of the cost.
    let thumb = resize_long_edge(&preview, THUMB_LONG_EDGE);
    Ok(Derivatives {
        thumb: encode_jpeg(&thumb, THUMB_QUALITY)?,
        preview: encode_jpeg(&preview, PREVIEW_QUALITY)?,
    })
}
