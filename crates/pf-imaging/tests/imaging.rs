use std::io::Cursor;
use std::path::Path;

use image::{ImageBuffer, ImageFormat, Rgb, RgbImage, Rgba};
use pf_core::Error;
use pf_imaging::{
    HeicMeta, decode_oriented, decode_photo, decodes_correctly, encode_derivative,
    encode_full_jpeg, encode_jpeg, heic_compiled, is_supported, load_oriented, make_derivatives,
    reset_exif_orientation, resize_long_edge, sniff_heic,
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
    for yes in [
        "a.JPG",
        "b.jpeg",
        "c.png",
        "dir/d.Jpeg",
        "e.PNG",
        "d.heic",
        "e.HEIF",
        "f.hif",
    ] {
        assert!(is_supported(Path::new(yes)), "{yes}");
    }
    for no in ["e.cr2", "f.txt", "noext", ".jpg", "g.jpg.txt", "h.avif"] {
        assert!(!is_supported(Path::new(no)), "{no}");
    }
}

/// An `ftyp` box with `major` and `compatible` brands, followed by some padding.
fn ftyp(major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
    let size = 16 + 4 * compatible.len() as u32;
    let mut out = size.to_be_bytes().to_vec();
    out.extend_from_slice(b"ftyp");
    out.extend_from_slice(major);
    out.extend_from_slice(&[0, 0, 0, 0]);
    for b in compatible {
        out.extend_from_slice(*b);
    }
    out.extend_from_slice(&[0u8; 32]);
    out
}

#[test]
fn sniff_heic_brands() {
    for major in [
        b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"hevm", b"hevs",
    ] {
        assert!(sniff_heic(&ftyp(major, &[])), "{major:?}");
        assert!(sniff_heic(&ftyp(major, &[b"mif1", b"miaf"])), "{major:?}");
    }
    assert!(sniff_heic(&ftyp(b"mif1", &[b"heic"])));
    assert!(sniff_heic(&ftyp(b"msf1", &[b"hevc"])));
    assert!(sniff_heic(&ftyp(b"mif1", &[b"miaf"])));
    assert!(sniff_heic(&ftyp(b"mif1", &[])));
    assert!(sniff_heic(include_bytes!("fixtures/plain.heic")));
    assert!(sniff_heic(include_bytes!("fixtures/rotated.heic")));

    assert!(!sniff_heic(&ftyp(b"avif", &[b"mif1", b"miaf"])));
    assert!(!sniff_heic(&ftyp(b"avis", &[b"msf1"])));
    assert!(!sniff_heic(&ftyp(b"mif1", &[b"avif"])));
    assert!(!sniff_heic(&ftyp(b"mif1", &[b"miaf", b"avif", b"heic"])));
    assert!(!sniff_heic(&ftyp(b"isom", &[b"iso2", b"mp41"])));
    assert!(!sniff_heic(&ftyp(b"qt  ", &[b"qt  "])));
    assert!(!sniff_heic(&plain_jpeg()));
    assert!(!sniff_heic(&png_bytes(&source())));
    assert!(!sniff_heic(&ftyp(b"heic", &[])[..7]));
    assert!(!sniff_heic(&[]));

    // Box size below the 16-byte minimum, and box size past the end of the buffer.
    let mut small = ftyp(b"heic", &[]);
    small[..4].copy_from_slice(&12u32.to_be_bytes());
    assert!(!sniff_heic(&small));
    let mut big = ftyp(b"heic", &[]);
    let len = big.len() as u32;
    big[..4].copy_from_slice(&(len + 1).to_be_bytes());
    assert!(!sniff_heic(&big));
    big[..4].copy_from_slice(&len.to_be_bytes());
    assert!(sniff_heic(&big));
}

#[test]
fn selfie_decoder_rejects_heic() {
    let plain = include_bytes!("fixtures/plain.heic");
    assert_image_err(decode_oriented(plain, u64::MAX));
    assert_image_err(decode_oriented(
        include_bytes!("fixtures/rotated.heic"),
        u64::MAX,
    ));
    match decode_oriented(plain, u64::MAX) {
        Err(Error::Image(msg)) => assert!(msg.contains("HEIC"), "{msg}"),
        other => panic!("{other:?}"),
    }
}

