//! Walking a photo folder and diffing it against the database.

use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::path::Path;
use std::time::UNIX_EPOCH;

use pf_core::{Error, Result};
use pf_store::{IndexErrorRow, PhotoFile};
use walkdir::{DirEntry, WalkDir};

use crate::{FileEntry, ScanDiff};

/// Every supported, non-hidden image under `dir`, sorted by `rel_path` (forward slashes).
/// Fails only when `dir` itself cannot be read; unreadable subfolders are skipped with a warning.
pub(crate) fn list_files(dir: &Path) -> Result<Vec<FileEntry>> {
    // Surface a missing or unreadable root as an error instead of an empty listing.
    std::fs::read_dir(dir)?;

    let mut files = Vec::new();
    let walker = WalkDir::new(dir)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !is_hidden(e));
    for item in walker {
        let entry = match item {
            Ok(entry) => entry,
            Err(err) if err.depth() == 0 => return Err(walk_error(err)),
            Err(err) => {
                tracing::warn!("skipping unreadable entry in {}: {err}", dir.display());
                continue;
            }
        };
        if !entry.file_type().is_file() || !pf_imaging::is_supported(entry.path()) {
            continue;
        }
        let Some(rel_path) = rel_path(dir, entry.path()) else {
            tracing::warn!(
                "skipping {}: path is not valid Unicode",
                entry.path().display()
            );
            continue;
        };
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                tracing::warn!("skipping {}: {err}", entry.path().display());
                continue;
            }
        };
        files.push(FileEntry {
            rel_path,
            file_size: meta.len(),
            mtime_ms: mtime_ms(&meta),
        });
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(files)
}

/// Classifies the files under `dir` against the indexed photos and the recorded errors.
pub(crate) fn diff(
    dir: &Path,
    known: &[PhotoFile],
    known_errors: &[IndexErrorRow],
) -> Result<ScanDiff> {
    let files = list_files(dir)?;
    let by_path: HashMap<&str, &PhotoFile> =
        known.iter().map(|p| (p.rel_path.as_str(), p)).collect();
    let errors: HashMap<&str, &IndexErrorRow> = known_errors
        .iter()
        .map(|e| (e.rel_path.as_str(), e))
        .collect();

    let mut out = ScanDiff {
        total_files: u32::try_from(files.len()).unwrap_or(u32::MAX),
        ..ScanDiff::default()
    };
    let mut seen = HashSet::with_capacity(files.len());
    for file in files {
        seen.insert(file.rel_path.clone());
        if let Some(photo) = by_path.get(file.rel_path.as_str()) {
            if photo.file_size != file.file_size || photo.mtime_ms != file.mtime_ms {
                out.changed.push((photo.id, file));
            }
        } else if errors
            .get(file.rel_path.as_str())
            .is_some_and(|e| e.file_size == file.file_size && e.mtime_ms == file.mtime_ms)
        {
            out.skipped_known_errors += 1;
        } else {
            out.new.push(file);
        }
    }
    out.missing = known
        .iter()
        .filter(|p| !seen.contains(&p.rel_path))
        .map(|p| p.id)
        .collect();
    Ok(out)
}

/// `rel` (forward slashes) resolved under `dir`, one component at a time.
pub(crate) fn abs_path(dir: &Path, rel: &str) -> std::path::PathBuf {
    let mut path = dir.to_path_buf();
    path.extend(rel.split('/'));
    path
}

fn rel_path(dir: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(dir).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

fn mtime_ms(meta: &Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Dot-files and dot-folders everywhere; on Windows also entries with the hidden attribute
/// (which covers `$RECYCLE.BIN` and `System Volume Information`).
fn is_hidden(entry: &DirEntry) -> bool {
    if entry.file_name().to_string_lossy().starts_with('.') {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        if let Ok(meta) = entry.metadata()
            && meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
        {
            return true;
        }
    }
    false
}

fn walk_error(err: walkdir::Error) -> Error {
    match err.into_io_error() {
        Some(io) => Error::Io(io),
        None => Error::Io(std::io::Error::other("cannot walk folder")),
    }
}
