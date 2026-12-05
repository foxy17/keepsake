//! File-type check and decoding to an upright RGB8 image.

use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, ImageReader, Limits, RgbImage};
use pf_core::config::MAX_DECODE_PIXELS;
use pf_core::{Error, Result};

use crate::orient;

/// Largest per-pixel footprint a decoder may need (16-bit RGBA).
const MAX_BYTES_PER_PIXEL: u64 = 8;

/// True when the extension is `jpg`, `jpeg` or `png`, in any case.
pub fn is_supported(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("jpg")
            || e.eq_ignore_ascii_case("jpeg")
            || e.eq_ignore_ascii_case("png")
    })
}

/// Reads and decodes a photo file, applies its EXIF orientation, and returns RGB8.
/// Images over [`MAX_DECODE_PIXELS`] are rejected.
pub fn load_oriented(path: &Path) -> Result<RgbImage> {
    let bytes =
        std::fs::read(path).map_err(|e| Error::Image(format!("{}: {e}", path.display())))?;
    decode_oriented(&bytes, MAX_DECODE_PIXELS).map_err(|e| match e {
        Error::Image(msg) => Error::Image(format!("{}: {msg}", path.display())),
        other => other,
    })
}

/// Decodes an in-memory JPEG or PNG, applies its EXIF orientation, and returns RGB8.
/// Images with more than `max_pixels` pixels are rejected before the pixel data is decoded.
pub fn decode_oriented(bytes: &[u8], max_pixels: u64) -> Result<RgbImage> {
    if bytes.is_empty() {
        return Err(Error::Image("empty file".into()));
    }

    let format = image::guess_format(bytes)
        .map_err(|_| Error::Image("unsupported or unrecognised image format".into()))?;
    if format == ImageFormat::Jpeg && !jpeg_is_complete(bytes) {
        return Err(Error::Image(
            "truncated JPEG (no end-of-image marker)".into(),
        ));
    }

    let (w, h) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|e| Error::Image(format!("cannot read image header: {e}")))?;
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 {
        return Err(Error::Image(format!("image has no pixels ({w}x{h})")));
    }
    if pixels > max_pixels {
        return Err(Error::Image(format!(
            "image is {w}x{h} ({pixels} pixels), over the {max_pixels} pixel limit"
        )));
    }

    let mut limits = Limits::default();
    limits.max_alloc = Some(max_pixels.saturating_mul(MAX_BYTES_PER_PIXEL));
    let mut r = ImageReader::with_format(Cursor::new(bytes), format);
    r.limits(limits);
    let img = r
        .decode()
        .map_err(|e| Error::Image(format!("cannot decode image: {e}")))?
        .into_rgb8();

    Ok(orient::apply(img, orient::read(bytes)))
}

/// The JPEG decoder is lenient and returns grey-filled pixels for a cut-off file, so
/// completeness is checked here: walk the marker segments to the first top-level SOS
/// (skipping APPn payloads, which may embed a whole thumbnail JPEG), then require an EOI
/// marker (`FF D9`) somewhere after it. Entropy-coded data never contains `FF D9`.
fn jpeg_is_complete(bytes: &[u8]) -> bool {
    let mut i = 2; // past SOI
    loop {
        // Each segment starts with one or more 0xFF fill bytes, then the marker code.
        if bytes.get(i) != Some(&0xFF) {
            return false;
        }
        while bytes.get(i) == Some(&0xFF) {
            i += 1;
        }
        let Some(&marker) = bytes.get(i) else {
            return false;
        };
        i += 1;
        match marker {
            0xD9 => return true,            // EOI before any scan: nothing to be truncated
            0x01 | 0xD0..=0xD7 => continue, // standalone markers, no length
            _ => {}
        }
        let Some(len) = bytes
            .get(i..i + 2)
            .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
        else {
            return false;
        };
        if marker == 0xDA {
            let scan = bytes.get(i + len..).unwrap_or(&[]);
            return scan.windows(2).any(|w| w == [0xFF, 0xD9]);
        }
        i += len;
    }
}
