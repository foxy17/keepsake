//! HEIC decoding through libheif. Every test skips in a build without the `heic` feature.

use std::io::Cursor;

use image::{Rgb, RgbImage};
use pf_core::Error;
use pf_imaging::{
    decode_oriented, decode_photo, encode_full_jpeg, heic_available, heic_compiled, heic_info,
    load_oriented, load_photo,
};

const PLAIN: &[u8] = include_bytes!("fixtures/plain.heic");
const ROTATED: &[u8] = include_bytes!("fixtures/rotated.heic");

macro_rules! require_heic {
    () => {
        if !heic_compiled() {
            eprintln!("skipping: built without the heic feature");
            return;
        }
    };
}

fn reddish(img: &RgbImage, x: u32, y: u32) -> bool {
    let Rgb([r, _, b]) = *img.get_pixel(x, y);
    r > 150 && b < 100
}

fn bluish(img: &RgbImage, x: u32, y: u32) -> bool {
    let Rgb([r, _, b]) = *img.get_pixel(x, y);
    b > 150 && r < 100
}

fn assert_image_err<T>(r: pf_core::Result<T>) {
    match r {
        Err(Error::Image(msg)) => assert!(!msg.is_empty()),
        Err(other) => panic!("expected Error::Image, got {other:?}"),
        Ok(_) => panic!("expected Err(Error::Image(_)), got Ok"),
    }
}

#[test]
fn build_without_heic_reports_unavailable() {
    if heic_compiled() {
        return;
    }
    assert!(!heic_available());
    assert_eq!(heic_info(), None);
    match decode_photo(PLAIN, u64::MAX) {
        Err(Error::Image(msg)) => assert_eq!(msg, pf_imaging::HEIC_UNAVAILABLE),
        other => panic!("{other:?}"),
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.jpg");
    std::fs::write(&path, PLAIN).unwrap();
    match load_photo(&path) {
        Err(Error::Image(msg)) => assert!(msg.contains(pf_imaging::HEIC_UNAVAILABLE), "{msg}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn heic_decoder_is_available() {
    require_heic!();
    assert!(
        heic_available(),
        "libheif is linked but has no HEVC decoder (is the libde265 plugin installed?)"
    );
    let info = heic_info().expect("heic_info in a heic build");
    eprintln!("{info}");
    assert!(info.starts_with("libheif 1."), "{info}");
}

#[test]
fn plain_heic_decodes() {
    require_heic!();
    let photo = decode_photo(PLAIN, u64::MAX).unwrap();
    assert_eq!(photo.image.dimensions(), (64, 48));
    assert!(reddish(&photo.image, 8, 24));
    assert!(bluish(&photo.image, 56, 24));
    let meta = photo.heic.expect("HEIC content has HeicMeta");
    assert!(meta.exif.is_none(), "plain.heic has no EXIF");
}

#[test]
fn rotated_heic_is_upright_and_exif_orientation_is_reset() {
    require_heic!();
    let photo = decode_photo(ROTATED, u64::MAX).unwrap();
    // irot is applied by libheif: upright, top half red, bottom half blue.
    assert_eq!(photo.image.dimensions(), (48, 64));
    assert!(reddish(&photo.image, 24, 8));
    assert!(bluish(&photo.image, 24, 56));

    let meta = photo.heic.expect("HEIC content has HeicMeta");
    let tiff = meta.exif.as_deref().expect("rotated.heic carries EXIF");
    assert!(
        tiff.starts_with(b"MM\0\x2a") || tiff.starts_with(b"II\x2a\0"),
        "EXIF is bare TIFF: {:02x?}",
        &tiff[..tiff.len().min(8)]
    );

    let jpeg = encode_full_jpeg(&photo.image, &meta).unwrap();
    // Orientation is 1 in the copy, so a viewer (and decode_oriented) does not rotate again.
    let back = decode_oriented(&jpeg, u64::MAX).unwrap();
    assert_eq!(back.dimensions(), (48, 64));
    assert!(reddish(&back, 24, 8));
    assert!(bluish(&back, 24, 56));

    let exif = exif::Reader::new()
        .read_from_container(&mut Cursor::new(&jpeg))
        .expect("the copy carries EXIF");
    let orientation = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .expect("Orientation");
    assert_eq!(orientation.value.get_uint(0), Some(1));
    let taken = exif
        .get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
        .expect("DateTimeOriginal");
    match &taken.value {
        exif::Value::Ascii(v) => assert_eq!(v[0], b"2026:06:14 15:30:00"),
        other => panic!("DateTimeOriginal is not ASCII: {other:?}"),
    }
}

#[test]
fn heic_named_jpg_loads() {
    require_heic!();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.jpg");
    std::fs::write(&path, PLAIN).unwrap();
    let photo = load_photo(&path).unwrap();
    assert!(photo.heic.is_some());
    assert_eq!(photo.image.dimensions(), (64, 48));
    assert_eq!(load_oriented(&path).unwrap(), photo.image);
}

#[test]
fn truncated_heic_is_err() {
    require_heic!();
    assert_image_err(decode_photo(&PLAIN[..PLAIN.len() / 2], u64::MAX));
    assert_image_err(decode_photo(&ROTATED[..ROTATED.len() / 2], u64::MAX));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("half.heic");
    std::fs::write(&path, &PLAIN[..PLAIN.len() / 2]).unwrap();
    match load_photo(&path) {
        Err(Error::Image(msg)) => assert!(msg.contains("half.heic"), "{msg}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn pixel_limit_applies() {
    require_heic!();
    assert_image_err(decode_photo(PLAIN, 100));
    assert!(decode_photo(PLAIN, 64 * 48).is_ok());
}
