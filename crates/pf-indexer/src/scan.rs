//! Walking a photo folder and diffing it against the database.

use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use pf_core::sources::resolve;
use pf_core::types::EventId;
use pf_core::{Error, Result};
use pf_store::{IndexErrorRow, PhotoFile};
use walkdir::{DirEntry, WalkDir};

use crate::{FileEntry, ScanDiff};

/// The supported files of a folder, and how much of it could not be read.
pub(crate) struct Listing {
    /// Sorted by `rel_path` (forward slashes).
    pub files: Vec<FileEntry>,
    /// Subfolders or files that could not be read. When non-zero the listing is incomplete:
    /// a photo that is not listed may still exist.
    pub unreadable: u32,
}

/// A diff plus what the run needs beyond the public [`ScanDiff`].
#[derive(Default)]
pub(crate) struct Scanned {
    pub diff: ScanDiff,
    /// Items of the photo folder that could not be read.
    pub unreadable: u32,
    /// Items of the approved uploads folder that could not be read (1 for the folder itself).
    pub unreadable_uploads: u32,
    /// Recorded errors that no longer apply: the file is gone (only when the walk was complete)
    /// or has changed and will be retried.
    pub stale_errors: Vec<String>,
}

/// `skip` relative to `dir`, when `skip` is inside `dir` (compared after resolving both, so
/// `C:\Photos` and `c:/photos/` match).
fn inside(dir: &Path, skip: &Path) -> Option<PathBuf> {
    let dir = std::fs::canonicalize(dir).ok()?;
    let skip = std::fs::canonicalize(skip).ok()?;
    skip.strip_prefix(&dir).ok().map(Path::to_path_buf)
}

impl Listing {
    /// The same files with `prefix` in front of every `rel_path` (order is kept).
    pub fn prefixed(mut self, prefix: &str) -> Self {
        for file in &mut self.files {
            file.rel_path.insert_str(0, prefix);
        }
        self
    }
}

impl Scanned {
    /// `self` and `other` (two disjoint sources) as one result; `self`'s files come first.
    pub fn merge(mut self, other: Scanned) -> Self {
        let (a, b) = (&mut self.diff, other.diff);
        a.new.extend(b.new);
        a.changed.extend(b.changed);
        a.missing.extend(b.missing);
        a.skipped_known_errors += b.skipped_known_errors;
        a.total_files = a.total_files.saturating_add(b.total_files);
        self.unreadable += other.unreadable;
        self.unreadable_uploads += other.unreadable_uploads;
        self.stale_errors.extend(other.stale_errors);
        self
    }
}

