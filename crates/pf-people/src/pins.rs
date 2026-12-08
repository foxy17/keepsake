//! The owner's corrections (pins) finding their faces again after re-indexing.
//!
//! A pin remembers a face by its photo's path and its embedding, because face ids change when a
//! photo is re-indexed. It names the face of that photo that looks most like the remembered one.

use std::collections::HashMap;

use pf_core::config::PIN_REATTACH_MIN;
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
pub fn resolve_pins(pins: &[Pin], faces: &[(FaceId, &str, &[f32])]) -> Vec<Option<FaceId>> {
    let mut by_path: HashMap<&str, Vec<(FaceId, Vec<f32>)>> = HashMap::new();
    for &(id, path, emb) in faces {
        by_path.entry(path).or_default().push((id, emb_unit(emb)));
    }
    pins.iter()
        .map(|pin| {
            let want = emb_unit(&pin.embedding);
            by_path
                .get(pin.rel_path.as_str())?
                .iter()
                .map(|(id, e)| (emb_dot(&want, e), *id))
                .filter(|&(c, _)| c >= PIN_REATTACH_MIN)
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
                .map(|(_, id)| id)
        })
        .collect()
}
