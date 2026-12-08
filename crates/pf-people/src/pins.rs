//! The owner's corrections (pins) finding their faces again after re-indexing.
//!
//! A pin remembers a face by its photo's path and its embedding, because face ids change when a
//! photo is re-indexed. It names the face of that photo that looks most like the remembered one.

use std::collections::{HashMap, HashSet};

use pf_core::config::{PIN_MOVED_COSINE_MIN, PIN_REATTACH_MIN};
use pf_core::types::FaceId;

use crate::PersonKey;
use crate::knn::{emb_dot, emb_unit};

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub person: PersonKey,
    pub is: bool,
    pub rel_path: String,
    pub embedding: Vec<f32>,
}

/// For each pin the face it names now: the face of the photo at `rel_path` with the highest cosine to
/// the pin's embedding, when that is at least PIN_REATTACH_MIN. `faces` is `(id, rel_path, embedding)`.
///
/// On equal cosines the lower face id wins.
///
/// When no face of the event has the pin's `rel_path` any more (the photo was renamed or moved, or
/// deleted), the pin looks at every face of the event instead, for the same picture under another
/// name: only at `PIN_MOVED_COSINE_MIN` or more, so a look-alike never takes it. Among pins of one
/// person and kind (`is` or `is_not`) those pins are matched one to one: a face already named by
/// such a pin whose photo is still there is skipped, and each face goes to at most one of them,
/// best cosine first (ties: lower face id, then the earlier pin). Pins of different people or
/// kinds may name the same face, as a split's "is not" and "is" pins do.
pub fn resolve_pins(pins: &[Pin], faces: &[(FaceId, &str, &[f32])]) -> Vec<Option<FaceId>> {
    let mut by_path: HashMap<&str, Vec<(FaceId, Vec<f32>)>> = HashMap::new();
    for &(id, path, emb) in faces {
        by_path.entry(path).or_default().push((id, emb_unit(emb)));
    }
    let mut out: Vec<Option<FaceId>> = Vec::with_capacity(pins.len());
    let mut lost: Vec<usize> = Vec::new();
    for (i, pin) in pins.iter().enumerate() {
        let Some(candidates) = by_path.get(pin.rel_path.as_str()) else {
            out.push(None);
            lost.push(i);
            continue;
        };
        let want = emb_unit(&pin.embedding);
        out.push(
            candidates
                .iter()
                .map(|(id, e)| (emb_dot(&want, e), *id))
                .filter(|&(c, _)| c >= PIN_REATTACH_MIN)
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
                .map(|(_, id)| id),
        );
    }
    if lost.is_empty() {
        return out;
    }

    // Pins whose photo is gone: every (pin, face) pair at or above the bar, best first. One face
    // goes to at most one pin of each person and kind: a split writes "is not" for the source and
    // "is" for the destination on the same face, and both must find it again.
    let slot = |i: usize, face: FaceId| (pins[i].person, pins[i].is, face);
    let mut used: HashSet<(PersonKey, bool, FaceId)> = out
        .iter()
        .enumerate()
        .filter_map(|(i, f)| f.map(|f| slot(i, f)))
        .collect();
    let mut pairs: Vec<(f32, FaceId, usize)> = Vec::new();
    for &i in &lost {
        let want = emb_unit(&pins[i].embedding);
        for list in by_path.values() {
            for (id, e) in list {
                let c = emb_dot(&want, e);
                if c >= PIN_MOVED_COSINE_MIN {
                    pairs.push((c, *id, i));
                }
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (_, face, i) in pairs {
        if out[i].is_none() && used.insert(slot(i, face)) {
            out[i] = Some(face);
        }
    }
    out
}
