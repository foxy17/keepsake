//! Recall and false matches on a labelled photo folder, across thresholds.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use pf_core::traits::FaceAnalyzer;
use pf_core::types::{AnalyzeOpts, AnalyzedFace, FaceId, PhotoId};
use pf_core::{Error, Result};
use pf_search::{EventIndex, PhotoMatch};
use serde::Serialize;

use crate::labels::{load_labels, photo_key};

/// Means over the people whose selfie has a face, at one threshold.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ThresholdRow {
    pub threshold: f32,
    /// Mean of `|returned ∩ labelled| / |labelled|` with plain search.
    pub recall: f32,
    /// The same with `search_expanded`.
    pub recall_expanded: f32,
    /// Mean of `|returned − labelled|` with plain search.
    pub false_matches: f32,
    /// The same with `search_expanded`.
    pub false_matches_expanded: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FolderReport {
    /// Supported image files found under the photos folder, readable or not.
    pub photos: usize,
    /// Faces found in the readable ones.
    pub faces: usize,
    /// People whose selfie has a face (the ones the means are over).
    pub people: usize,
    /// Names of people whose selfie has no face.
    pub no_face_selfies: Vec<String>,
    /// Photos (keys relative to the photos folder) that could not be decoded. They are
    /// skipped, as the app's indexer skips them; a labelled one counts as a miss.
    pub unreadable: Vec<String>,
    pub rows: Vec<ThresholdRow>,
}

/// Every supported image under `dir` (recursively), as `(key, path)` sorted by key, where
/// the key is the path relative to `dir` with forward slashes.
pub(crate) fn list_photos(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    if !dir.is_dir() {
        return Err(Error::Invalid(format!(
            "photos folder not found: {}",
            dir.display()
        )));
    }
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(dir).sort_by_file_name() {
        let entry = entry.map_err(|e| Error::Io(e.into()))?;
        let path = entry.path();
        if !entry.file_type().is_file() || !pf_imaging::is_supported(path) {
            continue;
        }
        let rel = path.strip_prefix(dir).unwrap_or(path);
        out.push((photo_key(&rel.to_string_lossy()), path.to_path_buf()));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// The embedding of the face with the largest bbox, if any.
pub(crate) fn largest_face(faces: Vec<AnalyzedFace>) -> Option<Vec<f32>> {
    faces
        .into_iter()
        .max_by(|a, b| (a.bbox.w * a.bbox.h).total_cmp(&(b.bbox.w * b.bbox.h)))
        .map(|f| f.embedding)
}

/// Loads `path` and returns the largest face's embedding, analysed with `opts`.
pub(crate) fn embed_largest(
    analyzer: &dyn FaceAnalyzer,
    path: &Path,
    opts: &AnalyzeOpts,
) -> Result<Option<Vec<f32>>> {
    let img = pf_imaging::load_oriented(path)?;
    Ok(largest_face(analyzer.analyze(&img, opts)?))
}

/// One person with a usable selfie.
struct Query {
    embedding: Vec<f32>,
    labelled: HashSet<PhotoId>,
}

/// Indexes every supported photo under `photos` with `AnalyzeOpts::INDEX`, analyses each
/// person's selfie with `AnalyzeOpts::SELFIE` (largest face), and reports mean recall and
/// false matches per threshold, for plain and expanded search.
///
/// A labelled photo that is not a supported image under `photos` is an error naming it.
/// A photo that cannot be decoded is reported on stderr, listed in `unreadable` and skipped.
/// People whose selfie has no face are listed in `no_face_selfies` and left out of the means.
pub fn run_folder(
    analyzer: &dyn FaceAnalyzer,
    photos: &Path,
    labels: &Path,
    thresholds: &[f32],
) -> Result<FolderReport> {
    let labels_doc = load_labels(labels)?;
    let files = list_photos(photos)?;
    let ids: HashMap<&str, PhotoId> = files
        .iter()
        .enumerate()
        .map(|(i, (key, _))| (key.as_str(), i as PhotoId))
        .collect();

    // Resolve every label before the (slow) indexing pass.
    let mut labelled_sets = Vec::with_capacity(labels_doc.people.len());
    for person in &labels_doc.people {
        let mut set = HashSet::new();
        for rel in &person.photos {
            let key = photo_key(rel);
            let id = ids.get(key.as_str()).ok_or_else(|| {
                Error::Invalid(format!(
                    "labelled photo of {} not found under {}: {rel}",
                    person.name,
                    photos.display()
                ))
            })?;
            set.insert(*id);
        }
        labelled_sets.push(set);
    }

    // Selfies next, so a bad selfie also fails before the indexing pass.
    let labels_dir = labels.parent().unwrap_or(Path::new("."));
    let mut queries = Vec::new();
    let mut no_face_selfies = Vec::new();
    for (person, labelled) in labels_doc.people.iter().zip(labelled_sets) {
        let selfie = labels_dir.join(&person.selfie);
        match embed_largest(analyzer, &selfie, &AnalyzeOpts::SELFIE)? {
            Some(embedding) => queries.push(Query {
                embedding,
                labelled,
            }),
            None => no_face_selfies.push(person.name.clone()),
        }
    }

    let mut index = EventIndex::new();
    let mut faces = 0usize;
    let mut unreadable = Vec::new();
    for (i, (key, path)) in files.iter().enumerate() {
        let img = match pf_imaging::load_oriented(path) {
            Ok(img) => img,
            Err(e) => {
                eprintln!("skipping unreadable photo: {e}");
                unreadable.push(key.clone());
                continue;
            }
        };
        for face in analyzer.analyze(&img, &AnalyzeOpts::INDEX)? {
            index.push(faces as FaceId, i as PhotoId, &face.embedding);
            faces += 1;
        }
    }

    let rows = thresholds
        .iter()
        .map(|&t| threshold_row(&index, &queries, t))
        .collect();
    Ok(FolderReport {
        photos: files.len(),
        faces,
        people: queries.len(),
        no_face_selfies,
        unreadable,
        rows,
    })
}

fn threshold_row(index: &EventIndex, queries: &[Query], threshold: f32) -> ThresholdRow {
    let mut plain = Means::default();
    let mut expanded = Means::default();
    for q in queries {
        plain.add(&index.search(&q.embedding, threshold), &q.labelled);
        expanded.add(&index.search_expanded(&q.embedding, threshold), &q.labelled);
    }
    ThresholdRow {
        threshold,
        recall: plain.recall(),
        recall_expanded: expanded.recall(),
        false_matches: plain.false_matches(),
        false_matches_expanded: expanded.false_matches(),
    }
}

/// Running sums for the per-person means. People with no labelled photos have no recall,
/// so they count towards false matches only.
#[derive(Default)]
struct Means {
    recall_sum: f64,
    recall_n: usize,
    false_sum: f64,
    false_n: usize,
}

impl Means {
    fn add(&mut self, returned: &[PhotoMatch], labelled: &HashSet<PhotoId>) {
        let hits = returned
            .iter()
            .filter(|m| labelled.contains(&m.photo_id))
            .count();
        if !labelled.is_empty() {
            self.recall_sum += hits as f64 / labelled.len() as f64;
            self.recall_n += 1;
        }
        self.false_sum += (returned.len() - hits) as f64;
        self.false_n += 1;
    }

    fn recall(&self) -> f32 {
        mean(self.recall_sum, self.recall_n)
    }

    fn false_matches(&self) -> f32 {
        mean(self.false_sum, self.false_n)
    }
}

fn mean(sum: f64, n: usize) -> f32 {
    if n == 0 { 0.0 } else { (sum / n as f64) as f32 }
}
