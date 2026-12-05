//! Verification accuracy on LFW `pairs.txt`.

use std::collections::HashMap;
use std::path::Path;

use pf_core::traits::FaceAnalyzer;
use pf_core::types::AnalyzeOpts;
use pf_core::{Error, Result};
use serde::Serialize;

use crate::folder::embed_largest;

/// Thresholds swept by `run_lfw`.
pub const LFW_THRESHOLDS: &str = "0.10:0.60:0.01";

/// One pair from `pairs.txt`; paths are relative to the LFW image folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LfwPair {
    pub a: String,
    pub b: String,
    pub same: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LfwRow {
    pub threshold: f32,
    /// Share of same-person pairs scoring `>= threshold`.
    pub tar: f32,
    /// Share of different-person pairs scoring `>= threshold`.
    pub far: f32,
    /// `(TP + TN) / pairs`.
    pub accuracy: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LfwReport {
    /// Pairs scored (both images have a face).
    pub pairs: usize,
    /// Pairs left out because an image has no face.
    pub skipped: usize,
    /// The threshold with the best accuracy; the lowest one on ties.
    pub best_threshold: f32,
    pub best_accuracy: f32,
    pub rows: Vec<LfwRow>,
}

fn image_path(name: &str, number: &str) -> Result<String> {
    let n: u32 = number
        .parse()
        .map_err(|_| Error::Invalid(format!("bad image number {number:?} for {name}")))?;
    Ok(format!("{name}/{name}_{n:04}.jpg"))
}

/// Parses LFW `pairs.txt`: an optional `folds\tcount` header, then `name\tn1\tn2` (same
/// person) and `name1\tn1\tname2\tn2` (different people). Blank lines are ignored.
pub fn parse_pairs(text: &str) -> Result<Vec<LfwPair>> {
    let mut pairs = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let bad = || Error::Invalid(format!("pairs line {}: {line:?}", i + 1));
        match fields.as_slice() {
            [] => {}
            [a, b] if i == 0 && a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok() => {}
            [name, n1, n2] => pairs.push(LfwPair {
                a: image_path(name, n1).map_err(|_| bad())?,
                b: image_path(name, n2).map_err(|_| bad())?,
                same: true,
            }),
            [name1, n1, name2, n2] => pairs.push(LfwPair {
                a: image_path(name1, n1).map_err(|_| bad())?,
                b: image_path(name2, n2).map_err(|_| bad())?,
                same: false,
            }),
            _ => return Err(bad()),
        }
    }
    Ok(pairs)
}

/// TAR, FAR and accuracy at each threshold for the given same-person and different-person
/// scores. A pair matches when its score is `>= threshold`. On equal accuracy the lowest
/// threshold wins (prefer recall).
pub fn score_pairs(same: &[f32], different: &[f32], thresholds: &[f32]) -> LfwReport {
    let pairs = same.len() + different.len();
    let share = |n: usize, of: usize| if of == 0 { 0.0 } else { n as f32 / of as f32 };
    let mut best: Option<(usize, f32)> = None; // (correct, threshold)
    let rows = thresholds
        .iter()
        .map(|&t| {
            let tp = same.iter().filter(|&&s| s >= t).count();
            let fp = different.iter().filter(|&&s| s >= t).count();
            let correct = tp + (different.len() - fp);
            let better = match best {
                None => true,
                Some((c, bt)) => correct > c || (correct == c && t < bt),
            };
            if better {
                best = Some((correct, t));
            }
            LfwRow {
                threshold: t,
                tar: share(tp, same.len()),
                far: share(fp, different.len()),
                accuracy: share(correct, pairs),
            }
        })
        .collect();
    let (correct, best_threshold) = best.unwrap_or((0, 0.0));
    LfwReport {
        pairs,
        skipped: 0,
        best_threshold,
        best_accuracy: share(correct, pairs),
        rows,
    }
}

/// Scores the pairs in `pairs` (the first `limit` of them, if given) with the largest face
/// of each image (`AnalyzeOpts::SELFIE`), sweeping [`LFW_THRESHOLDS`]. A pair is skipped if
/// either image has no face. Each image is analysed once per run.
pub fn run_lfw(
    analyzer: &dyn FaceAnalyzer,
    lfw_dir: &Path,
    pairs: &Path,
    limit: Option<usize>,
) -> Result<LfwReport> {
    let text = std::fs::read_to_string(pairs)
        .map_err(|e| Error::Invalid(format!("cannot read {}: {e}", pairs.display())))?;
    let mut list = parse_pairs(&text)?;
    if let Some(limit) = limit {
        list.truncate(limit);
    }

    let mut cache: HashMap<String, Option<Vec<f32>>> = HashMap::new();
    let mut embed = |rel: &str| -> Result<Option<Vec<f32>>> {
        if let Some(e) = cache.get(rel) {
            return Ok(e.clone());
        }
        let e = embed_largest(analyzer, &lfw_dir.join(rel), &AnalyzeOpts::SELFIE)?;
        cache.insert(rel.to_string(), e.clone());
        Ok(e)
    };

    let (mut same, mut different, mut skipped) = (Vec::new(), Vec::new(), 0usize);
    for pair in &list {
        let (Some(a), Some(b)) = (embed(&pair.a)?, embed(&pair.b)?) else {
            skipped += 1;
            continue;
        };
        let score: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
        if pair.same {
            same.push(score);
        } else {
            different.push(score);
        }
    }

    let thresholds = crate::parse_thresholds(LFW_THRESHOLDS)?;
    let mut report = score_pairs(&same, &different, &thresholds);
    report.skipped = skipped;
    Ok(report)
}
