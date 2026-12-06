//! EXIF orientation (tag 0x0112) lookup and application.

use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, RgbImage};

/// The EXIF orientation of a JPEG/PNG container, or `NoTransforms` when absent or invalid.
pub(crate) fn read(bytes: &[u8]) -> Orientation {
    exif::Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .ok()
        .and_then(|exif| {
            exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                .and_then(|f| f.value.get_uint(0))
        })
        .and_then(|v| u8::try_from(v).ok())
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms)
}

/// EXIF tag number of Orientation.
const ORIENTATION_TAG: u16 = 0x0112;
/// TIFF field type SHORT (u16).
const TYPE_SHORT: u16 = 3;

/// Sets Orientation to 1 in a bare TIFF/EXIF block (`II*\0` or `MM\0*`, no `Exif\0\0`), in place.
///
/// Used for a HEIC's EXIF once libheif has already turned the pixels upright, so viewers do not
/// rotate the copy a second time. IFD0 and IFD1 (the thumbnail) are patched. Returns true when a
/// tag was changed; anything malformed is left exactly as it was.
pub fn reset_exif_orientation(tiff: &mut [u8]) -> bool {
    let big_endian = match tiff.get(..4) {
        Some(b"MM\0\x2a") => true,
        Some(b"II\x2a\0") => false,
        _ => return false,
    };
    let rd16 = |t: &[u8], at: usize| -> Option<u16> {
        let b: [u8; 2] = t.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big_endian {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let rd32 = |t: &[u8], at: usize| -> Option<usize> {
        let b: [u8; 4] = t.get(at..at.checked_add(4)?)?.try_into().ok()?;
        let v = if big_endian {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        };
        usize::try_from(v).ok()
    };
    let one = if big_endian { [0, 1] } else { [1, 0] };

    let mut changed = false;
    let mut ifd = rd32(tiff, 4);
    for _ in 0..2 {
        let Some(start) = ifd.filter(|&o| o >= 8) else {
            break;
        };
        let Some(count) = rd16(tiff, start) else {
            break;
        };
        let entries = start + 2;
        for i in 0..usize::from(count) {
            let entry = entries + i * 12;
            let (Some(tag), Some(typ), Some(n)) = (
                rd16(tiff, entry),
                rd16(tiff, entry + 2),
                rd32(tiff, entry + 4),
            ) else {
                return changed;
            };
            if tag == ORIENTATION_TAG && typ == TYPE_SHORT && n == 1 {
                let Some(value) = tiff.get_mut(entry + 8..entry + 10) else {
                    return changed;
                };
                if value != one {
                    value.copy_from_slice(&one);
                    changed = true;
                }
            }
        }
        ifd = rd32(tiff, entries + usize::from(count) * 12);
    }
    changed
}

/// Turns a stored image upright according to `orientation`.
pub(crate) fn apply(img: RgbImage, orientation: Orientation) -> RgbImage {
    if orientation == Orientation::NoTransforms {
        return img;
    }
    let mut dynamic = DynamicImage::ImageRgb8(img);
    dynamic.apply_orientation(orientation);
    dynamic.into_rgb8()
}
