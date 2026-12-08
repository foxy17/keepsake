//! Grouping faces into people: grades, cores, growth and the photo and pin constraints.
//!
//! The method is the one Immich documents, written here from its description: an exact kNN graph
//! over the unit-length embeddings with the edges under the threshold dropped, then DBSCAN-style
//! growth in which only good faces ("seeds") with enough good look-alikes ("cores") may start a
//! person, and weaker faces may only join one. On top come the owner's corrections and one rule
//! the method lacks: two faces of one photo are never one person. That rule is checked against the
//! whole group each time a face joins, so a chain of look-alikes in other photos cannot carry two
//! faces of one photo into one person either.

use std::collections::{BTreeMap, HashSet, VecDeque};

use pf_analysis::eye_distance;
use pf_core::config::{
    ATTACH_MIN_DET, ATTACH_MIN_EYE_PX, PEOPLE_KNN, PEOPLE_MIN_CORE, SEED_MAX_YAW, SEED_MIN_BLUR,
    SEED_MIN_DET, SEED_MIN_FACE_PX, SEED_MIN_QUALITY,
};
use pf_core::types::{FaceId, FaceSignals, PhotoId};

use crate::PersonKey;
use crate::knn::{emb_unit, knn};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Seed,
    Attach,
    Skip,
}

/// Whether a face may start a person, only join one, or is left out. A face without signals can at most attach.
pub fn grade(det_score: f32, box_short_side: f32, signals: Option<&FaceSignals>) -> Grade {
    if below(det_score, ATTACH_MIN_DET) {
        return Grade::Skip;
    }
    let Some(s) = signals else {
        return Grade::Attach;
    };
    if below(eye_distance(&s.landmarks), ATTACH_MIN_EYE_PX) {
        return Grade::Skip;
    }
    let seed = det_score >= SEED_MIN_DET
        && box_short_side >= SEED_MIN_FACE_PX
        && s.yaw.abs() <= SEED_MAX_YAW
        && s.blur >= SEED_MIN_BLUR
        && s.extras.quality.is_none_or(|q| q >= SEED_MIN_QUALITY);
    if seed { Grade::Seed } else { Grade::Attach }
}

/// Under `min`, or not a number.
fn below(x: f32, min: f32) -> bool {
    x.is_nan() || x < min
}

#[derive(Clone, Debug, PartialEq)]
pub struct FaceIn {
    pub id: FaceId,
    pub photo: PhotoId,
    pub embedding: Vec<f32>,
    pub grade: Grade,
    /// The owner pinned this face to this person.
    pub fixed: Option<PersonKey>,
    /// People this face must never join.
    pub never: Vec<PersonKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The pinned person this group is, if any.
    pub person: Option<PersonKey>,
    pub faces: Vec<FaceId>,
}

/// A group while it grows: what a new face is checked against.
#[derive(Default)]
struct Building<'a> {
    person: Option<PersonKey>,
    photos: HashSet<PhotoId>,
    /// Every member's `never`: the group may not take one of these people later.
    never: HashSet<PersonKey>,
    members: Vec<&'a FaceIn>,
}

impl<'a> Building<'a> {
    fn may_join(&self, f: &FaceIn) -> bool {
        if self.photos.contains(&f.photo) {
            return false;
        }
        if self.person.is_some_and(|p| f.never.contains(&p)) {
            return false;
        }
        match f.fixed {
            Some(p) => self.person.is_none_or(|q| q == p) && !self.never.contains(&p),
            None => true,
        }
    }

    fn add(&mut self, f: &'a FaceIn) {
        self.photos.insert(f.photo);
        self.never.extend(f.never.iter().copied());
        if f.fixed.is_some() {
            self.person = f.fixed;
        }
        self.members.push(f);
    }
}

