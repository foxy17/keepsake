//! The one way a guest route opens a photo's original file (single download and zip).
//!
//! A stored `rel_path` is checked lexically, but links and junctions inside the event folder can
//! point anywhere and can change after indexing. [`open_original`] therefore resolves the event
//! folder and the photo's path through every link, requires the result to be inside the
//! resolved folder, opens the resolved path, and checks that the handle is a regular file and
//! is still the file found at that path. Callers stream from the returned handle, never from a
//! path.
//!
//! std has no open-beneath-a-folder call, so a link swapped between the resolve and the open
//! is caught by checks made after the open: on Linux, the handle's real path (`/proc/self/fd`)
//! must be inside the folder; everywhere, the resolved path must still resolve to itself and
//! name the same file as the handle (device and inode on Unix; size and times on Windows).

use std::fs::{File, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// An original opened for reading, with its length and modification time at open.
pub(super) struct Opened {
    pub file: tokio::fs::File,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

/// Opens `<photo_dir>/<rel_path>` if, with every link resolved, it is a regular file inside
/// `photo_dir`.
///
/// `ErrorKind::InvalidInput` when `rel_path` itself could leave the folder (`..`, a root or a
/// drive prefix); any other error when the file is missing, unreadable, not a regular file or
/// resolves outside the folder.
pub(super) async fn open_original(photo_dir: &str, rel_path: &str) -> io::Result<Opened> {
    if !super::is_inside(rel_path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (folder, rel) = (PathBuf::from(photo_dir), rel_path.to_owned());
    let (file, meta) = tokio::task::spawn_blocking(move || open_inside(&folder, &rel))
        .await
        .map_err(io::Error::other)?
        .inspect_err(|e| {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!("original {rel_path:?} not served: {e}");
            }
        })?;
    Ok(Opened {
        file: tokio::fs::File::from_std(file),
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// Blocking: [`resolve_inside`], open, then the after-open checks from the module docs.
fn open_inside(folder: &Path, rel_path: &str) -> io::Result<(File, Metadata)> {
    let (root, resolved) = resolve_inside(folder, rel_path)?;
    let file = File::open(&resolved)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    if let Some(real) = handle_path(&file)
        && !is_below(&real, &root)
    {
        return Err(outside());
    }
    if std::fs::canonicalize(&resolved)? != resolved
        || !same_file(&meta, &std::fs::metadata(&resolved)?)
    {
        return Err(outside());
    }
    Ok((file, meta))
}

/// The resolved `folder` and the resolved `<folder>/<rel_path>`. `Err` when `rel_path` is not
/// a plain relative path (`InvalidInput`), when either does not exist, or when the resolved
/// path is not strictly inside the resolved folder.
///
/// Both sides come from `canonicalize`, so they share one form (on Windows the `\\?\` verbatim
/// prefix) and compare component by component.
fn resolve_inside(folder: &Path, rel_path: &str) -> io::Result<(PathBuf, PathBuf)> {
    if !super::is_inside(rel_path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let root = std::fs::canonicalize(folder)?;
    // Push components one by one: a verbatim (`\\?\`) root does not accept `/` separators.
    let mut candidate = root.clone();
    for part in Path::new(rel_path).components() {
        if let Component::Normal(part) = part {
            candidate.push(part);
        }
    }
    let resolved = std::fs::canonicalize(candidate)?;
    if !is_below(&resolved, &root) {
        return Err(outside());
    }
    Ok((root, resolved))
}

/// True when `path` is inside `root` and is not `root` itself.
fn is_below(path: &Path, root: &Path) -> bool {
    path != root && path.starts_with(root)
}

fn outside() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "resolves outside the event folder",
    )
}

/// Where the open handle really is, when the platform says cheaply (Linux: `/proc/self/fd`).
#[cfg(target_os = "linux")]
fn handle_path(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

#[cfg(not(target_os = "linux"))]
fn handle_path(_file: &File) -> Option<PathBuf> {
    None
}

/// Best effort: do the handle's metadata and the path's metadata describe the same file?
#[cfg(unix)]
fn same_file(handle: &Metadata, path: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (handle.dev(), handle.ino()) == (path.dev(), path.ino())
}

#[cfg(windows)]
fn same_file(handle: &Metadata, path: &Metadata) -> bool {
    // The volume serial number and file index are not stable in std yet.
    use std::os::windows::fs::MetadataExt;
    let id = |m: &Metadata| (m.file_size(), m.creation_time(), m.last_write_time());
    id(handle) == id(path)
}

#[cfg(not(any(unix, windows)))]
fn same_file(handle: &Metadata, path: &Metadata) -> bool {
    (handle.len(), handle.modified().ok()) == (path.len(), path.modified().ok())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Makes `link` point at the directory `target`: a symlink on Unix, a directory junction on
    /// Windows (`mklink /J` needs no special privilege, unlike a symlink).
    pub(in crate::guest) fn link_dir(target: &Path, link: &Path) {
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
            assert!(out.status.success(), "mklink /J failed: {out:?}");
        }
    }

    /// `folder/photos` (with `sub/a.png`) and a sibling `folder/outside/secret.png`.
    fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let photos = dir.path().join("photos");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(photos.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(photos.join("sub").join("a.png"), b"inside").unwrap();
        std::fs::write(outside.join("secret.png"), b"secret").unwrap();
        (dir, photos, outside)
    }

    #[test]
    fn nested_paths_resolve_inside_the_folder() {
        let (_dir, photos, _) = layout();
        let (root, resolved) = resolve_inside(&photos, "sub/a.png").unwrap();
        assert_eq!(root, std::fs::canonicalize(&photos).unwrap());
        assert!(is_below(&resolved, &root), "{resolved:?}");
        let (file, meta) = open_inside(&photos, "sub/a.png").unwrap();
        assert_eq!(meta.len(), 6);
        drop(file);
        // The folder itself reached through a link is fine: only the resolved paths matter.
        let alias = photos.parent().unwrap().join("alias");
        link_dir(&photos, &alias);
        assert_eq!(open_inside(&alias, "sub/a.png").unwrap().1.len(), 6);
    }

    #[test]
    fn lexical_escapes_are_invalid_input() {
        let (_dir, photos, _) = layout();
        for bad in ["../outside/secret.png", "sub/../../outside/secret.png", ""] {
            let err = resolve_inside(&photos, bad).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
    }

    #[test]
    fn a_linked_folder_pointing_outside_is_refused() {
        let (_dir, photos, outside) = layout();
        link_dir(&outside, &photos.join("linked"));
        assert!(photos.join("linked").join("secret.png").is_file());
        let err = resolve_inside(&photos, "linked/secret.png").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(open_inside(&photos, "linked/secret.png").is_err());
        // A link to the folder itself or above it is refused too.
        link_dir(&photos, &photos.join("self"));
        assert!(resolve_inside(&photos, "self").is_err());
    }

    #[test]
    fn a_link_that_stays_inside_is_followed() {
        let (_dir, photos, _) = layout();
        link_dir(&photos.join("sub"), &photos.join("alias"));
        let (_, meta) = open_inside(&photos, "alias/a.png").unwrap();
        assert_eq!(meta.len(), 6);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_symlink_pointing_outside_is_refused() {
        let (_dir, photos, outside) = layout();
        std::os::unix::fs::symlink(outside.join("secret.png"), photos.join("evil.png")).unwrap();
        assert!(resolve_inside(&photos, "evil.png").is_err());
        assert!(open_inside(&photos, "evil.png").is_err());
    }

    #[test]
    fn missing_files_and_folders_are_not_found() {
        let (_dir, photos, _) = layout();
        let err = open_inside(&photos, "sub/gone.png").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(open_inside(&photos, "sub").is_err());
    }
}
