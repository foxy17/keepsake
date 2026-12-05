use std::io::Cursor;
use std::path::Path;

use image::{ImageBuffer, ImageFormat, Rgb, RgbImage, Rgba};
use pf_core::Error;
use pf_imaging::{
    decode_oriented, encode_jpeg, is_supported, load_oriented, make_derivatives, resize_long_edge,
};

const RED: [u8; 3] = [230, 20, 20];
const BLUE: [u8; 3] = [20, 20, 230];

/// 40x20, left half red, right half blue.
fn source() -> RgbImage {
    RgbImage::from_fn(40, 20, |x, _| Rgb(if x < 20 { RED } else { BLUE }))
}

fn plain_jpeg() -> Vec<u8> {
    encode_jpeg(&source(), 95).expect("encode source")
}

/// The source JPEG with an EXIF APP1 segment carrying `orientation` inserted after SOI.
fn exif_jpeg(orientation: u8) -> Vec<u8> {
    let jpeg = plain_jpeg();
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    #[rustfmt::skip]
    let app1: [u8; 36] = [
        0xFF, 0xE1, 0x00, 0x22,
        0x45, 0x78, 0x69, 0x66, 0x00, 0x00,
        0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00,
        0x01, 0x00,
        0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, orientation, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00,
    ];
    let mut out = Vec::with_capacity(jpeg.len() + app1.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn write_tmp(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn load_with_orientation(orientation: u8) -> RgbImage {
    let dir = tempfile::tempdir().unwrap();
    let path = write_tmp(dir.path(), "o.jpg", &exif_jpeg(orientation));
    load_oriented(&path).expect("load_oriented")
}

fn reddish(img: &RgbImage, x: u32, y: u32) -> bool {
    let Rgb([r, _, b]) = *img.get_pixel(x, y);
    r > 150 && b < 100
}

fn bluish(img: &RgbImage, x: u32, y: u32) -> bool {
    let Rgb([r, _, b]) = *img.get_pixel(x, y);
    b > 150 && r < 100
}

fn png_bytes<P, C>(img: &ImageBuffer<P, C>) -> Vec<u8>
where
    P: image::Pixel + image::PixelWithColorType,
    [P::Subpixel]: image::EncodableLayout,
    C: std::ops::Deref<Target = [P::Subpixel]>,
{
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn assert_image_err<T>(r: pf_core::Result<T>) {
    match r {
        Err(Error::Image(msg)) => assert!(!msg.is_empty()),
        Err(other) => panic!("expected Error::Image, got {other:?}"),
        Ok(_) => panic!("expected Err(Error::Image(_)), got Ok"),
    }
}

#[test]
fn orientation_1_unchanged() {
    let img = load_with_orientation(1);
    assert_eq!(img.dimensions(), (40, 20));
    assert!(reddish(&img, 2, 10));
    assert!(bluish(&img, 37, 10));
}

#[test]
fn no_exif_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_tmp(dir.path(), "plain.jpg", &plain_jpeg());
    let img = load_oriented(&path).unwrap();
    assert_eq!(img.dimensions(), (40, 20));
    assert!(reddish(&img, 2, 10));
    assert!(bluish(&img, 37, 10));
}

#[test]
fn orientation_3_rotates_180() {
    let img = load_with_orientation(3);
    assert_eq!(img.dimensions(), (40, 20));
    assert!(bluish(&img, 2, 10));
    assert!(reddish(&img, 37, 10));
}

#[test]
fn orientation_6_rotates_90_cw() {
    let img = load_with_orientation(6);
    assert_eq!(img.dimensions(), (20, 40));
    assert!(reddish(&img, 10, 2));
    assert!(bluish(&img, 10, 37));
}

#[test]
fn orientation_8_rotates_90_ccw() {
    let img = load_with_orientation(8);
    assert_eq!(img.dimensions(), (20, 40));
    assert!(bluish(&img, 10, 2));
    assert!(reddish(&img, 10, 37));
}

#[test]
fn mirrored_orientations_2_4_5_7() {
    let two = load_with_orientation(2);
    assert_eq!(two.dimensions(), (40, 20));
    assert!(bluish(&two, 2, 10));
    assert!(reddish(&two, 37, 10));

    let four = load_with_orientation(4);
    assert_eq!(four.dimensions(), (40, 20));
    assert!(reddish(&four, 2, 10));
    assert!(bluish(&four, 37, 10));

    let five = load_with_orientation(5);
    assert_eq!(five.dimensions(), (20, 40));
    assert!(reddish(&five, 10, 2));
    assert!(bluish(&five, 10, 37));

    let seven = load_with_orientation(7);
    assert_eq!(seven.dimensions(), (20, 40));
    assert!(bluish(&seven, 10, 2));
    assert!(reddish(&seven, 10, 37));
}

#[test]
fn decode_oriented_matches_load_oriented() {
    for o in 1..=8u8 {
        let bytes = exif_jpeg(o);
        let dir = tempfile::tempdir().unwrap();
        let path = write_tmp(dir.path(), "o.jpeg", &bytes);
        let from_file = load_oriented(&path).unwrap();
        let from_mem = decode_oriented(&bytes, pf_core::config::MAX_SELFIE_PIXELS).unwrap();
        assert_eq!(from_file, from_mem, "orientation {o}");
    }
}

#[test]
fn truncated_jpeg_is_err() {
    let big = RgbImage::from_fn(256, 256, |x, y| Rgb([x as u8, y as u8, (x ^ y) as u8]));
    let jpeg = encode_jpeg(&big, 90).unwrap();
    let half = &jpeg[..jpeg.len() / 2];
    assert_image_err(decode_oriented(half, pf_core::config::MAX_SELFIE_PIXELS));

    let dir = tempfile::tempdir().unwrap();
    let path = write_tmp(dir.path(), "half.jpg", half);
    assert_image_err(load_oriented(&path));
}

#[test]
fn truncated_jpeg_with_complete_embedded_thumbnail_is_err() {
    // An APP1 segment whose payload holds a complete JPEG (as an EXIF thumbnail would);
    // its SOS and EOI markers must not mask the truncation of the main image.
    let small = encode_jpeg(&RgbImage::from_pixel(8, 8, Rgb([1, 2, 3])), 80).unwrap();
    let mut app1 = vec![0xFF, 0xE1];
    app1.extend_from_slice(&((small.len() + 2 + 6) as u16).to_be_bytes());
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&small);

    let big = RgbImage::from_fn(256, 256, |x, y| Rgb([x as u8, y as u8, (x ^ y) as u8]));
    let main = encode_jpeg(&big, 90).unwrap();
    let mut full = main[..2].to_vec();
    full.extend_from_slice(&app1);
    full.extend_from_slice(&main[2..]);
    assert!(decode_oriented(&full, 1_000_000).is_ok());
    assert_image_err(decode_oriented(&full[..full.len() * 3 / 4], 1_000_000));
}

#[test]
fn jpeg_with_trailing_data_after_eoi_is_ok() {
    let mut bytes = plain_jpeg();
    bytes.extend_from_slice(&[0u8; 64]);
    let img = decode_oriented(&bytes, 1_000_000).unwrap();
    assert_eq!(img.dimensions(), (40, 20));
}

#[test]
fn truncated_png_is_err() {
    let big = RgbImage::from_fn(256, 256, |x, y| Rgb([x as u8, y as u8, (x ^ y) as u8]));
    let png = png_bytes(&big);
    assert_image_err(decode_oriented(&png[..png.len() / 2], 1_000_000));
}

#[test]
fn zero_byte_file_is_err() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_tmp(dir.path(), "empty.jpg", &[]);
    assert_image_err(load_oriented(&path));
    assert_image_err(decode_oriented(&[], pf_core::config::MAX_SELFIE_PIXELS));
}

#[test]
fn missing_file_is_err() {
    let dir = tempfile::tempdir().unwrap();
    assert_image_err(load_oriented(&dir.path().join("nope.jpg")));
}

#[test]
fn wrong_extension_content_is_err() {
    let mut bytes = b"\0\0\0\x18ftypheic".to_vec();
    bytes.resize(4096, 0);
    let dir = tempfile::tempdir().unwrap();
    let path = write_tmp(dir.path(), "x.jpg", &bytes);
    assert_image_err(load_oriented(&path));
}

#[test]
fn garbage_bytes_are_err() {
    let bytes: Vec<u8> = (0..10_000u32).map(|i| (i * 7919 % 251) as u8).collect();
    assert_image_err(decode_oriented(&bytes, pf_core::config::MAX_SELFIE_PIXELS));
    // A valid SOI followed by garbage.
    let mut jpegish = vec![0xFF, 0xD8, 0xFF];
    jpegish.extend_from_slice(&bytes);
    assert_image_err(decode_oriented(
        &jpegish,
        pf_core::config::MAX_SELFIE_PIXELS,
    ));
}

#[test]
fn rgba_and_16bit_png_become_rgb8() {
    let rgba: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_fn(30, 10, |_, _| Rgba([200, 100, 50, 128]));
    let img = decode_oriented(&png_bytes(&rgba), 1_000_000).unwrap();
    assert_eq!(img.dimensions(), (30, 10));
    assert_eq!(*img.get_pixel(5, 5), Rgb([200, 100, 50]));

    let rgb16: ImageBuffer<Rgb<u16>, Vec<u16>> =
        ImageBuffer::from_fn(30, 10, |_, _| Rgb([65535, 0, 32896]));
    let dir = tempfile::tempdir().unwrap();
    let path = write_tmp(dir.path(), "deep.PNG", &png_bytes(&rgb16));
    let img = load_oriented(&path).unwrap();
    assert_eq!(img.dimensions(), (30, 10));
    assert_eq!(*img.get_pixel(5, 5), Rgb([255, 0, 128]));
}

#[test]
fn over_pixel_limit_is_err() {
    let img = RgbImage::from_pixel(200, 200, Rgb([1, 2, 3]));
    let png = png_bytes(&img);
    assert_image_err(decode_oriented(&png, 10_000));
    assert!(decode_oriented(&png, 40_000).is_ok());
}

#[test]
fn resize_never_upscales() {
    let img = RgbImage::from_pixel(300, 200, Rgb([9, 8, 7]));
    let out = resize_long_edge(&img, 400);
    assert_eq!(out.dimensions(), (300, 200));
    assert_eq!(out, img);
}

#[test]
fn resize_keeps_aspect() {
    let img = RgbImage::from_pixel(4000, 3000, Rgb([10, 200, 30]));
    let out = resize_long_edge(&img, 1920);
    assert_eq!(out.dimensions(), (1920, 1440));
    let p = out.get_pixel(960, 720);
    assert!(p.0[1] > 190 && p.0[0] < 20, "colour preserved: {p:?}");

    let portrait = RgbImage::from_pixel(3000, 4000, Rgb([0, 0, 0]));
    assert_eq!(resize_long_edge(&portrait, 400).dimensions(), (300, 400));

    let sliver = RgbImage::from_pixel(5000, 2, Rgb([0, 0, 0]));
    assert_eq!(resize_long_edge(&sliver, 400).dimensions(), (400, 1));
}

#[test]
fn derivatives_sizes() {
    let img = RgbImage::from_fn(4000, 3000, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, 90])
    });
    let d = make_derivatives(&img).unwrap();
    let thumb = image::load_from_memory_with_format(&d.thumb, ImageFormat::Jpeg).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (400, 300));
    let preview = image::load_from_memory_with_format(&d.preview, ImageFormat::Jpeg).unwrap();
    assert_eq!((preview.width(), preview.height()), (1920, 1440));
    // No EXIF: neither output carries an APP1 segment.
    for jpeg in [&d.thumb, &d.preview] {
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        assert!(!jpeg.windows(6).any(|w| w == b"Exif\0\0"));
    }
}

