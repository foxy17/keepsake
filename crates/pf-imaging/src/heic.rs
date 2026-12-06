//! HEIC/HEIF decoding through libheif (cargo feature `heic`).
//!
//! Without the feature every HEIC is an [`HEIC_UNAVAILABLE`] error. With it, one process-wide
//! `LibHeif` is kept for the life of the process (dropping it would call `heif_deinit`).

use image::RgbImage;
use pf_core::Result;

/// The error text for HEIC content that this build (or this machine) cannot decode.
/// The indexer matches on it to retry such files once a HEIC-capable build runs.
pub const HEIC_UNAVAILABLE: &str = "HEIC photo, but this build cannot read HEIC";

/// An EXIF block bigger than this does not fit one JPEG APP1 segment and is dropped.
pub(crate) const MAX_EXIF_BYTES: usize = 65_000;

/// Metadata carried from a HEIC into its full-size JPEG copy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeicMeta {
    /// Bare TIFF bytes (no `Exif\0\0`), with Orientation already reset to 1.
    pub exif: Option<Vec<u8>>,
    /// The raw ICC profile (Display P3 on iPhones).
    pub icc: Option<Vec<u8>>,
}

/// True when this build includes the libheif decoder (cargo feature `heic`).
pub const fn heic_compiled() -> bool {
    cfg!(feature = "heic")
}

/// True when this build includes libheif and libheif has an HEVC decoder loaded. Cached.
pub fn heic_available() -> bool {
    imp::available()
}

/// A one-line description such as `libheif 1.23.5, decoder libde265`, or `None` in a build
/// without the `heic` feature.
pub fn heic_info() -> Option<String> {
    imp::info()
}

/// Decodes HEIC bytes to an upright RGB8 image plus the metadata for the JPEG copy.
pub(crate) fn decode(bytes: &[u8], max_pixels: u64) -> Result<(RgbImage, HeicMeta)> {
    imp::decode(bytes, max_pixels)
}

/// Turns the payload of a HEIF `Exif` item into bare TIFF bytes.
///
/// The HEIF spec stores a 4-byte big-endian offset to the TIFF header first. Some writers put
/// `Exif\0\0` between the two, and some libheif versions may hand back the bare TIFF, so each
/// form is accepted. Returns `None` when no TIFF header is found.
#[cfg_attr(not(feature = "heic"), allow(dead_code))]
pub(crate) fn exif_tiff(item: &[u8]) -> Option<&[u8]> {
    fn strip(b: &[u8]) -> Option<&[u8]> {
        let b = b.strip_prefix(b"Exif\0\0").unwrap_or(b);
        (b.starts_with(b"MM\0\x2a") || b.starts_with(b"II\x2a\0")).then_some(b)
    }
    if let Some(tiff) = strip(item) {
        return Some(tiff);
    }
    let offset = u32::from_be_bytes(item.get(..4)?.try_into().ok()?);
    let start = 4usize.checked_add(usize::try_from(offset).ok()?)?;
    strip(item.get(start..)?)
}

#[cfg(not(feature = "heic"))]
mod imp {
    use image::RgbImage;
    use pf_core::{Error, Result};

    use super::{HEIC_UNAVAILABLE, HeicMeta};

    pub(super) fn available() -> bool {
        false
    }

    pub(super) fn info() -> Option<String> {
        None
    }

    pub(super) fn decode(_bytes: &[u8], _max_pixels: u64) -> Result<(RgbImage, HeicMeta)> {
        Err(Error::Image(HEIC_UNAVAILABLE.into()))
    }
}

#[cfg(feature = "heic")]
mod imp {
    use std::sync::OnceLock;

    use image::RgbImage;
    use libheif_rs::{
        ColorProfile, ColorSpace, CompressionFormat, HeifContext, ImageHandle, ItemId, LibHeif,
        RgbChroma, color_profile_types,
    };
    use pf_core::config::HEIC_DECODE_THREADS;
    use pf_core::{Error, Result};

    use super::{HEIC_UNAVAILABLE, HeicMeta, MAX_EXIF_BYTES, exif_tiff};
    use crate::orient::reset_exif_orientation;

