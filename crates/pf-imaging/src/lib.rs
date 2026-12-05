//! Image decoding, EXIF orientation, resizing and JPEG derivatives.
//!
//! Every failure is reported as [`pf_core::Error::Image`]; nothing here panics on bad input.

mod decode;
mod encode;
mod orient;
mod resize;

pub use decode::{decode_oriented, is_supported, load_oriented};
pub use encode::{Derivatives, encode_jpeg, make_derivatives};
pub use image::RgbImage;
pub use resize::resize_long_edge;