/// Faces that are in no returned group are ungrouped. Deterministic for a given input.
///
/// A face pinned to a person keeps it whatever its grade; a pinned `Skip` face takes no part in
/// the graph. Groups come back with their face ids ascending, ordered by their first face id.
pub fn cluster(faces: &[FaceIn], cos_min: f32, threads: usize) -> Vec<Group> {
    // Everything below runs in face-id order, so the input order changes nothing.
    let mut sorted: Vec<&FaceIn> = faces.iter().collect();
    sorted.sort_by_key(|f| f.id);
    let nodes: Vec<&FaceIn> = sorted
        .iter()
        .copied()
        .filter(|f| f.grade != Grade::Skip)
        .collect();
    let n = nodes.len();

    // The graph: kNN edges at or above the threshold, both ways, best first.
    let units: Vec<Vec<f32>> = nodes.iter().map(|f| emb_unit(&f.embedding)).collect();
    let refs: Vec<&[f32]> = units.iter().map(Vec::as_slice).collect();
    let mut adj: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for (i, row) in knn(&refs, PEOPLE_KNN, threads).into_iter().enumerate() {
        for (j, s) in row {
            if s >= cos_min {
                adj[i].push((j as usize, s));
                adj[j as usize].push((i, s));
            }
        }
    }
    for list in &mut adj {
        list.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        list.dedup_by_key(|e| e.0);
    }

    let core: Vec<bool> = (0..n)
        .map(|i| {
            nodes[i].fixed.is_some()
                || (nodes[i].grade == Grade::Seed
                    && adj[i]
                        .iter()
                        .filter(|e| nodes[e.0].grade == Grade::Seed)
                        .count()
                        + 1
                        >= PEOPLE_MIN_CORE)
        })
        .collect();

    // Growth: each ungrouped core, lowest id first, starts a group and takes in the cores it
    // reaches breadth-first that may join. A core that may not stays free for a group of its own.
    let mut group_of: Vec<Option<usize>> = vec![None; n];
    let mut groups: Vec<Building> = Vec::new();
    for start in 0..n {
        if !core[start] || group_of[start].is_some() {
            continue;
        }
        let g = groups.len();
        let mut b = Building::default();
        b.add(nodes[start]);
        group_of[start] = Some(g);
        let mut queue = VecDeque::from([start]);
        while let Some(u) = queue.pop_front() {
            for &(v, _) in &adj[u] {
                if core[v] && group_of[v].is_none() && b.may_join(nodes[v]) {
                    b.add(nodes[v]);
                    group_of[v] = Some(g);
                    queue.push_back(v);
                }
            }
        }
        groups.push(b);
    }

    // Joining: the other faces, strongest best edge first, join the group of their best core
    // neighbour that they may join. They pull nothing in after them.
    let mut waiting: Vec<(f32, usize)> = (0..n)
        .filter(|&i| !core[i])
        .filter_map(|i| adj[i].iter().find(|e| core[e.0]).map(|e| (e.1, i)))
        .collect();
    waiting.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, i) in waiting {
        let target = adj[i]
            .iter()
            .filter(|e| core[e.0])
            .filter_map(|e| group_of[e.0])
            .find(|&g| groups[g].may_join(nodes[i]));
        if let Some(g) = target {
            groups[g].add(nodes[i]);
        }
    }

    // A pinned face too poor for the graph still belongs to its person.
    for f in sorted.iter().filter(|f| f.grade == Grade::Skip) {
        if f.fixed.is_some() {
            let mut b = Building::default();
            b.add(f);
            groups.push(b);
        }
    }

    // Groups of one pinned person are one group. Where that would put two faces of one photo
    // together, pinned faces go first, then by id; the face that loses is ungrouped.
    let mut out: Vec<Group> = Vec::new();
    let mut pinned: BTreeMap<PersonKey, Vec<&FaceIn>> = BTreeMap::new();
    for b in groups {
        match b.person {
            Some(p) => pinned.entry(p).or_default().extend(b.members),
            None => out.push(group(None, b.members)),
        }
    }
    for (p, mut members) in pinned {
        members.sort_by_key(|f| (f.fixed.is_none(), f.id));
        let mut photos = HashSet::new();
        members.retain(|f| photos.insert(f.photo));
        out.push(group(Some(p), members));
    }
    out.sort_by_key(|g| g.faces[0]);
    out
}

fn group(person: Option<PersonKey>, members: Vec<&FaceIn>) -> Group {
    let mut faces: Vec<FaceId> = members.iter().map(|f| f.id).collect();
    faces.sort_unstable();
    Group { person, faces }
}
