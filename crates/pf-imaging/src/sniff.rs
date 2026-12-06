//! HEIC detection by content: the ISO-BMFF `ftyp` box at the start of the file.

/// Brands that name HEVC-coded HEIF content directly (image, image sequence, multi-layer).
const HEVC_BRANDS: [&[u8; 4]; 8] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"hevm", b"hevs",
];
/// Generic HEIF brands. On their own they are taken as HEIC, unless an AVIF brand is present.
const GENERIC_BRANDS: [&[u8; 4]; 2] = [b"mif1", b"msf1"];
/// AVIF is HEIF with AV1 inside. It is not supported, so these brands are never HEIC.
const AVIF_BRANDS: [&[u8; 4]; 2] = [b"avif", b"avis"];
/// How much of an `ftyp` box is looked at. Real ones are a few dozen bytes.
const MAX_FTYP: usize = 4096;

/// True when `bytes` start with an `ftyp` box whose brands say HEIC/HEIF (HEVC) and not AVIF.
/// Pure Rust and always compiled, so a build without libheif still recognises HEIC files.
pub fn sniff_heic(bytes: &[u8]) -> bool {
    if bytes.len() < 16 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if size < 16 || size > bytes.len() {
        return false;
    }
    let end = size.min(MAX_FTYP);
    let major = &bytes[8..12];
    // 12..16 is the minor version; compatible brands follow in steps of 4.
    let mut brands = std::iter::once(major).chain(
        bytes[16..end]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| b.as_slice()),
    );

    let is = |set: &[&[u8; 4]], b: &[u8]| set.iter().any(|s| s.as_slice() == b);
    if brands.any(|b| is(&AVIF_BRANDS, b)) {
        return false;
    }
    is(&HEVC_BRANDS, major) || is(&GENERIC_BRANDS, major)
}
