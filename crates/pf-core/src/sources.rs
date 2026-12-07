//! Where a stored photo's file lives: the event's photo folder, or the approved guest uploads.

use std::path::{Path, PathBuf};

use crate::config::UPLOAD_PREFIX;
use crate::types::EventId;

/// `<data>/uploads/<event>/pending`: uploads waiting for the owner, and their thumbnails.
pub fn pending_dir(uploads_dir: &Path, event: EventId) -> PathBuf {
    uploads_dir.join(event.to_string()).join("pending")
}

/// `<data>/uploads/<event>/approved`: approved uploads, one folder per guest.
pub fn approved_dir(uploads_dir: &Path, event: EventId) -> PathBuf {
    uploads_dir.join(event.to_string()).join("approved")
}

/// The folder a stored `rel_path` lives under and its path below that folder: the approved
/// uploads folder for a path that starts with `UPLOAD_PREFIX`, else `photo_dir`.
pub fn resolve<'a>(
    photo_dir: &Path,
    uploads_dir: &Path,
    event: EventId,
    rel_path: &'a str,
) -> (PathBuf, &'a str) {
    match rel_path.strip_prefix(UPLOAD_PREFIX) {
        Some(below) => (approved_dir(uploads_dir, event), below),
        None => (photo_dir.to_path_buf(), rel_path),
    }
}

/// True for the stored path of an approved guest upload.
pub fn is_upload(rel_path: &str) -> bool {
    rel_path.starts_with(UPLOAD_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_paths_resolve_to_the_approved_folder() {
        let (p, u) = (Path::new("P"), Path::new("U"));
        assert_eq!(resolve(p, u, 7, "a/b.jpg"), (PathBuf::from("P"), "a/b.jpg"));
        assert_eq!(
            resolve(p, u, 7, ".keepsake-uploads/3-asha/9-x.jpg"),
            (u.join("7").join("approved"), "3-asha/9-x.jpg")
        );
        assert!(!is_upload("a/b.jpg"));
        assert!(is_upload(".keepsake-uploads/3-asha/9-x.jpg"));
        assert_eq!(pending_dir(u, 7), u.join("7").join("pending"));
        assert_eq!(approved_dir(u, 7), u.join("7").join("approved"));
    }
}
