//! JPEG encoding and the thumbnail/preview derivatives.

use image::codecs::jpeg::JpegEncoder;
use image::{ImageEncoder, RgbImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use pf_core::config::{
    FULL_JPEG_QUALITY, PREVIEW_LONG_EDGE, PREVIEW_QUALITY, THUMB_LONG_EDGE, THUMB_QUALITY,
};
use pf_core::{Error, Result};

use crate::heic::{HeicMeta, MAX_EXIF_BYTES};
use crate::resize::resize_long_edge;

/// The largest ICC profile a JPEG can carry: 255 APP2 chunks of 65,519 bytes.
const MAX_ICC_BYTES: usize = 255 * 65_519;

/// JPEG bytes (4:2:0, no EXIF; see [`encode_derivative`]) for the grid thumbnail and the
/// full-screen preview.
#[derive(Debug, Clone)]
pub struct Derivatives {
    pub thumb: Vec<u8>,
    pub preview: Vec<u8>,
}

/// Encodes `img` as a JPEG at `quality` (clamped to 1..=100): baseline, full-resolution colour
/// (4:4:4), standard Huffman tables. No metadata is written. Thumbnails, previews and the phone
/// cover use [`encode_derivative`] instead.
pub fn encode_jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100))
        .encode_image(img)
        .map_err(|e| Error::Image(format!("cannot encode JPEG: {e}")))?;
    Ok(out)
}

/// JPEG for a thumbnail, preview or phone cover. No metadata is written.
///
/// Same quantisation tables as [`encode_jpeg`] at the same `quality` (clamped to 1..=100), but
/// with 4:2:0 chroma subsampling and Huffman tables optimised for the image, which makes the
/// file about 30% smaller. An image wider or taller than 65,535 px is an error.
///
/// Progressive with two scans per component (DC, then all 63 AC coefficients), not baseline.
/// With optimised tables `jpeg-encoder` writes one scan per component; as a baseline frame that
/// is valid JPEG, but zune-jpeg (the `image` crate's decoder) decodes only part of the first
/// scan and none of the chroma scans, so our own decodes of a preview came back green. As a
/// progressive frame every decoder reads it, and two scans cost about the same bytes as one
/// (more scans make the file larger).
pub fn encode_derivative(img: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let cannot = |e: &dyn std::fmt::Display| Error::Image(format!("cannot encode JPEG: {e}"));
    let (width, height) = img.dimensions();
    let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(cannot(&format_args!("{width}x{height} is over 65535 px")));
    };
    let mut out = Vec::new();
    let mut enc = Encoder::new(&mut out, quality.clamp(1, 100));
    enc.set_sampling_factor(SamplingFactor::F_2_2);
    enc.set_optimized_huffman_tables(true);
    enc.set_progressive_scans(2);
    enc.encode(img.as_raw(), w, h, ColorType::Rgb)
        .map_err(|e| cannot(&e))?;
    Ok(out)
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
