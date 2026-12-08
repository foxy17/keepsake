//! Face crops for the owner's People tab: a square JPEG cut around a face's box from the
//! photo's cached preview, stored once at `<cache>/<event>/face/<photo>_<face>.jpg`. Owner
//! only: no guest route serves a crop.
//!
//! A preview written before the colour fix is one our decoder misreads
//! (`pf_imaging::decodes_correctly` is false); its crops are cut from the photo itself instead
//! (the JPEG copy of a HEIC, else the source file). The preview is left for "Rebuild thumbnails"
//! to make again.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use pf_core::config::{MAX_DECODE_PIXELS, PREVIEW_LONG_EDGE};
use pf_core::types::{BBox, EventId, FaceId, PhotoId};
use pf_imaging::RgbImage;
use tokio::sync::Semaphore;

use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

/// Side of a crop, in pixels.
pub const CROP_PX: u32 = 160;
/// JPEG quality of a crop.
const CROP_QUALITY: u8 = 80;
/// How far the box grows on each side, as a share of its width or height.
const CROP_GROW: f32 = 0.30;

/// `<cache>/<event>/face/<photo>_<face>.jpg`.
pub fn crop_path(cache: &Path, event: EventId, photo: PhotoId, face: FaceId) -> PathBuf {
    cache
        .join(event.to_string())
        .join("face")
        .join(format!("{photo}_{face}.jpg"))
}

/// Full-photo decodes (crops of a photo whose preview is from before the colour fix) running at
/// once, server-wide: a decoded photo can take 100 MB or more, and opening the People tab of an
/// old event asks for many crops together.
static PHOTO_DECODES: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(2));

/// Everything a crop is cut from.
struct CropJob {
    cache: PathBuf,
    uploads: PathBuf,
    photo_dir: PathBuf,
    event: EventId,
    photo: PhotoId,
    /// The face asked for.
    face: FaceId,
    bbox: BBox,
    /// Every face of the photo: when the photo itself has to be decoded, the crops of all of
    /// them are cut from that one decode.
    photo_faces: Vec<(FaceId, BBox)>,
    rel_path: String,
    converted: bool,
    /// The photo's size as indexed: the boxes are in these pixels.
    width: u32,
    height: u32,
}

/// The face as a 160 px square JPEG, cut once and then served from the cache. A face of another
/// event, or a face whose preview is missing and was never cut, is 404.
pub(crate) async fn face_crop(
    state: &AppState,
    event: EventId,
    face: FaceId,
) -> ApiResult<Response> {
    let found = db(state, move |s| {
        let Some((photo, bbox, width, height)) = s.face_box(event, face)? else {
            return Ok(None);
        };
        let (Some(ev), Some(row)) = (s.get_event(event)?, s.get_photo(event, photo)?) else {
            return Ok(None);
        };
        let photo_faces = s.stored_faces(photo)?;
        Ok(Some((ev.photo_dir, row, bbox, photo_faces, width, height)))
    })
    .await?;
    let (photo_dir, row, bbox, photo_faces, width, height) =
        found.ok_or_else(ApiError::not_found)?;
    let job = CropJob {
        cache: state.cache_dir(),
        uploads: state.uploads_dir(),
        photo_dir: PathBuf::from(photo_dir),
        event,
        photo: row.id,
        face,
        bbox,
        photo_faces,
        rel_path: row.rel_path,
        converted: row.converted,
        width,
        height,
    };
    let (job, done) = tokio::task::spawn_blocking(move || {
        let done = cached_or_from_preview(&job);
        (job, done)
    })
    .await
    .map_err(ApiError::internal)?;
    let bytes = match done? {
        Some(bytes) => bytes,
        None => {
            let _permit = PHOTO_DECODES.acquire().await.map_err(ApiError::internal)?;
            tokio::task::spawn_blocking(move || from_photo(&job))
                .await
                .map_err(ApiError::internal)??
        }
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

fn preview_missing() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "file_missing",
        "The preview is missing. Rescan the event.",
    )
}

fn photo_missing() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "file_missing",
        "The photo is missing. Rescan the event.",
    )
}

/// The photo's stored size (or its decoded size) is zero, so no square can be cut.
fn no_size() -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "no_photo_size",
        "This photo has no size on record, so its faces can't be shown. Rescan the event.",
    )
}

/// The stored crop, if there is one.
fn cached(job: &CropJob, face: FaceId) -> ApiResult<Option<Vec<u8>>> {
    match std::fs::read(crop_path(&job.cache, job.event, job.photo, face)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ApiError::internal(e)),
    }
}