#[test]
fn derivatives_of_small_image_are_not_upscaled() {
    let img = RgbImage::from_pixel(300, 200, Rgb([50, 60, 70]));
    let d = make_derivatives(&img).unwrap();
    let thumb = image::load_from_memory(&d.thumb).unwrap();
    let preview = image::load_from_memory(&d.preview).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (300, 200));
    assert_eq!((preview.width(), preview.height()), (300, 200));
}

#[test]
fn encode_jpeg_round_trips() {
    let jpeg = encode_jpeg(&source(), 85).unwrap();
    let back = decode_oriented(&jpeg, 1_000_000).unwrap();
    assert_eq!(back.dimensions(), (40, 20));
    assert!(reddish(&back, 2, 10));
    assert!(bluish(&back, 37, 10));
}

#[test]
fn is_supported_cases() {
    for yes in ["a.JPG", "b.jpeg", "c.png", "dir/d.Jpeg", "e.PNG"] {
        assert!(is_supported(Path::new(yes)), "{yes}");
    }
    for no in ["d.heic", "e.cr2", "f.txt", "noext", ".jpg", "g.jpg.txt"] {
        assert!(!is_supported(Path::new(no)), "{no}");
    }
}

#[test]
fn real_sample_photos_decode() {
    let dir = pf_core::testing::assets_dir().join("samples");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipping: {} not found", dir.display());
        return;
    };
    let mut decoded = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_supported(&path) {
            continue;
        }
        let img = load_oriented(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(img.width() > 0 && img.height() > 0);
        make_derivatives(&img).unwrap();
        decoded += 1;
    }
    eprintln!("decoded {decoded} sample photos from {}", dir.display());
}
