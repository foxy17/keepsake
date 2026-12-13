//! The one way a guest route opens a photo's downloadable file (single download and zip):
//! [`open_original`] for the file in the event folder (or, for an approved guest upload, in the
//! approved uploads folder of the data folder), [`open_converted`] for the JPEG copy of a
//! converted (HEIC) photo in the data folder. A converted photo is only ever served through
//! [`open_converted`], so its HEIC source never leaves the server.
//!
//! A stored `rel_path` is checked lexically, but links and junctions inside the event folder can
//! point anywhere and can change after indexing. [`open_under`] therefore resolves the folder
//! and the file's path through every link, requires the result to be inside the resolved
//! folder, opens the resolved path, and checks that the handle is a regular file and is still
//! the file found at that path. Callers stream from the returned handle, never from a path.
//!
//! The copy's path is built from numeric ids only (`<event>/full/<photo>.jpg`) and checked
//! against the cache root, not against its `full` folder, so a `full` folder that is itself a
//! link out of the cache is refused. The server never puts links in the cache, so the copy must
//! also resolve to exactly that path: a link to another event's copy is refused too.
//!
//! std has no open-beneath-a-folder call, so a link swapped between the resolve and the open
//! is caught by checks made after the open: on Linux, the handle's real path (`/proc/self/fd`)
//! must be inside the folder; everywhere, the resolved path must still resolve to itself and
//! name the same file as the handle (device and inode on Unix; size and times on Windows).

use std::fs::{File, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use pf_core::types::{EventId, PhotoId};

/// An original opened for reading, with its length and modification time at open.
pub(super) struct Opened {
    pub file: tokio::fs::File,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

/// Opens `<folder>/<rel_path>` if, with every link resolved, it is a regular file inside
/// `folder`: the event's photo folder, or the approved uploads folder for an upload (callers
/// get both from `pf_core::sources::resolve`).
///
/// `ErrorKind::InvalidInput` when `rel_path` itself could leave the folder (`..`, a root or a
/// drive prefix); any other error when the file is missing, unreadable, not a regular file,
/// resolves outside the folder, or holds HEIC content.
///
/// HEIC is only ever served as its JPEG copy. A photo indexed as a plain image whose file was
/// later replaced by a HEIC (not yet rescanned) still has `converted = false`, so the content
/// is sniffed here, on the opened handle, which is then rewound for the caller.
pub(super) async fn open_original(folder: &Path, rel_path: &str) -> io::Result<Opened> {
    let mut opened = open_under(folder.to_path_buf(), rel_path.to_owned(), Exact::No).await?;
    if is_heic(&mut opened.file).await? {
        tracing::warn!("{rel_path:?} not served: its content is HEIC");
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "HEIC content is served only as its JPEG copy",
        ));
    }
    Ok(opened)
}

/// Bytes read from the start of an original to look for a HEIC `ftyp` box. Real ones are a few
/// dozen bytes.
const SNIFF_LEN: usize = 4096;

/// Whether `file` starts with a HEIC `ftyp` box. Leaves the handle at the start.
async fn is_heic(file: &mut tokio::fs::File) -> io::Result<bool> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut head = vec![0u8; SNIFF_LEN];
    let mut filled = 0;
    while filled < head.len() {
        match file.read(&mut head[filled..]).await? {
            0 => break,
            n => filled += n,
        }
    }
    file.seek(io::SeekFrom::Start(0)).await?;
    Ok(pf_imaging::sniff_heic(&head[..filled]))
}

/// Opens the JPEG copy of converted photo `photo` of `event`
/// (`pf_indexer::full_copy_path`) if, with every link resolved, it is a regular file at exactly
/// that path inside `cache_dir`. Any error means "not served" (missing, a link, unreadable).
pub(super) async fn open_converted(
    cache_dir: &Path,
    event: EventId,
    photo: PhotoId,
) -> io::Result<Opened> {
    // Relative to the cache root, so the root is what every containment check runs against.
    let rel = pf_indexer::full_copy_path(Path::new(""), event, photo);
    let rel = rel.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
    open_under(cache_dir.to_path_buf(), rel, Exact::Yes).await
}

/// Whether the file must resolve to exactly `<folder>/<rel_path>` (no links on the way).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exact {
    Yes,
    No,
}

