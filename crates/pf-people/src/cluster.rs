//! Grouping faces into people: grades, cores, growth and the photo and pin constraints.
//!
//! The method is the one Immich documents, written here from its description: an exact kNN graph
//! over the unit-length embeddings with the edges under the threshold dropped, then DBSCAN-style
//! growth in which only good faces ("seeds") with enough good look-alikes ("cores") may start a
//! person, and weaker faces may only join one. On top come the owner's corrections (pinned people
//! grow first, nearest pin wins) and one rule
//! the method lacks: two faces of one photo are never one person. That rule is checked against the
//! whole group each time a face joins, so a chain of look-alikes in other photos cannot carry two
//! faces of one photo into one person either.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, HashSet, VecDeque};

use pf_analysis::eye_distance;
use pf_core::config::{
    ATTACH_MIN_DET, ATTACH_MIN_EYE_PX, PEOPLE_KNN, PEOPLE_MIN_CORE, SEED_MAX_YAW, SEED_MIN_BLUR,
    SEED_MIN_DET, SEED_MIN_FACE_PX, SEED_MIN_QUALITY,
};
use pf_core::types::{FaceId, FaceSignals, PhotoId};

use crate::PersonKey;
use crate::knn::{emb_dot, knn_flat};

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
struct Building<'a> {
    person: Option<PersonKey>,
    photos: HashSet<PhotoId>,
    members: Vec<&'a FaceIn>,
}

impl<'a> Building<'a> {
    fn new(person: Option<PersonKey>) -> Self {
        Self {
            person,
            photos: HashSet::new(),
            members: Vec::new(),
        }
    }

    /// For unpinned faces only: pinned faces are placed before anything grows.
    fn may_join(&self, f: &FaceIn) -> bool {
        !self.photos.contains(&f.photo) && self.person.is_none_or(|p| !f.never.contains(&p))
    }

    fn add(&mut self, f: &'a FaceIn) {
        self.photos.insert(f.photo);
        self.members.push(f);
    }
}

/// An edge from a pinned group to a face it may take. The heap pops the best cosine first, then
/// the lower target face id, then the group whose first pinned face has the lower id.
#[derive(PartialEq)]
struct Reach {
    cos: f32,
    target: usize,
    group: usize,
}

impl Eq for Reach {}

impl Ord for Reach {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cos
            .total_cmp(&other.cos)
            .then(other.target.cmp(&self.target))
            .then(other.group.cmp(&self.group))
    }
}

impl PartialOrd for Reach {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Faces that are in no returned group are ungrouped. Deterministic for a given input.
///
/// 1. **Graph.** The `Seed` and `Attach` faces, normalised once into one buffer, get their
///    `PEOPLE_KNN` nearest others; edges at or above `cos_min` are kept in both directions (an
///    edge found by either face counts for both), best first.
/// 2. **Cores.** A `Seed` face with at least `PEOPLE_MIN_CORE - 1` `Seed` neighbours, or any
///    pinned face.
/// 3. **Pinned people grow first, all at once.** Each person starts from every face pinned to it
///    (on a photo clash between two of its pins the lower id stays, the other is ungrouped) and
///    the people take cores best edge first from one shared queue, so a face two people both
///    reach goes to the nearer one. A face refusing the person (`never`) or from a photo the
///    person already has is skipped and stays free. Because a pinned person's group knows its
///    person from the start, the `never` check is a plain check against it: a moved-out face can
///    neither join the person nor, by being grown first, take the person's look-alikes away.
/// 4. **Unpinned cores** left over, lowest id first, each start a group and take the free cores
///    they reach breadth-first, best edge first, from other photos.
/// 5. **Joining.** The other faces, strongest best edge to a core first, join the group of their
///    best core neighbour that has no face of their photo and is not a person they refuse. They
///    pull nothing in after them.
///
/// A pinned face keeps its person whatever its grade; a pinned `Skip` face takes no part in the
/// graph. Groups come back with their face ids ascending, ordered by their first face id.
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

