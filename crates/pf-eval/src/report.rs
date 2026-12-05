//! Plain-text tables for the terminal and the JSON written to `--out`.

use std::fmt::Write as _;
use std::path::Path;

use pf_core::{Error, Result};
use serde::Serialize;

use crate::{FolderReport, LfwReport, SpeedReport};

/// What `eval folder --out` writes.
#[derive(Clone, Debug, Serialize)]
pub struct FolderOutput {
    /// The provider whose embeddings produced `report` (the last engine loaded).
    pub provider: String,
    pub report: FolderReport,
    pub speed: Vec<SpeedReport>,
}

/// One LFW run on one provider.
#[derive(Clone, Debug, Serialize)]
pub struct LfwRun {
    pub provider: String,
    pub report: LfwReport,
}

/// What `eval lfw --out` writes.
#[derive(Clone, Debug, Serialize)]
pub struct LfwOutput {
    pub runs: Vec<LfwRun>,
}

/// Writes `value` as pretty JSON, creating the parent folder if needed.
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(value)
        .map_err(|e| Error::Invalid(format!("cannot serialize report: {e}")))?;
    std::fs::write(path, json)?;
    Ok(())
}

pub fn folder_table(r: &FolderReport) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "{} photos, {} faces, {} people evaluated",
        r.photos, r.faces, r.people
    );
    if !r.no_face_selfies.is_empty() {
        let _ = writeln!(
            s,
            "no face in the selfie of: {}",
            r.no_face_selfies.join(", ")
        );
    }
    if !r.unreadable.is_empty() {
        const SHOWN: usize = 10;
        let shown = r.unreadable.len().min(SHOWN);
        let more = r.unreadable.len() - shown;
        let _ = writeln!(
            s,
            "{} unreadable photos skipped (labelled ones count as misses): {}{}",
            r.unreadable.len(),
            r.unreadable[..shown].join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        );
    }
    let _ = writeln!(
        s,
        "{:>9}  {:>7}  {:>11}  {:>13}  {:>15}",
        "threshold", "recall", "recall+exp", "false matches", "false (+exp)"
    );
    for row in &r.rows {
        let _ = writeln!(
            s,
            "{:>9.2}  {:>7.3}  {:>11.3}  {:>13.2}  {:>15.2}",
            row.threshold,
            row.recall,
            row.recall_expanded,
            row.false_matches,
            row.false_matches_expanded
        );
    }
    s
}

pub fn lfw_table(provider: &str, r: &LfwReport) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "LFW on {provider}: {} pairs scored, {} skipped (no face)",
        r.pairs, r.skipped
    );
    let _ = writeln!(
        s,
        "best accuracy {:.4} at {:.2}, threshold chosen on the same pairs (optimistic)",
        r.best_accuracy, r.best_threshold
    );
    let lowest = r.rows.iter().map(|x| x.threshold).reduce(f32::min);
    let highest = r.rows.iter().map(|x| x.threshold).reduce(f32::max);
    if let (Some(lo), Some(hi)) = (lowest, highest)
        && (r.best_threshold == lo || r.best_threshold == hi)
    {
        let _ = writeln!(
            s,
            "warning: the best threshold is on the edge of the sweep ({lo:.2} to {hi:.2}); the true optimum may lie outside it"
        );
    }
    let _ = writeln!(
        s,
        "{:>9}  {:>7}  {:>7}  {:>8}",
        "threshold", "TAR", "FAR", "accuracy"
    );
    for row in &r.rows {
        let _ = writeln!(
            s,
            "{:>9.2}  {:>7.4}  {:>7.4}  {:>8.4}",
            row.threshold, row.tar, row.far, row.accuracy
        );
    }
    s
}

pub fn speed_table(rows: &[SpeedReport]) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "{:<9}  {:>6}  {:>6}  {:>9}  {:>9}  {:>13}  {:>10}",
        "provider", "photos", "faces", "decode ms", "detect ms", "embed ms/face", "photos/sec"
    );
    for r in rows {
        let _ = writeln!(
            s,
            "{:<9}  {:>6}  {:>6}  {:>9.1}  {:>9.1}  {:>13.1}  {:>10.2}",
            r.provider,
            r.photos,
            r.faces,
            r.decode_ms,
            r.detect_ms,
            r.embed_ms_per_face,
            r.photos_per_sec
        );
    }
    s
}