/// A TIFF block (little- or big-endian) whose IFD0 holds ImageWidth and, optionally,
/// Orientation = `orientation`.
fn tiff(little: bool, orientation: Option<u16>) -> Vec<u8> {
    let u16b = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let u32b = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let mut out = if little {
        b"II".to_vec()
    } else {
        b"MM".to_vec()
    };
    out.extend_from_slice(&u16b(42));
    out.extend_from_slice(&u32b(8));
    let count = if orientation.is_some() { 2 } else { 1 };
    out.extend_from_slice(&u16b(count));
    // ImageWidth (0x0100), SHORT, 1, 64
    out.extend_from_slice(&u16b(0x0100));
    out.extend_from_slice(&u16b(3));
    out.extend_from_slice(&u32b(1));
    out.extend_from_slice(&u16b(64));
    out.extend_from_slice(&[0, 0]);
    if let Some(o) = orientation {
        out.extend_from_slice(&u16b(0x0112));
        out.extend_from_slice(&u16b(3));
        out.extend_from_slice(&u32b(1));
        out.extend_from_slice(&u16b(o));
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&u32b(0));
    out
}

fn exif_orientation(tiff: &[u8]) -> Option<u32> {
    let exif = exif::Reader::new().read_raw(tiff.to_vec()).ok()?;
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
        .value
        .get_uint(0)
}

#[test]
fn exif_orientation_patch() {
    for little in [true, false] {
        let mut t = tiff(little, Some(6));
        assert_eq!(exif_orientation(&t), Some(6));
        assert!(reset_exif_orientation(&mut t));
        assert_eq!(exif_orientation(&t), Some(1));
        assert_eq!(t, tiff(little, Some(1)));

        let mut none = tiff(little, None);
        assert!(!reset_exif_orientation(&mut none));
        assert_eq!(none, tiff(little, None));
    }
    let mut garbage: Vec<u8> = (0..200u32).map(|i| (i * 7919 % 251) as u8).collect();
    let before = garbage.clone();
    assert!(!reset_exif_orientation(&mut garbage));
    assert_eq!(garbage, before);
    // A header that claims an IFD past the end of the buffer.
    let mut short = b"MM\0\x2a\0\0\x10\0".to_vec();
    let before = short.clone();
    assert!(!reset_exif_orientation(&mut short));
    assert_eq!(short, before);
    assert!(!reset_exif_orientation(&mut []));
}

#[test]
fn full_jpeg_carries_exif_and_icc() {
    let icc = b"fake-icc-profile-bytes".to_vec();
    let meta = HeicMeta {
        exif: Some(tiff(false, Some(1))),
        icc: Some(icc.clone()),
    };
    let jpeg = encode_full_jpeg(&source(), &meta).unwrap();
    assert!(jpeg.windows(6).any(|w| w == b"Exif\0\0"));
    assert!(jpeg.windows(12).any(|w| w == b"ICC_PROFILE\0"));
    assert!(jpeg.windows(icc.len()).any(|w| w == icc.as_slice()));
    let exif = exif::Reader::new()
        .read_from_container(&mut Cursor::new(&jpeg))
        .unwrap();
    let o = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .unwrap();
    assert_eq!(o.value.get_uint(0), Some(1));
    let back = decode_oriented(&jpeg, 1_000_000).unwrap();
    assert_eq!(back.dimensions(), (40, 20));
    assert!(reddish(&back, 2, 10));
    assert!(bluish(&back, 37, 10));

    // No metadata: a plain JPEG with neither segment.
    let bare = encode_full_jpeg(&source(), &HeicMeta::default()).unwrap();
    assert!(!bare.windows(6).any(|w| w == b"Exif\0\0"));
    assert!(!bare.windows(12).any(|w| w == b"ICC_PROFILE\0"));

    // An EXIF block too big for one APP1 segment is dropped, not an error.
    let huge = HeicMeta {
        exif: Some(vec![0u8; 70_000]),
        icc: None,
    };
    let jpeg = encode_full_jpeg(&source(), &huge).unwrap();
    assert!(!jpeg.windows(6).any(|w| w == b"Exif\0\0"));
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
        if !heic_compiled() && std::fs::read(&path).is_ok_and(|b| sniff_heic(&b)) {
            eprintln!(
                "skipping {}: built without the heic feature",
                path.display()
            );
            continue;
        }
        let img = load_oriented(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(img.width() > 0 && img.height() > 0);
        make_derivatives(&img).unwrap();
        decoded += 1;
    }
    eprintln!("decoded {decoded} sample photos from {}", dir.display());
}