/// Every supported, non-hidden image under `dir`, except anything under one of `skip`
/// (PhotoFinder's own cache and uploads, if the owner put the app inside the photo folder).
/// Fails only when `dir` itself cannot be read; unreadable subfolders and files are counted in
/// [`Listing::unreadable`].
pub(crate) fn list_files(dir: &Path, skip: &[&Path]) -> Result<Listing> {
    // Surface a missing or unreadable root as an error instead of an empty listing.
    std::fs::read_dir(dir)?;
    let skip_rel: Vec<PathBuf> = skip.iter().filter_map(|s| inside(dir, s)).collect();

    let mut files = Vec::new();
    let mut unreadable = 0u32;
    let walker = WalkDir::new(dir).into_iter().filter_entry(|e| {
        e.depth() == 0
            || !(is_hidden(e)
                || skip_rel
                    .iter()
                    .any(|s| e.path().strip_prefix(dir).is_ok_and(|r| r.starts_with(s))))
    });
    for item in walker {
        let entry = match item {
            Ok(entry) => entry,
            Err(err) if err.depth() == 0 => return Err(walk_error(err)),
            Err(err) => {
                tracing::warn!("cannot read part of {}: {err}", dir.display());
                unreadable += 1;
                continue;
            }
        };
        if !entry.file_type().is_file() || !pf_imaging::is_supported(entry.path()) {
            continue;
        }
        let Some(rel_path) = rel_path(dir, entry.path()) else {
            // Cannot be stored, so it can never be a known photo either.
            tracing::warn!(
                "skipping {}: path is not valid Unicode",
                entry.path().display()
            );
            continue;
        };
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                tracing::warn!("cannot read {}: {err}", entry.path().display());
                unreadable += 1;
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
    Ok(Listing { files, unreadable })
}

/// Classifies the files under `dir` against the indexed photos and the recorded errors.
/// If part of the folder could not be read, nothing is reported `missing`: an unreadable
/// subfolder must not look like deleted photos.
///
/// A known, unchanged photo for which `redo` returns true (its JPEG copy is gone) is reported
/// `changed`, so it is indexed again. An error row saying this build could not read HEIC is
/// stale once HEIC can be read.
pub(crate) fn diff(
    dir: &Path,
    skip: Option<&Path>,
    known: &[PhotoFile],
    known_errors: &[IndexErrorRow],
    redo: &dyn Fn(&PhotoFile) -> bool,
) -> Result<Scanned> {
    let listing = list_files(dir, skip.as_slice())?;
    let known: Vec<&PhotoFile> = known.iter().collect();
    let known_errors: Vec<&IndexErrorRow> = known_errors.iter().collect();
    Ok(diff_listing(listing, &known, &known_errors, redo))
}

/// [`diff`] of a listing already made. `known` and `known_errors` are those of the listing's
/// own source, with `rel_path`s as the listing has them.
pub(crate) fn diff_listing(
    listing: Listing,
    known: &[&PhotoFile],
    known_errors: &[&IndexErrorRow],
    redo: &dyn Fn(&PhotoFile) -> bool,
) -> Scanned {
    let heic_now = pf_imaging::heic_available();
    let Listing { files, unreadable } = listing;
    let by_path: HashMap<&str, &PhotoFile> =
        known.iter().map(|p| (p.rel_path.as_str(), *p)).collect();
    let errors: HashMap<&str, &IndexErrorRow> = known_errors
        .iter()
        .map(|e| (e.rel_path.as_str(), *e))
        .collect();

    let mut out = ScanDiff {
        total_files: u32::try_from(files.len()).unwrap_or(u32::MAX),
        ..ScanDiff::default()
    };
    let mut stale_errors = Vec::new();
    let mut seen = HashSet::with_capacity(files.len());
    for file in files {
        seen.insert(file.rel_path.clone());
        let error = errors.get(file.rel_path.as_str());
        if let Some(photo) = by_path.get(file.rel_path.as_str()) {
            if photo.file_size != file.file_size || photo.mtime_ms != file.mtime_ms || redo(photo) {
                out.changed.push((photo.id, file));
            }
        } else if let Some(e) = error {
            let retry_heic = heic_now && e.message.contains(pf_imaging::HEIC_UNAVAILABLE);
            if e.file_size == file.file_size && e.mtime_ms == file.mtime_ms && !retry_heic {
                out.skipped_known_errors += 1;
            } else {
                stale_errors.push(file.rel_path.clone());
                out.new.push(file);
            }
        } else {
            out.new.push(file);
        }
    }
    if unreadable == 0 {
        out.missing = known
            .iter()
            .filter(|p| !seen.contains(&p.rel_path))
            .map(|p| p.id)
            .collect();
        stale_errors.extend(
            known_errors
                .iter()
                .filter(|e| !seen.contains(&e.rel_path))
                .map(|e| e.rel_path.clone()),
        );
    }
    Scanned {
        diff: out,
        unreadable,
        unreadable_uploads: 0,
        stale_errors,
    }
}

/// Where a stored photo's file is: its source folder (the photo folder, or the event's approved
/// uploads for a path under `UPLOAD_PREFIX`) and its absolute path.
pub(crate) fn source_path(
    photo_dir: &Path,
    uploads_dir: &Path,
    event: EventId,
    rel_path: &str,
) -> (PathBuf, PathBuf) {
    let (dir, below) = resolve(photo_dir, uploads_dir, event, rel_path);
    let file = abs_path(&dir, below);
    (dir, file)
}

/// `rel` (forward slashes) resolved under `dir`, one component at a time.
pub(crate) fn abs_path(dir: &Path, rel: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    path.extend(rel.split('/'));
    path
}

fn rel_path(dir: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(dir).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

pub(crate) fn mtime_ms(meta: &Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Dot-files and dot-folders everywhere; on Windows also entries with the hidden attribute
/// (which covers `$RECYCLE.BIN` and `System Volume Information`).
fn is_hidden(entry: &DirEntry) -> bool {
    entry.file_name().to_string_lossy().starts_with('.') || has_hidden_attribute(entry)
}

#[cfg(windows)]
fn has_hidden_attribute(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
}

#[cfg(not(windows))]
fn has_hidden_attribute(_entry: &DirEntry) -> bool {
    false
}

fn walk_error(err: walkdir::Error) -> Error {
    match err.into_io_error() {
        Some(io) => Error::Io(io),
        None => Error::Io(std::io::Error::other("cannot walk folder")),
    }
}
