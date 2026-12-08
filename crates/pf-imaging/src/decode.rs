//! File-type check and decoding to an upright RGB8 image.

use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, ImageReader, Limits, RgbImage};
use pf_core::config::MAX_DECODE_PIXELS;
use pf_core::{Error, Result};

use crate::heic::{self, HeicMeta};
use crate::orient;
use crate::sniff::sniff_heic;

/// Largest per-pixel footprint a decoder may need (16-bit RGBA).
const MAX_BYTES_PER_PIXEL: u64 = 8;

/// Photo file extensions, compared without regard to case.
const EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "heic", "heif", "hif"];

/// Capture times before this (1980-01-01T00:00:00 as Unix seconds) are camera defaults, not
/// real dates.
const EARLIEST_CAPTURE: i64 = 315_532_800;

/// A decoded photo: upright RGB8 pixels, plus the HEIC metadata when the content was HEIC.
#[derive(Debug, Clone)]
pub struct Photo {
    pub image: RgbImage,
    /// `Some` exactly when the file's content is HEIC/HEIF (whatever its extension).
    pub heic: Option<HeicMeta>,
    /// EXIF DateTimeOriginal as written (no time zone), in seconds as if it were UTC. `None`
    /// when the tag is missing or unparsable, or the date is before 1980.
    pub taken_at: Option<i64>,
}

/// True when the extension is `jpg`, `jpeg`, `png`, `heic`, `heif` or `hif`, in any case.
/// The content, not the extension, decides how a file is decoded.
pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Reads and decodes a photo file (JPEG, PNG or HEIC). Images over [`MAX_DECODE_PIXELS`] are
/// rejected. Error messages start with the path.
pub fn load_photo(path: &Path) -> Result<Photo> {
    let bytes =
        std::fs::read(path).map_err(|e| Error::Image(format!("{}: {e}", path.display())))?;
    decode_photo(&bytes, MAX_DECODE_PIXELS).map_err(|e| match e {
        Error::Image(msg) => Error::Image(format!("{}: {msg}", path.display())),
        other => other,
    })
}

/// Reads and decodes a photo file (JPEG, PNG or HEIC) to upright RGB8. See [`load_photo`].
pub fn load_oriented(path: &Path) -> Result<RgbImage> {
    load_photo(path).map(|p| p.image)
}

/// Decodes an in-memory photo to upright RGB8. HEIC content (found by [`sniff_heic`]) goes
/// through libheif and carries [`HeicMeta`]; anything else is decoded as JPEG or PNG.
/// Images with more than `max_pixels` pixels are rejected before the pixel data is decoded.
pub fn decode_photo(bytes: &[u8], max_pixels: u64) -> Result<Photo> {
    if bytes.is_empty() {
        return Err(Error::Image("empty file".into()));
    }
    if sniff_heic(bytes) {
        let (image, meta) = heic::decode(bytes, max_pixels)?;
        let taken_at = meta
            .exif
            .as_ref()
            .and_then(|tiff| exif::Reader::new().read_raw(tiff.clone()).ok())
            .and_then(|exif| capture_time(&exif));
        return Ok(Photo {
            image,
            heic: Some(meta),
            taken_at,
        });
    }
    let image = decode_raster(bytes, max_pixels)?;
    let taken_at = exif::Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .ok()
        .and_then(|exif| capture_time(&exif));
    Ok(Photo {
        image,
        heic: None,
        taken_at,
    })
}

/// DateTimeOriginal as Unix seconds, reading the wall-clock time as UTC. `None` when the tag is
/// missing, is not a valid date and time, or is before 1980.
fn capture_time(exif: &exif::Exif) -> Option<i64> {
    let field = exif.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)?;
    let exif::Value::Ascii(ref parts) = field.value else {
        return None;
    };
    let t = exif::DateTime::from_ascii(parts.first()?).ok()?;
    let (month, day) = (u32::from(t.month), u32::from(t.day));
    let year = i64::from(t.year);
    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || t.hour > 23
        || t.minute > 59
        || t.second > 59
    {
        return None;
    }
    let secs = days_from_civil(year, month, day) * 86_400
        + i64::from(t.hour) * 3_600
        + i64::from(t.minute) * 60
        + i64::from(t.second);
    (secs >= EARLIEST_CAPTURE).then_some(secs)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to the given proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Decodes an in-memory JPEG or PNG, applies its EXIF orientation, and returns RGB8.
/// Images with more than `max_pixels` pixels are rejected before the pixel data is decoded.
///
/// HEIC is refused, so bytes from a guest (selfies) never reach libheif.
pub fn decode_oriented(bytes: &[u8], max_pixels: u64) -> Result<RgbImage> {
    if bytes.is_empty() {
        return Err(Error::Image("empty file".into()));
    }
    if sniff_heic(bytes) {
        return Err(Error::Image("HEIC is not accepted here".into()));
    }
    decode_raster(bytes, max_pixels)
}

/// The JPEG/PNG path shared by [`decode_photo`] and [`decode_oriented`]. `bytes` is non-empty.
fn decode_raster(bytes: &[u8], max_pixels: u64) -> Result<RgbImage> {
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

/// Whether the `image` crate's JPEG decoder (zune-jpeg) reads this JPEG's colours correctly.
///
/// False for a sequential (SOF0/SOF1) frame split into more than one scan: zune-jpeg decodes
/// only part of the first scan of such a file and none of the others, so the colours come out
/// wrong (a red face turns green). [`encode_derivative`](crate::encode_derivative) wrote
/// thumbnails, previews and phone covers that way before it switched to progressive; a cached
/// derivative for which this is false must be made again before its pixels are used. Also
/// false for anything that is not a complete JPEG (no frame, no scan, or no end-of-image
/// marker). Reads the marker structure only; nothing is decoded.
pub fn decodes_correctly(jpeg: &[u8]) -> bool {
    if !jpeg.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let mut sequential = None;
    let mut scans = 0u32;
    let mut i = 2; // past SOI
    loop {
        // Each segment starts with one or more 0xFF fill bytes, then the marker code.
        if jpeg.get(i) != Some(&0xFF) {
            return false;
        }
        while jpeg.get(i) == Some(&0xFF) {
            i += 1;
        }
        let Some(&marker) = jpeg.get(i) else {
            return false;
        };
        i += 1;
        match marker {
            0xD9 => break,
            0x01 | 0xD0..=0xD7 => continue, // standalone markers, no length
            _ => {}
        }
        let Some(len) = jpeg
            .get(i..i + 2)
            .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
            .filter(|&len| len >= 2 && i + len <= jpeg.len())
        else {
            return false;
        };
        i += len;
        match marker {
            0xC0 | 0xC1 => sequential = Some(true),
            0xC2 | 0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => sequential = Some(false),
            0xDA => {
                scans += 1;
                // Skip the entropy-coded data: a 0xFF in it is followed by 0x00 (a stuffed
                // byte) or is a restart marker; any other 0xFF starts the next marker.
                loop {
                    let Some(at) = jpeg
                        .get(i..)
                        .and_then(|d| d.iter().position(|&b| b == 0xFF))
                    else {
                        return false;
                    };
                    i += at;
                    match jpeg.get(i + 1) {
                        None => return false,
                        Some(0x00 | 0xD0..=0xD7) => i += 2,
                        Some(_) => break,
                    }
                }
            }
            _ => {}
        }
    }
    match sequential {
        Some(true) => scans == 1,
        Some(false) => scans >= 1,
        None => false,
    }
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