/// A deterministic `width` x `height` image that compresses like a photograph: smooth colour
/// gradients with pseudo-random brightness noise on top.
fn photo_like(width: u32, height: u32) -> RgbImage {
    let mut state: u32 = 0x2545_f491;
    RgbImage::from_fn(width, height, |x, y| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let noise = (state % 25) as i32 - 12;
        let base = [
            (x * 255 / width) as i32,
            (y * 255 / height) as i32,
            ((x + y) * 255 / (width + height)) as i32,
        ];
        Rgb(base.map(|c| (c + noise).clamp(0, 255) as u8))
    })
}

/// The marker segments of a JPEG up to its first SOS, as (marker, payload without the length).
fn jpeg_segments(jpeg: &[u8]) -> Vec<(u8, &[u8])> {
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "not a JPEG");
    let mut segments = Vec::new();
    let mut i = 2;
    while i + 4 <= jpeg.len() {
        assert_eq!(jpeg[i], 0xFF, "expected a marker at byte {i}");
        let marker = jpeg[i + 1];
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        segments.push((marker, &jpeg[i + 4..i + 2 + len]));
        if marker == 0xDA {
            break;
        }
        i += 2 + len;
    }
    segments
}

/// Every quantisation table of a JPEG as (precision and id byte, 64 values in file order).
fn quant_tables(jpeg: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut tables = Vec::new();
    for (_, mut payload) in jpeg_segments(jpeg).into_iter().filter(|(m, _)| *m == 0xDB) {
        while !payload.is_empty() {
            let pq_tq = payload[0];
            assert_eq!(pq_tq >> 4, 0, "8-bit tables only");
            tables.push((pq_tq, payload[1..65].to_vec()));
            payload = &payload[65..];
        }
    }
    tables
}

/// The frame header: (SOF marker, per component (horizontal, vertical) sampling factors).
fn frame(jpeg: &[u8]) -> (u8, Vec<(u8, u8)>) {
    let (marker, sof) = jpeg_segments(jpeg)
        .into_iter()
        .find(|(m, _)| (0xC0..=0xCF).contains(m) && ![0xC4, 0xC8, 0xCC].contains(m))
        .expect("no frame header");
    let components = sof[5] as usize;
    let factors = (0..components)
        .map(|c| {
            let hv = sof[6 + c * 3 + 1];
            (hv >> 4, hv & 0x0F)
        })
        .collect();
    (marker, factors)
}

#[test]
fn derivatives_use_420_and_todays_quality_tables() {
    let img = photo_like(640, 480);
    for quality in [80, 85] {
        let ours = encode_derivative(&img, quality).unwrap();
        let today = encode_jpeg(&img, quality).unwrap();
        assert_eq!(
            quant_tables(&ours),
            quant_tables(&today),
            "quality {quality}"
        );
        assert_eq!(quant_tables(&ours).len(), 2);
        let (sof, factors) = frame(&ours);
        // Progressive: as one baseline scan per component, zune-jpeg misreads the colours.
        assert_eq!(sof, 0xC2, "progressive frame expected");
        assert_eq!(factors, vec![(2, 2), (1, 1), (1, 1)], "4:2:0 expected");
        let markers: Vec<u8> = jpeg_segments(&ours).iter().map(|(m, _)| *m).collect();
        assert!(
            !markers.contains(&0xE1) && !markers.contains(&0xE2),
            "no EXIF or ICC: {markers:x?}"
        );
        let back = image::load_from_memory_with_format(&ours, ImageFormat::Jpeg).unwrap();
        assert_eq!((back.width(), back.height()), (640, 480));
    }
}