    /// The one libheif instance. A `static` is never dropped, so `heif_deinit` never runs.
    fn lib() -> &'static LibHeif {
        static LIB: OnceLock<LibHeif> = OnceLock::new();
        LIB.get_or_init(LibHeif::new)
    }

    /// The id of the preferred HEVC decoder (e.g. `libde265`), or `None` when there is none.
    fn hevc_decoder() -> Option<&'static str> {
        static DECODER: OnceLock<Option<String>> = OnceLock::new();
        DECODER
            .get_or_init(|| {
                lib()
                    .decoder_descriptors(1, Some(CompressionFormat::Hevc))
                    .first()
                    .map(|d| d.id().to_owned())
            })
            .as_deref()
    }

    pub(super) fn available() -> bool {
        hevc_decoder().is_some()
    }

    pub(super) fn info() -> Option<String> {
        let [major, minor, patch] = lib().version();
        let decoder = match hevc_decoder() {
            Some(id) => format!("decoder {id}"),
            None => "no HEVC decoder".to_owned(),
        };
        Some(format!("libheif {major}.{minor}.{patch}, {decoder}"))
    }

    fn heif_err(e: impl std::fmt::Display) -> Error {
        Error::Image(format!("cannot decode HEIC: {e}"))
    }

    pub(super) fn decode(bytes: &[u8], max_pixels: u64) -> Result<(RgbImage, HeicMeta)> {
        if !available() {
            return Err(Error::Image(HEIC_UNAVAILABLE.into()));
        }
        let lib = lib();
        let mut ctx = HeifContext::read_from_bytes(bytes).map_err(heif_err)?;
        ctx.set_max_decoding_threads(HEIC_DECODE_THREADS);
        let handle = ctx.primary_image_handle().map_err(heif_err)?;

        let (w, h) = (handle.width(), handle.height());
        let pixels = u64::from(w) * u64::from(h);
        if pixels == 0 {
            return Err(Error::Image(format!("image has no pixels ({w}x{h})")));
        }
        if pixels > max_pixels {
            return Err(Error::Image(format!(
                "image is {w}x{h} ({pixels} pixels), over the {max_pixels} pixel limit"
            )));
        }

        let meta = HeicMeta {
            exif: read_exif(&handle),
            icc: read_icc(&handle),
        };

        // Default options apply irot/imir/clap and give 8-bit interleaved RGB.
        let decoded = lib
            .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), None)
            .map_err(heif_err)?;
        let image = to_rgb_image(&decoded)?;
        drop(decoded);
        Ok((image, meta))
    }

    /// Copies libheif's interleaved RGB plane row by row (its stride may exceed `width * 3`).
    fn to_rgb_image(decoded: &libheif_rs::Image) -> Result<RgbImage> {
        let planes = decoded.planes();
        let plane = planes
            .interleaved
            .ok_or_else(|| heif_err("no interleaved RGB plane"))?;
        let (w, h) = (plane.width, plane.height);
        let row = usize::try_from(w).map_err(heif_err)? * 3;
        let rows = usize::try_from(h).map_err(heif_err)?;
        if w == 0
            || h == 0
            || plane.stride < row
            || plane.data.len() < plane.stride * (rows - 1) + row
        {
            return Err(heif_err(format!(
                "unexpected RGB plane {w}x{h}, stride {}, {} bytes",
                plane.stride,
                plane.data.len()
            )));
        }
        let mut buf = Vec::with_capacity(row * rows);
        for y in 0..rows {
            let start = y * plane.stride;
            buf.extend_from_slice(&plane.data[start..start + row]);
        }
        RgbImage::from_raw(w, h, buf).ok_or_else(|| heif_err("RGB buffer size mismatch"))
    }

    /// The primary image's EXIF as bare TIFF with Orientation set to 1, if present and small
    /// enough for one JPEG segment.
    fn read_exif(handle: &ImageHandle) -> Option<Vec<u8>> {
        let mut ids: [ItemId; 1] = [0];
        if handle.metadata_block_ids(&mut ids, b"Exif") == 0 {
            return None;
        }
        let item = handle.metadata(ids[0]).ok()?;
        let mut tiff = exif_tiff(&item)?.to_vec();
        if tiff.len() > MAX_EXIF_BYTES {
            return None;
        }
        reset_exif_orientation(&mut tiff);
        Some(tiff)
    }

    /// The raw ICC profile (`prof` or `rICC`), if the image has one. `nclx` is not ICC.
    fn read_icc(handle: &ImageHandle) -> Option<Vec<u8>> {
        let profile = handle.color_profile_raw()?;
        let typ = profile.profile_type();
        let icc = typ == color_profile_types::PROF || typ == color_profile_types::R_ICC;
        (icc && !profile.data.is_empty()).then_some(profile.data)
    }
}

#[cfg(test)]
mod tests {
    use super::exif_tiff;

    const TIFF: &[u8] = b"MM\0\x2a\0\0\0\x08\0\0";

    #[test]
    fn exif_item_layouts() {
        // HEIF spec: 4-byte offset, then TIFF.
        let mut spec = vec![0, 0, 0, 0];
        spec.extend_from_slice(TIFF);
        assert_eq!(exif_tiff(&spec), Some(TIFF));
        // Offset 6 pointing past `Exif\0\0`.
        let mut apple = vec![0, 0, 0, 6];
        apple.extend_from_slice(b"Exif\0\0");
        apple.extend_from_slice(TIFF);
        assert_eq!(exif_tiff(&apple), Some(TIFF));
        // Offset 0 followed by `Exif\0\0`.
        let mut zero_exif = vec![0, 0, 0, 0];
        zero_exif.extend_from_slice(b"Exif\0\0");
        zero_exif.extend_from_slice(TIFF);
        assert_eq!(exif_tiff(&zero_exif), Some(TIFF));
        // Already stripped, with or without `Exif\0\0`.
        assert_eq!(exif_tiff(TIFF), Some(TIFF));
        let mut header = b"Exif\0\0".to_vec();
        header.extend_from_slice(TIFF);
        assert_eq!(exif_tiff(&header), Some(TIFF));
        let le = b"II\x2a\0\x08\0\0\0";
        assert_eq!(exif_tiff(le), Some(&le[..]));

        assert_eq!(exif_tiff(&[]), None);
        assert_eq!(exif_tiff(&[0, 0, 0]), None);
        assert_eq!(exif_tiff(&[0xff, 0xff, 0xff, 0xff, 1, 2]), None);
        assert_eq!(exif_tiff(b"\0\0\0\0garbage!"), None);
    }
}
