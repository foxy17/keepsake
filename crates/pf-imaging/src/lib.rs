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

/// Temporary link check for the `heic` feature (Task 1 of the HEIC plan): calling into
/// libheif forces the linker and the test runner to find the library. Task 2 replaces it.
#[cfg(feature = "heic")]
pub fn heic_link_probe() -> [u8; 3] {
    libheif_rs::LibHeif::new().version()
}

#[cfg(all(test, feature = "heic"))]
mod heic_link_probe_tests {
    #[test]
    fn libheif_links_and_loads() {
        let v = super::heic_link_probe();
        println!("libheif {}.{}.{}", v[0], v[1], v[2]);
        assert_eq!(v[0], 1);
        assert!(v[1] >= 17, "libheif 1.17 or newer is required");
    }
}
