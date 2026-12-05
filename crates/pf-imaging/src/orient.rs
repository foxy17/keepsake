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

/// Turns a stored image upright according to `orientation`.
pub(crate) fn apply(img: RgbImage, orientation: Orientation) -> RgbImage {
    if orientation == Orientation::NoTransforms {
        return img;
    }
    let mut dynamic = DynamicImage::ImageRgb8(img);
    dynamic.apply_orientation(orientation);
    dynamic.into_rgb8()
}