    // 1. The graph.
    let dim = nodes
        .iter()
        .map(|f| f.embedding.len())
        .max()
        .unwrap_or(0)
        .max(1);
    let mut flat = vec![0.0f32; n * dim];
    for (row, f) in flat.chunks_exact_mut(dim).zip(&nodes) {
        row[..f.embedding.len()].copy_from_slice(&f.embedding);
        let norm = emb_dot(row, row).sqrt();
        if norm > 0.0 && norm.is_finite() {
            row.iter_mut().for_each(|x| *x /= norm);
        } else {
            row.fill(0.0);
        }
    }
    let near = knn_flat(&flat, dim, PEOPLE_KNN, threads);
    drop(flat);
    let mut adj: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    for (i, row) in near.into_iter().enumerate() {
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

    // 2. Cores.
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
    // A free core: not yet in a group, and not pinned (pinned faces are placed only by step 3).
    let mut group_of: Vec<Option<usize>> = vec![None; n];
    let free = |v: usize, group_of: &[Option<usize>]| {
        core[v] && group_of[v].is_none() && nodes[v].fixed.is_none()
    };

    // 3. Pinned people, grown together from one queue. Groups are created in the order of their
    // first pinned face, so a group's index is also its tie-break.
    let mut groups: Vec<Building> = Vec::new();
    let mut of_person: BTreeMap<PersonKey, usize> = BTreeMap::new();
    let mut queue: BinaryHeap<Reach> = BinaryHeap::new();
    let push_edges =
        |u: usize, g: usize, group_of: &[Option<usize>], queue: &mut BinaryHeap<Reach>| {
            for &(v, cos) in &adj[u] {
                if free(v, group_of) {
                    queue.push(Reach {
                        cos,
                        target: v,
                        group: g,
                    });
                }
            }
        };
    let mut node_of = sorted.iter().scan(0usize, |next, f| {
        Some((f.grade != Grade::Skip).then(|| {
            *next += 1;
            *next - 1
        }))
    });
    let mut pinned_nodes: Vec<(usize, usize)> = Vec::new();
    for f in &sorted {
        let node = node_of.next().flatten();
        let Some(p) = f.fixed else { continue };
        let g = *of_person.entry(p).or_insert_with(|| {
            groups.push(Building::new(Some(p)));
            groups.len() - 1
        });
        if groups[g].photos.contains(&f.photo) {
            continue;
        }
        groups[g].add(f);
        if let Some(u) = node {
            group_of[u] = Some(g);
            pinned_nodes.push((u, g));
        }
    }
    for (u, g) in pinned_nodes {
        push_edges(u, g, &group_of, &mut queue);
    }
    while let Some(Reach { target, group, .. }) = queue.pop() {
        if !free(target, &group_of) || !groups[group].may_join(nodes[target]) {
            continue;
        }
        groups[group].add(nodes[target]);
        group_of[target] = Some(group);
        push_edges(target, group, &group_of, &mut queue);
    }

    // 4. Unpinned cores, lowest id first, breadth-first over the free cores.
    for start in 0..n {
        if !free(start, &group_of) {
            continue;
        }
        let g = groups.len();
        let mut b = Building::new(None);
        b.add(nodes[start]);
        group_of[start] = Some(g);
        let mut bfs = VecDeque::from([start]);
        while let Some(u) = bfs.pop_front() {
            for &(v, _) in &adj[u] {
                if free(v, &group_of) && b.may_join(nodes[v]) {
                    b.add(nodes[v]);
                    group_of[v] = Some(g);
                    bfs.push_back(v);
                }
            }
        }
        groups.push(b);
    }

    // 5. Joining.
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

    let mut out: Vec<Group> = groups
        .into_iter()
        .filter(|b| !b.members.is_empty())
        .map(|b| group(b.person, b.members))
        .collect();
    out.sort_by_key(|g| g.faces[0]);
    out
}

fn group(person: Option<PersonKey>, members: Vec<&FaceIn>) -> Group {
    let mut faces: Vec<FaceId> = members.iter().map(|f| f.id).collect();
    faces.sort_unstable();
    Group { person, faces }
}