/// Cuts `bbox` from `image`, encodes it and stores it (a failed write is logged and the crop is
/// still served).
fn cut_and_store(job: &CropJob, image: &RgbImage, face: FaceId, bbox: &BBox) -> ApiResult<Vec<u8>> {
    let crop = cut(image, bbox, job.width, job.height).ok_or_else(no_size)?;
    let jpeg = pf_imaging::encode_derivative(&crop, CROP_QUALITY).map_err(ApiError::internal)?;
    let path = crop_path(&job.cache, job.event, job.photo, face);
    if let Err(e) = store(&path, &jpeg) {
        tracing::warn!("could not store the face crop {}: {e}", path.display());
    }
    Ok(jpeg)
}

/// The stored crop, or a new one cut from the preview and stored. `None` when the preview is
/// one our decoder would misread: the crop must be cut from the photo ([`from_photo`]).
fn cached_or_from_preview(job: &CropJob) -> ApiResult<Option<Vec<u8>>> {
    if let Some(bytes) = cached(job, job.face)? {
        return Ok(Some(bytes));
    }
    let (_, preview_path) = pf_indexer::cache_paths(&job.cache, job.event, job.photo);
    let preview = match std::fs::read(&preview_path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(preview_missing()),
        Err(e) => return Err(ApiError::internal(e)),
    };
    if !pf_imaging::decodes_correctly(&preview) {
        return Ok(None);
    }
    let max_pixels = u64::from(PREVIEW_LONG_EDGE) * u64::from(PREVIEW_LONG_EDGE);
    let image = pf_imaging::decode_oriented(&preview, max_pixels).map_err(ApiError::internal)?;
    cut_and_store(job, &image, job.face, &job.bbox).map(Some)
}

/// The crop cut from the photo itself, decoded once for every face of the photo that has no
/// stored crop yet. Called while holding a [`PHOTO_DECODES`] permit.
fn from_photo(job: &CropJob) -> ApiResult<Vec<u8>> {
    // Another request may have cut it while this one waited for a permit.
    if let Some(bytes) = cached(job, job.face)? {
        return Ok(bytes);
    }
    let image = photo_image(job)?;
    for (face, bbox) in &job.photo_faces {
        if *face != job.face
            && cached(job, *face).ok().flatten().is_none()
            && let Err(e) = cut_and_store(job, &image, *face, bbox)
        {
            tracing::warn!("could not cut the crop of face {face}: {e}");
        }
    }
    cut_and_store(job, &image, job.face, &job.bbox)
}

/// The photo itself, upright, for a preview our decoder would misread: the JPEG copy of a
/// converted (HEIC) photo when it reads correctly, else the source file (the owner's photo
/// folder or the approved uploads), read only if it is inside its folder ([`read_inside`]).
/// A missing source is 404 `file_missing`; one outside its folder is 404 `not_found`.
fn photo_image(job: &CropJob) -> ApiResult<RgbImage> {
    if job.converted {
        let full = pf_indexer::full_copy_path(&job.cache, job.event, job.photo);
        if let Ok(bytes) = std::fs::read(&full)
            && pf_imaging::decodes_correctly(&bytes)
            && let Ok(photo) = pf_imaging::decode_photo(&bytes, MAX_DECODE_PIXELS)
        {
            return Ok(photo.image);
        }
    }
    let (dir, rel) =
        pf_core::sources::resolve(&job.photo_dir, &job.uploads, job.event, &job.rel_path);
    let bytes = match read_inside(&dir, rel) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(photo_missing()),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied
            ) =>
        {
            tracing::warn!("{rel:?} not read for a face crop: {e}");
            return Err(ApiError::not_found());
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    pf_imaging::decode_photo(&bytes, MAX_DECODE_PIXELS)
        .map(|p| p.image)
        .map_err(ApiError::internal)
}

