//! Lanczos3 downscaling to a target long edge.

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{RgbImage, imageops};

/// Downscales so the longer side is `long_edge`, keeping the aspect ratio (Lanczos3).
/// Never upscales: an image already within `long_edge` is returned as a clone.
pub fn resize_long_edge(img: &RgbImage, long_edge: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    let long = w.max(h);
    let long_edge = long_edge.max(1);
    if long <= long_edge || w == 0 || h == 0 {
        return img.clone();
    }
    let scale = |side: u32| -> u32 {
        let scaled =
            (u64::from(side) * u64::from(long_edge) + u64::from(long) / 2) / u64::from(long);
        (scaled as u32).clamp(1, long_edge)
    };
    let (dw, dh) = if w >= h {
        (long_edge, scale(h))
    } else {
        (scale(w), long_edge)
    };

    fast_resize(img, dw, dh)
        .unwrap_or_else(|| imageops::resize(img, dw, dh, imageops::FilterType::Lanczos3))
}

fn fast_resize(img: &RgbImage, dw: u32, dh: u32) -> Option<RgbImage> {
    let src = ImageRef::new(img.width(), img.height(), img.as_raw(), PixelType::U8x3).ok()?;
    let mut dst = Image::new(dw, dh, PixelType::U8x3);
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
    Resizer::new().resize(&src, &mut dst, &opts).ok()?;
    RgbImage::from_raw(dw, dh, dst.into_vec())
}
