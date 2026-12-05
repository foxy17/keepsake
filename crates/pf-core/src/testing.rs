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
