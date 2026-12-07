//! Test helpers shared by every crate's tests.

use std::path::{Path, PathBuf};

/// Writes a `w`x`h` PNG whose left two-thirds are `left` and right third is `right`
/// (the regions `FakeAnalyzer` reports as faces). Panics on failure.
pub fn write_color_png(path: impl AsRef<Path>, w: u32, h: u32, left: [u8; 3], right: [u8; 3]) {
    let split = w * 2 / 3;
    let img = image::RgbImage::from_fn(w, h, |x, _| {
        image::Rgb(if x < split { left } else { right })
    });
    let path = path.as_ref();
    img.save_with_format(path, image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("write_color_png({}): {e}", path.display()));
}

/// Like [`write_color_png`], and a face given a signal carries the `FakeAnalyzer` marker: the
/// bottom-left pixel of its region is `fake::SIGNAL_MARKER` and the one to its right holds
/// `[blur, eyes, smile]`. Panics on failure.
#[allow(clippy::too_many_arguments)]
pub fn write_signal_png(
    path: impl AsRef<Path>,
    w: u32,
    h: u32,
    left: [u8; 3],
    right: [u8; 3],
    left_sig: Option<[u8; 3]>,
    right_sig: Option<[u8; 3]>,
) {
    let split = w * 2 / 3;
    let mut img = image::RgbImage::from_fn(w, h, |x, _| {
        image::Rgb(if x < split { left } else { right })
    });
    for (x, sig) in [(0, left_sig), (split, right_sig)] {
        if let Some(sig) = sig {
            img.put_pixel(x, h - 1, image::Rgb(crate::fake::SIGNAL_MARKER));
            img.put_pixel(x + 1, h - 1, image::Rgb(sig));
        }
    }
    let path = path.as_ref();
    img.save_with_format(path, image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("write_signal_png({}): {e}", path.display()));
}

/// `$PF_ASSETS_DIR`, or `<workspace root>/assets`.
pub fn assets_dir() -> PathBuf {
    match std::env::var_os("PF_ASSETS_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("pf-core lives at <root>/crates/pf-core")
            .join("assets"),
    }
}
