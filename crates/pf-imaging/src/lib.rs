//! Image decoding (JPEG, PNG and, with the `heic` feature, HEIC/HEIF), EXIF orientation,
//! resizing, JPEG derivatives and the full-size JPEG copy of a HEIC. [`decode_photo`] also reads
//! the capture time (EXIF DateTimeOriginal) for the analysis stage.
//!
//! HEIC is detected by content ([`sniff_heic`]), never by extension. [`decode_oriented`], used
//! for guest selfies, refuses HEIC so libheif only ever parses the owner's files.
//!
//! Every failure is reported as [`pf_core::Error::Image`]; nothing here panics on bad input.

mod decode;
mod encode;
mod heic;
mod orient;
mod resize;
mod sniff;

pub use decode::{
    Photo, decode_oriented, decode_photo, decodes_correctly, is_supported, load_oriented,
    load_photo,
};
pub use encode::{Derivatives, encode_derivative, encode_full_jpeg, encode_jpeg, make_derivatives};
pub use heic::{HEIC_UNAVAILABLE, HeicMeta, heic_available, heic_compiled, heic_info};
pub use image::RgbImage;
pub use orient::reset_exif_orientation;
pub use resize::resize_long_edge;
pub use sniff::sniff_heic;