#[test]
fn odd_sizes_keep_their_dimensions() {
    let jpeg = encode_derivative(&photo_like(401, 267), 80).unwrap();
    let back = decode_oriented(&jpeg, 1_000_000).unwrap();
    assert_eq!(back.dimensions(), (401, 267));
}

#[test]
fn derivatives_are_smaller() {
    let img = photo_like(640, 480);
    for quality in [80, 85] {
        let ours = encode_derivative(&img, quality).unwrap().len();
        let today = encode_jpeg(&img, quality).unwrap().len();
        assert!(
            ours * 100 <= today * 85,
            "quality {quality}: {ours} bytes against {today} today"
        );
    }
}

#[test]
fn oversized_image_is_an_error_not_a_panic() {
    let img = RgbImage::from_pixel(70_000, 1, Rgb([10, 20, 30]));
    assert_image_err(encode_derivative(&img, 80));
}

#[test]
fn originals_encoder_is_untouched() {
    let jpeg = encode_jpeg(&photo_like(640, 480), 85).unwrap();
    let (_, factors) = frame(&jpeg);
    assert_eq!(factors, vec![(1, 1), (1, 1), (1, 1)]);
}

/// Mean absolute difference per channel value, on the 0..=255 scale.
fn mean_error(a: &RgbImage, b: &RgbImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: u64 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    sum as f64 / a.as_raw().len() as f64
}

/// Decodes `jpeg` both ways the server does (the `image` crate directly, and
/// [`decode_oriented`]) and checks each against `img`.
fn assert_round_trip(img: &RgbImage, jpeg: &[u8], what: &str) {
    let direct = image::load_from_memory(jpeg).unwrap().to_rgb8();
    let oriented = decode_oriented(jpeg, u64::MAX).unwrap();
    for (how, back) in [("load_from_memory", direct), ("decode_oriented", oriented)] {
        let err = mean_error(img, &back);
        assert!(err < 3.0, "{what} via {how}: mean error {err:.2}");
    }
}

/// Regression: the `image` crate's JPEG decoder (zune-jpeg) read derivatives written as several
/// baseline scans with 4:2:0 chroma with the wrong colours (a red face came back green).
#[test]
fn derivatives_keep_solid_colours() {
    let colours = [
        [230, 20, 20],
        [20, 200, 20],
        [20, 20, 230],
        [128, 128, 128],
        [240, 200, 170],
    ];
    let sizes = [
        (1, 1),
        (7, 3),
        (8, 8),
        (15, 17),
        (16, 16),
        (17, 9),
        (160, 160),
        (401, 267),
    ];
    for colour in colours {
        for (w, h) in sizes {
            let img = RgbImage::from_pixel(w, h, Rgb(colour));
            for quality in [80, 85] {
                let jpeg = encode_derivative(&img, quality).unwrap();
                assert_round_trip(&img, &jpeg, &format!("{colour:?} {w}x{h} q{quality}"));
            }
        }
    }
}

#[test]
fn derivatives_keep_gradients() {
    for (w, h) in [(64, 48), (160, 160), (333, 257), (401, 299), (1280, 853)] {
        let img = RgbImage::from_fn(w, h, |x, y| {
            Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 128])
        });
        for quality in [80, 85] {
            let jpeg = encode_derivative(&img, quality).unwrap();
            assert_round_trip(&img, &jpeg, &format!("gradient {w}x{h} q{quality}"));
        }
    }
}

/// What `encode_derivative` wrote before it switched to progressive: 4:2:0 (or `sampling`),
/// optimised Huffman tables, one baseline scan per component.
fn old_derivative(img: &RgbImage, sampling: jpeg_encoder::SamplingFactor) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut out, 85);
    enc.set_sampling_factor(sampling);
    enc.set_optimized_huffman_tables(true);
    let (w, h) = (img.width() as u16, img.height() as u16);
    enc.encode(img.as_raw(), w, h, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    out
}

