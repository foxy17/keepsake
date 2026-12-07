//! Model files on disk: presence check and verified download.

use std::path::Path;

use pf_core::Result;
use pf_core::api::DetectorModel;
use pf_core::fetch::download_verified;
use pf_core::models::{EXTRA, RemoteFile, required};

fn present(dir: &Path, file: &RemoteFile) -> bool {
    std::fs::metadata(dir.join(file.name))
        .is_ok_and(|m| m.is_file() && file.size.is_none_or(|size| m.len() == size))
}

/// True if every model `detector` needs is in `dir` with the expected size.
pub fn models_present(dir: &Path, detector: DetectorModel) -> bool {
    required(detector).iter().all(|f| present(dir, f))
}

/// Downloads (and verifies) any missing model into `dir`. Files already present are left alone
/// and produce no progress calls. `progress` gets `(file name, bytes done, total if known)`.
pub fn ensure_models(
    dir: &Path,
    detector: DetectorModel,
    progress: &mut dyn FnMut(&str, u64, Option<u64>),
) -> Result<()> {
    for file in required(detector) {
        download_verified(file, dir, &mut |done, total| {
            progress(file.name, done, total)
        })?;
    }
    Ok(())
}

/// True if every extra model (`pf_core::models::EXTRA`) is in `dir` with the expected size.
pub fn extras_present(dir: &Path) -> bool {
    EXTRA.iter().all(|f| present(dir, f))
}

/// Downloads (and verifies) any missing extra model into `dir`, like [`ensure_models`].
pub fn ensure_extras(dir: &Path, progress: &mut dyn FnMut(&str, u64, Option<u64>)) -> Result<()> {
    for file in EXTRA {
        download_verified(file, dir, &mut |done, total| {
            progress(file.name, done, total)
        })?;
    }
    Ok(())
}
