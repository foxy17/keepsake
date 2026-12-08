//! Keeping person ids across regroups, merge suggestions and live attaching.

use std::collections::{HashMap, HashSet};

use pf_core::config::MERGE_SUGGEST_BELOW;
use pf_core::types::FaceId;

use crate::PersonKey;
use crate::knn::{emb_dot, emb_unit};

/// Which earlier person each new unpinned group continues: the one it shares the most faces with,
/// each person used once, largest overlap first. `None` = a new person.
///
/// On equal overlaps the earlier group, then the lower person key, goes first.
pub fn keep_ids(
    old: &HashMap<FaceId, PersonKey>,
    groups: &[Vec<FaceId>],
) -> Vec<Option<PersonKey>> {
    // (overlap, group, person) for every pair that shares a face.
    let mut pairs: Vec<(usize, usize, PersonKey)> = Vec::new();
    for (g, faces) in groups.iter().enumerate() {
        let mut counts: HashMap<PersonKey, usize> = HashMap::new();
        for f in faces {
            if let Some(&p) = old.get(f) {
                *counts.entry(p).or_default() += 1;
            }
        }
        pairs.extend(counts.into_iter().map(|(p, c)| (c, g, p)));
    }
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut out = vec![None; groups.len()];
    let mut used = HashSet::new();
    for (_, g, p) in pairs {
        if out[g].is_none() && !used.contains(&p) {
            out[g] = Some(p);
            used.insert(p);
        }
    }
    out
}

/// Pairs that look like one person: centre cosine at least `cos_min - MERGE_SUGGEST_BELOW`, never
/// in one photo together, not marked distinct. Best first, `a < b`.
///
/// `distinct` may hold a pair in either order.
pub fn merge_suggestions(
    centres: &[(PersonKey, Vec<f32>)],
    share_a_photo: &dyn Fn(PersonKey, PersonKey) -> bool,
    distinct: &HashSet<(PersonKey, PersonKey)>,
    cos_min: f32,
) -> Vec<(PersonKey, PersonKey, f32)> {
    let bar = cos_min - MERGE_SUGGEST_BELOW;
    let units: Vec<(PersonKey, Vec<f32>)> =
        centres.iter().map(|(p, c)| (*p, emb_unit(c))).collect();
    let mut out = Vec::new();
    for (i, (p, u)) in units.iter().enumerate() {
        for (q, v) in &units[i + 1..] {
            let (a, b) = if p < q { (*p, *q) } else { (*q, *p) };
            if a == b {
                continue;
            }
            let c = emb_dot(u, v);
            if c >= bar
                && !distinct.contains(&(a, b))
                && !distinct.contains(&(b, a))
                && !share_a_photo(a, b)
            {
                out.push((a, b, c));
            }
        }
    }
    out.sort_by(|x, y| y.2.total_cmp(&x.2).then((x.0, x.1).cmp(&(y.0, y.1))));
    out
}

/// Where one new face goes during live indexing: the person of its nearest grouped neighbour at or above
/// `cos_min` that is not already in the new face's photo. `neighbours` is best first.
pub fn attach_one(
    neighbours: &[(FaceId, f32)],
    person_of: &dyn Fn(FaceId) -> Option<PersonKey>,
    in_same_photo: &HashSet<PersonKey>,
    cos_min: f32,
) -> Option<PersonKey> {
    neighbours
        .iter()
        .filter(|&&(_, c)| c >= cos_min)
        .find_map(|&(f, _)| person_of(f).filter(|p| !in_same_photo.contains(p)))
}