#[test]
fn decodes_correctly_cases() {
    use jpeg_encoder::SamplingFactor;

    let img = photo_like(333, 257);
    assert!(decodes_correctly(&encode_derivative(&img, 85).unwrap()));
    assert!(decodes_correctly(
        &encode_derivative(&photo_like(1, 1), 80).unwrap()
    ));
    assert!(decodes_correctly(&encode_jpeg(&img, 85).unwrap()));
    assert!(decodes_correctly(&exif_jpeg(6)), "APP1 before the frame");

    assert!(!decodes_correctly(&old_derivative(
        &img,
        SamplingFactor::F_2_2
    )));
    assert!(!decodes_correctly(&old_derivative(
        &img,
        SamplingFactor::F_1_1
    )));

    let good = encode_derivative(&img, 85).unwrap();
    assert!(!decodes_correctly(&good[..good.len() - 2]), "no EOI");
    assert!(!decodes_correctly(&good[..good.len() / 2]));
    assert!(!decodes_correctly(&[]));
    assert!(!decodes_correctly(&[0xFF, 0xD8, 0xFF, 0xD9]), "no frame");
    assert!(!decodes_correctly(&png_bytes(&img)));
}

#[test]
fn make_derivatives_keep_colours() {
    let img = RgbImage::from_fn(600, 400, |x, y| {
        Rgb([(x * 255 / 600) as u8, (y * 255 / 400) as u8, 128])
    });
    let d = make_derivatives(&img).unwrap();
    assert_round_trip(&img, &d.preview, "preview");
    assert_round_trip(&resize_long_edge(&img, 400), &d.thumb, "thumbnail");
}

/// The source JPEG with an EXIF APP1 segment inserted after SOI: a little-endian TIFF whose
/// IFD0 holds only the Exif IFD pointer, and whose Exif IFD holds DateTimeOriginal (0x9003) as
/// ASCII. `datetime` is the 19-character `YYYY:MM:DD HH:MM:SS`.
fn jpeg_with_exif(datetime: &str) -> Vec<u8> {
    assert_eq!(datetime.len(), 19);
    let mut tiff: Vec<u8> = Vec::new();
    tiff.extend_from_slice(b"II\x2a\0");
    tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 at 8
    // IFD0: one entry, ExifIFDPointer (0x8769, LONG) -> 26.
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x8769u16.to_le_bytes());
    tiff.extend_from_slice(&4u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&26u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes()); // no IFD1
    // Exif IFD at 26: one entry, DateTimeOriginal (ASCII, 20 bytes with the NUL) at 44.
    assert_eq!(tiff.len(), 26);
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x9003u16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&20u32.to_le_bytes());
    tiff.extend_from_slice(&44u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(tiff.len(), 44);
    tiff.extend_from_slice(datetime.as_bytes());
    tiff.push(0);

    let jpeg = plain_jpeg();
    let len = u16::try_from(2 + 6 + tiff.len()).unwrap();
    let mut out = Vec::with_capacity(jpeg.len() + usize::from(len) + 2);
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[test]
fn capture_time_comes_from_exif() {
    let taken = |bytes: &[u8]| decode_photo(bytes, 1_000_000).unwrap().taken_at;
    assert_eq!(
        taken(&jpeg_with_exif("2027:03:14 10:20:30")),
        Some(1_805_019_630)
    );
    assert_eq!(taken(&plain_jpeg()), None);
    assert_eq!(taken(&jpeg_with_exif("0000:00:00 00:00:00")), None);
    // Before 1980, impossible dates and garbage are not capture times either.
    assert_eq!(taken(&jpeg_with_exif("1979:12:31 23:59:59")), None);
    assert_eq!(
        taken(&jpeg_with_exif("1980:01:01 00:00:00")),
        Some(315_532_800)
    );
    assert_eq!(taken(&jpeg_with_exif("2027:02:29 10:00:00")), None);
    assert_eq!(taken(&jpeg_with_exif("2027:13:01 10:00:00")), None);
    assert_eq!(taken(&jpeg_with_exif("2027:03:14 24:00:00")), None);
    assert_eq!(taken(&jpeg_with_exif("abcd:ef:gh ij:kl:mn")), None);
    // The leap day of a leap year is fine.
    assert_eq!(
        taken(&jpeg_with_exif("2028:02:29 00:00:00")),
        Some(1_835_395_200)
    );
    // A PNG has no capture time here.
    let png = png_bytes(&source());
    assert_eq!(taken(&png), None);
}