/// Reads `<folder>/<rel_path>` only if it stays inside `folder`, as `guest/original.rs` opens
/// originals: `rel_path` must be a plain relative path (`InvalidInput` otherwise); the folder
/// and the file are resolved through every link and the file must be strictly inside the
/// folder (`PermissionDenied` otherwise); the resolved path is opened, the handle must be a
/// regular file, and the path must still resolve to itself and name the same file.
fn read_inside(folder: &Path, rel_path: &str) -> io::Result<Vec<u8>> {
    let plain = !rel_path.is_empty()
        && Path::new(rel_path)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !plain {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let outside = || io::Error::new(io::ErrorKind::PermissionDenied, "outside its folder");
    let root = std::fs::canonicalize(folder)?;
    // Push components one by one: a verbatim (`\\?\`) root does not accept `/` separators.
    let mut candidate = root.clone();
    for part in Path::new(rel_path).components() {
        if let Component::Normal(part) = part {
            candidate.push(part);
        }
    }
    let resolved = std::fs::canonicalize(&candidate)?;
    if resolved == root || !resolved.starts_with(&root) {
        return Err(outside());
    }
    let mut file = File::open(&resolved)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let again = std::fs::metadata(&resolved)?;
    if std::fs::canonicalize(&resolved)? != resolved
        || (meta.len(), meta.modified().ok()) != (again.len(), again.modified().ok())
    {
        return Err(outside());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Writes `bytes` to a temporary file next to `path`, then renames it into place, so a reader
/// never sees half a crop.
fn store(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{:016x}.tmp", rand::random::<u64>()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The square to cut around `b` in a `width` x `height` photo, as `(x, y, side)` in photo
/// pixels: the box grown by [`CROP_GROW`] on each side, made square around its centre, then
/// shrunk to fit the photo and moved inside it.
fn square(b: &BBox, width: u32, height: u32) -> (f32, f32, f32) {
    let (w, h) = (width as f32, height as f32);
    let grown = b.w.max(b.h) * (1.0 + 2.0 * CROP_GROW);
    let side = grown.min(w).min(h).max(1.0);
    let (cx, cy) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
    let x = (cx - side / 2.0).clamp(0.0, (w - side).max(0.0));
    let y = (cy - side / 2.0).clamp(0.0, (h - side).max(0.0));
    (x, y, side)
}

/// The face's square cut from `preview` (the photo at any scale) and resized to [`CROP_PX`].
/// `None` for an empty photo or preview.
fn cut(preview: &RgbImage, b: &BBox, width: u32, height: u32) -> Option<RgbImage> {
    let (pw, ph) = preview.dimensions();
    if width == 0 || height == 0 || pw == 0 || ph == 0 {
        return None;
    }
    let (x, y, side) = square(b, width, height);
    let (sx, sy) = (pw as f32 / width as f32, ph as f32 / height as f32);
    // Rounding can leave a pixel of difference between the scaled sides; stay inside.
    let side_px = ((side * sx.min(sy)).round() as u32).clamp(1, pw.min(ph));
    let x_px = ((x * sx).round() as u32).min(pw - side_px);
    let y_px = ((y * sy).round() as u32).min(ph - side_px);
    let square = RgbImage::from_fn(side_px, side_px, |i, j| {
        *preview.get_pixel(x_px + i, y_px + j)
    });
    Some(if side_px >= CROP_PX {
        pf_imaging::resize_long_edge(&square, CROP_PX)
    } else {
        upscale(&square, CROP_PX)
    })
}

/// Bilinear resize of a square image up to `size` x `size` (`resize_long_edge` never upscales).
fn upscale(img: &RgbImage, size: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    let (sx, sy) = (w as f32 / size as f32, h as f32 / size as f32);
    let mut raw = Vec::with_capacity((size * size * 3) as usize);
    for y in 0..size {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (h - 1) as f32);
        let (y0, ty) = (fy.floor() as u32, fy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..size {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (w - 1) as f32);
            let (x0, tx) = (fx.floor() as u32, fx.fract());
            let x1 = (x0 + 1).min(w - 1);
            let [a, b, c, d] =
                [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| img.get_pixel(x, y).0);
            for ch in 0..3 {
                let top = f32::from(a[ch]) * (1.0 - tx) + f32::from(b[ch]) * tx;
                let bottom = f32::from(c[ch]) * (1.0 - tx) + f32::from(d[ch]) * tx;
                raw.push((top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    RgbImage::from_raw(size, size, raw).expect("size * size * 3 bytes")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::types::{EventId, FaceId, PhotoId};

    use crate::testing::{SeedPhoto, TestApp, body_bytes, call, test_app};

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];

    /// The event's faces: (face, photo, embedding index), in id order.
    fn faces(app: &TestApp, ev: EventId) -> Vec<(FaceId, PhotoId, usize)> {
        let inputs = app.state.store.people_inputs(ev).unwrap();
        inputs
            .faces
            .iter()
            .map(|f| {
                let i = f.embedding.iter().position(|v| *v > 0.5).unwrap();
                (f.id, f.photo_id, i)
            })
            .collect()
    }

    async fn crop(app: &TestApp, cookie: &str, ev: EventId, face: FaceId) -> Response {
        let req = Request::get(format!("/admin/api/events/{ev}/faces/{face}/crop"))
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        call(&app.local, req).await
    }

    /// Alpha with one 300x200 photo: red in the left two-thirds, green in the right third.
    async fn alpha(app: &TestApp) -> (EventId, (FaceId, PhotoId), (FaceId, PhotoId)) {
        let photo = SeedPhoto {
            rel_path: "rg.png",
            left: RED,
            right: GREEN,
        };
        let ev = app.seed_event("Alpha", "pw", &[photo]).await.id;
        let all = faces(app, ev);
        let red = all.iter().find(|f| f.2 == 1).unwrap();
        let green = all.iter().find(|f| f.2 == 2).unwrap();
        (ev, (red.0, red.1), (green.0, green.1))
    }

    fn close(px: [u8; 3], want: [u8; 3]) -> bool {
        px.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 48)
    }

    #[tokio::test]
    async fn a_crop_is_a_160_px_jpeg_of_the_face() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let (ev, (red, _), (green, _)) = alpha(&app).await;

        let resp = crop(&app, &cookie, ev, red).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(
            resp.headers()[header::CACHE_CONTROL],
            "private, max-age=86400"
        );
        let img = pf_imaging::decode_oriented(&body_bytes(resp).await, u64::MAX).unwrap();
        assert_eq!(img.dimensions(), (160, 160));
        // The red box (200x200) grown and made square is the whole photo height, so the crop
        // is the red square: red at the centre and at the corners.
        for (x, y) in [(80, 80), (5, 5), (154, 154)] {
            let px = img.get_pixel(x, y).0;
            assert!(close(px, RED), "({x}, {y}) is {px:?}");
        }

        // The green box (the right third) is shifted back into the photo, not squashed: the
        // crop's right side is green and its left side red.
        let resp = crop(&app, &cookie, ev, green).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let img = pf_imaging::decode_oriented(&body_bytes(resp).await, u64::MAX).unwrap();
        assert_eq!(img.dimensions(), (160, 160));
        let right = img.get_pixel(150, 80).0;
        let left = img.get_pixel(10, 80).0;
        assert!(close(right, GREEN), "right side is {right:?}");
        assert!(close(left, RED), "left side is {left:?}");
    }

    /// The cut itself, on a preview a tenth of the photo's size: a small face is scaled up to
    /// 160 px, and the box is read in photo pixels.
    #[test]
    fn a_small_preview_is_scaled_up() {
        let preview = pf_imaging::RgbImage::from_fn(30, 20, |x, _| {
            let mut p = *pf_imaging::RgbImage::new(1, 1).get_pixel(0, 0);
            p.0 = if x < 20 { RED } else { GREEN };
            p
        });
        let red = pf_core::types::BBox {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 200.0,
        };
        let img = super::cut(&preview, &red, 300, 200).unwrap();
        assert_eq!(img.dimensions(), (160, 160));
        for (x, y) in [(0, 0), (80, 80), (159, 159)] {
            assert_eq!(img.get_pixel(x, y).0, RED, "({x}, {y})");
        }
        let green = pf_core::types::BBox {
            x: 200.0,
            y: 0.0,
            w: 100.0,
            h: 200.0,
        };
        let img = super::cut(&preview, &green, 300, 200).unwrap();
        assert_eq!(img.dimensions(), (160, 160));
        assert_eq!(img.get_pixel(159, 80).0, GREEN);
        assert_eq!(img.get_pixel(0, 80).0, RED);
        assert!(super::cut(&preview, &green, 0, 0).is_none());
    }

    /// A preview as `encode_derivative` wrote it before the colour fix: baseline, one scan per
    /// component, which our decoder misreads.
    fn old_format_preview(colour: [u8; 3]) -> Vec<u8> {
        let img = pf_imaging::RgbImage::from_raw(300, 200, colour.repeat(300 * 200)).unwrap();
        let mut old = Vec::new();
        let mut enc = jpeg_encoder::Encoder::new(&mut old, 85);
        enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
        enc.set_optimized_huffman_tables(true);
        enc.encode(img.as_raw(), 300, 200, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        assert!(!pf_imaging::decodes_correctly(&old));
        old
    }

    fn write_preview(app: &TestApp, ev: EventId, photo: PhotoId, bytes: &[u8]) {
        let (_, preview) = pf_indexer::cache_paths(&app.state.cache_dir(), ev, photo);
        std::fs::write(preview, bytes).unwrap();
    }

    async fn crop_image(
        app: &TestApp,
        cookie: &str,
        ev: EventId,
        face: FaceId,
    ) -> pf_imaging::RgbImage {
        let resp = crop(app, cookie, ev, face).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let img = pf_imaging::decode_oriented(&body_bytes(resp).await, u64::MAX).unwrap();
        assert_eq!(img.dimensions(), (160, 160));
        img
    }

    /// A preview from before the colour fix is not decoded: the crop is cut from the photo
    /// itself (the source file, or the JPEG copy of a HEIC). The old preview here is all blue,
    /// so a crop cut from it could not be red.
    #[tokio::test]
    async fn an_old_preview_is_not_used_for_the_crop() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let (ev, (red, photo), (green, _)) = alpha(&app).await;
        const BLUE: [u8; 3] = [0, 0, 255];
        write_preview(&app, ev, photo, &old_format_preview(BLUE));

        let img = crop_image(&app, &cookie, ev, red).await;
        let centre = img.get_pixel(80, 80).0;
        assert!(close(centre, RED), "centre is {centre:?}");
        // The one decode of the photo cut the other face's crop too.
        let cache = app.state.cache_dir();
        assert!(super::crop_path(&cache, ev, photo, green).is_file());
        let img = crop_image(&app, &cookie, ev, green).await;
        let (right, left) = (img.get_pixel(150, 80).0, img.get_pixel(10, 80).0);
        assert!(
            close(right, GREEN) && close(left, RED),
            "{left:?} {right:?}"
        );

        // A converted photo: its source is HEIC (not readable here), so the JPEG copy is used.
        let event = app.state.store.get_event(ev).unwrap().unwrap();
        let heic = SeedPhoto {
            rel_path: "IMG_1.HEIC",
            left: GREEN,
            right: GREEN,
        };
        let converted = app.seed_photo(&event, heic, true);
        write_preview(&app, ev, converted, &old_format_preview(BLUE));
        let face = faces(&app, ev)
            .into_iter()
            .find(|f| f.1 == converted)
            .unwrap()
            .0;
        let centre = crop_image(&app, &cookie, ev, face)
            .await
            .get_pixel(80, 80)
            .0;
        assert!(close(centre, GREEN), "centre is {centre:?}");

        // An old preview and no source file: 404, and nothing is stored.
        let gone = SeedPhoto {
            rel_path: "gone.png",
            left: RED,
            right: RED,
        };
        let gone = app.seed_photo(&event, gone, false);
        write_preview(&app, ev, gone, &old_format_preview(BLUE));
        std::fs::remove_file(Path::new(&event.photo_dir).join("gone.png")).unwrap();
        let face = faces(&app, ev).into_iter().find(|f| f.1 == gone).unwrap().0;
        assert_eq!(
            crop(&app, &cookie, ev, face).await.status(),
            StatusCode::NOT_FOUND
        );
        let stored = super::crop_path(&app.state.cache_dir(), ev, gone, face);
        assert!(!stored.exists());
    }

    /// Points `link` at the directory `target`: a symlink on Unix, a junction on Windows.
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let out = std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
        }
    }

    /// With an old preview the crop is cut from the source, which is read only inside its
    /// folder: not through `..`, and not through a link that leads out of the folder.
    #[tokio::test]
    async fn a_source_outside_its_folder_is_not_read() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let (ev, _, _) = alpha(&app).await;
        let event = app.state.store.get_event(ev).unwrap().unwrap();
        let cache = app.state.cache_dir();

        let dotdot = SeedPhoto {
            rel_path: "../outside.png",
            left: RED,
            right: RED,
        };
        let dotdot = app.seed_photo(&event, dotdot, false);
        assert!(app.photo_dir("alpha").join("../outside.png").is_file());

        let linked = SeedPhoto {
            rel_path: "sub/x.png",
            left: GREEN,
            right: GREEN,
        };
        let linked = app.seed_photo(&event, linked, false);
        let sub = Path::new(&event.photo_dir).join("sub");
        let elsewhere = app.dir.path().join("elsewhere");
        std::fs::rename(&sub, &elsewhere).unwrap();
        link_dir(&elsewhere, &sub);
        assert!(sub.join("x.png").is_file(), "readable through the link");

        for photo in [dotdot, linked] {
            write_preview(&app, ev, photo, &old_format_preview(GREEN));
            let face = faces(&app, ev)
                .into_iter()
                .find(|f| f.1 == photo)
                .unwrap()
                .0;
            let resp = crop(&app, &cookie, ev, face).await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "photo {photo}");
            let body = crate::testing::body_json(resp).await;
            assert_eq!(body["error"], "not_found", "photo {photo}");
            assert!(!super::crop_path(&cache, ev, photo, face).exists());
        }
    }

    /// Many crops of old previews at once all answer (two photo decodes run at a time).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn many_old_preview_crops_at_once_all_answer() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let (ev, _, _) = alpha(&app).await;
        let event = app.state.store.get_event(ev).unwrap().unwrap();
        let names = ["p1.png", "p2.png", "p3.png", "p4.png", "p5.png", "p6.png"];
        let mut photos = Vec::new();
        for name in names {
            let seed = SeedPhoto {
                rel_path: name,
                left: RED,
                right: GREEN,
            };
            let photo = app.seed_photo(&event, seed, false);
            write_preview(&app, ev, photo, &old_format_preview(GREEN));
            photos.push(photo);
        }
        let wanted: Vec<FaceId> = faces(&app, ev)
            .into_iter()
            .filter(|f| photos.contains(&f.1))
            .map(|f| f.0)
            .collect();
        assert_eq!(wanted.len(), 12);
        let mut set = tokio::task::JoinSet::new();
        for face in wanted {
            let (local, cookie) = (app.local.clone(), cookie.clone());
            set.spawn(async move {
                let req = Request::get(format!("/admin/api/events/{ev}/faces/{face}/crop"))
                    .header(header::COOKIE, cookie)
                    .body(Body::empty())
                    .unwrap();
                call(&local, req).await.status()
            });
        }
        for status in set.join_all().await {
            assert_eq!(status, StatusCode::OK);
        }
    }

    #[tokio::test]
    async fn the_crop_is_cached() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let (ev, (red, photo), _) = alpha(&app).await;
        let cache = app.state.cache_dir();
        let stored = cache
            .join(ev.to_string())
            .join("face")
            .join(format!("{photo}_{red}.jpg"));

        let first = body_bytes(crop(&app, &cookie, ev, red).await).await;
        assert_eq!(std::fs::read(&stored).unwrap(), first.as_ref());

        // The second request serves the stored file as it is.
        let marker = b"stored crop".to_vec();
        std::fs::write(&stored, &marker).unwrap();
        let resp = crop(&app, &cookie, ev, red).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_bytes(resp).await.as_ref(), marker.as_slice());

        // It still answers once the preview is gone.
        let (_, preview) = pf_indexer::cache_paths(&cache, ev, photo);
        std::fs::remove_file(preview).unwrap();
        let resp = crop(&app, &cookie, ev, red).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_bytes(resp).await.as_ref(), marker.as_slice());
    }

    #[tokio::test]
    async fn a_face_of_another_event_is_404() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let (ev, (red, photo), (green, _)) = alpha(&app).await;
        let other = SeedPhoto {
            rel_path: "x.png",
            left: GREEN,
            right: GREEN,
        };
        let beta = app.seed_event("Beta", "pw", &[other]).await.id;
        let theirs = faces(&app, beta)[0].0;

        for (event, face) in [(ev, theirs), (beta, red), (ev, 999_999), (999_999, red)] {
            let resp = crop(&app, &cookie, event, face).await;
            assert_eq!(
                resp.status(),
                StatusCode::NOT_FOUND,
                "event {event} face {face}"
            );
        }
        // Nothing was cut for them.
        assert!(
            !app.state
                .cache_dir()
                .join(beta.to_string())
                .join("face")
                .exists()
        );

        // A face whose preview is missing (and was never cut) is 404 too.
        let (_, preview) = pf_indexer::cache_paths(&app.state.cache_dir(), ev, photo);
        std::fs::remove_file(preview).unwrap();
        assert_eq!(
            crop(&app, &cookie, ev, red).await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            crop(&app, &cookie, ev, green).await.status(),
            StatusCode::NOT_FOUND
        );

        // Owner only: no session, no crop.
        let req = Request::get(format!("/admin/api/events/{ev}/faces/{green}/crop"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            call(&app.local, req).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
}