/// Opens `<folder>/<rel_path>` with the checks from the module docs, off the async runtime.
async fn open_under(folder: PathBuf, rel_path: String, exact: Exact) -> io::Result<Opened> {
    if !super::is_inside(&rel_path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let rel = rel_path.clone();
    let (file, meta) = tokio::task::spawn_blocking(move || open_inside(&folder, &rel, exact))
        .await
        .map_err(io::Error::other)?
        .inspect_err(|e| {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!("{rel_path:?} not served: {e}");
            }
        })?;
    Ok(Opened {
        file: tokio::fs::File::from_std(file),
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// Blocking: [`resolve_inside`], open, then the after-open checks from the module docs.
pub fn open_inside(folder: &Path, rel_path: &str, exact: Exact) -> io::Result<(File, Metadata)> {
    let (root, resolved) = resolve_inside(folder, rel_path, exact)?;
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
/// path is not strictly inside the resolved folder (or, with [`Exact::Yes`], is not exactly
/// the resolved folder joined with `rel_path`).
///
/// Both sides come from `canonicalize`, so they share one form (on Windows the `\\?\` verbatim
/// prefix) and compare component by component.
fn resolve_inside(folder: &Path, rel_path: &str, exact: Exact) -> io::Result<(PathBuf, PathBuf)> {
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
    let resolved = std::fs::canonicalize(&candidate)?;
    if !is_below(&resolved, &root) || (exact == Exact::Yes && resolved != candidate) {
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
        "resolves outside its folder",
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
        let (root, resolved) = resolve_inside(&photos, "sub/a.png", Exact::No).unwrap();
        assert_eq!(root, std::fs::canonicalize(&photos).unwrap());
        assert!(is_below(&resolved, &root), "{resolved:?}");
        let (file, meta) = open_inside(&photos, "sub/a.png", Exact::No).unwrap();
        assert_eq!(meta.len(), 6);
        drop(file);
        // The folder itself reached through a link is fine: only the resolved paths matter.
        let alias = photos.parent().unwrap().join("alias");
        link_dir(&photos, &alias);
        assert_eq!(
            open_inside(&alias, "sub/a.png", Exact::No).unwrap().1.len(),
            6
        );
    }

    #[test]
    fn lexical_escapes_are_invalid_input() {
        let (_dir, photos, _) = layout();
        for bad in ["../outside/secret.png", "sub/../../outside/secret.png", ""] {
            let err = resolve_inside(&photos, bad, Exact::No).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
    }

    #[test]
    fn a_linked_folder_pointing_outside_is_refused() {
        let (_dir, photos, outside) = layout();
        link_dir(&outside, &photos.join("linked"));
        assert!(photos.join("linked").join("secret.png").is_file());
        let err = resolve_inside(&photos, "linked/secret.png", Exact::No).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(open_inside(&photos, "linked/secret.png", Exact::No).is_err());
        // A link to the folder itself or above it is refused too.
        link_dir(&photos, &photos.join("self"));
        assert!(resolve_inside(&photos, "self", Exact::No).is_err());
    }

    #[test]
    fn a_link_that_stays_inside_is_followed() {
        let (_dir, photos, _) = layout();
        link_dir(&photos.join("sub"), &photos.join("alias"));
        let (_, meta) = open_inside(&photos, "alias/a.png", Exact::No).unwrap();
        assert_eq!(meta.len(), 6);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_symlink_pointing_outside_is_refused() {
        let (_dir, photos, outside) = layout();
        std::os::unix::fs::symlink(outside.join("secret.png"), photos.join("evil.png")).unwrap();
        assert!(resolve_inside(&photos, "evil.png", Exact::No).is_err());
        assert!(open_inside(&photos, "evil.png", Exact::No).is_err());
    }

    /// `dir/cache` with event 3's copy of photo 7, a second event's copy, and `dir/outside`
    /// holding a file of the same name.
    fn cache_layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let outside = dir.path().join("outside");
        for (event, body) in [(3, b"copy".as_slice()), (4, b"other".as_slice())] {
            let full = pf_indexer::full_copy_path(&cache, event, 7);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, body).unwrap();
        }
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("7.jpg"), b"secret").unwrap();
        (dir, cache, outside)
    }

    async fn read(opened: Opened) -> Vec<u8> {
        use tokio::io::AsyncReadExt;
        let mut out = Vec::new();
        let mut file = opened.file;
        file.read_to_end(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn open_converted_opens_the_copy() {
        let (_dir, cache, _) = cache_layout();
        let opened = open_converted(&cache, 3, 7).await.unwrap();
        assert_eq!(opened.len, 4);
        assert_eq!(read(opened).await, b"copy");
        let err = open_converted(&cache, 3, 8).await.err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        let gone = tempfile::tempdir().unwrap().path().join("no-cache");
        assert!(open_converted(&gone, 3, 7).await.is_err());
    }

    #[tokio::test]
    async fn open_converted_refuses_a_link_out_of_the_cache() {
        let (_dir, cache, outside) = cache_layout();
        let full = pf_indexer::full_copy_path(&cache, 3, 7);
        let full_dir = full.parent().unwrap();
        std::fs::remove_dir_all(full_dir).unwrap();
        link_dir(&outside, full_dir);
        assert_eq!(std::fs::read(&full).unwrap(), b"secret");
        let err = open_converted(&cache, 3, 7).await.err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[tokio::test]
    async fn open_converted_refuses_a_link_to_another_events_copy() {
        let (_dir, cache, _) = cache_layout();
        let full = pf_indexer::full_copy_path(&cache, 3, 7);
        let full_dir = full.parent().unwrap();
        std::fs::remove_dir_all(full_dir).unwrap();
        let other = pf_indexer::full_copy_path(&cache, 4, 7);
        link_dir(other.parent().unwrap(), full_dir);
        assert_eq!(std::fs::read(&full).unwrap(), b"other");
        assert!(open_converted(&cache, 3, 7).await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn open_converted_refuses_a_file_symlink() {
        let (_dir, cache, outside) = cache_layout();
        let full = pf_indexer::full_copy_path(&cache, 3, 7);
        std::fs::remove_file(&full).unwrap();
        std::os::unix::fs::symlink(outside.join("7.jpg"), &full).unwrap();
        assert!(open_converted(&cache, 3, 7).await.is_err());
    }

    #[test]
    fn missing_files_and_folders_are_not_found() {
        let (_dir, photos, _) = layout();
        let err = open_inside(&photos, "sub/gone.png", Exact::No).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(open_inside(&photos, "sub", Exact::No).is_err());
    }
}
