//! Grouping an event's faces into people (the regroup) and giving each newly indexed face a
//! person at once (live attach). The grouping itself is `pf_people`; the store keeps the result.
//!
//! A **regroup** reads every face of the event with the owner's corrections, turns the pins
//! into constraints, clusters, keeps existing person ids where the faces overlap, computes
//! merge and family suggestions, and writes it all in one transaction. The write is refused
//! when the owner corrected something after the read (`people_rev` moved); the regroup then
//! starts again from the read, a few times, and otherwise leaves the data for the next trigger.
//! Regroups run one at a time in the process, so two regroups of one event never interleave.
//!
//! **Live attach** gives each face of a just-indexed photo the person of its nearest grouped
//! neighbour, when that one is close enough and its person is not already in the photo. It never
//! creates a person and never bumps `people_rev`; the next regroup has the last word.
//!
//! Both do nothing while the event's `features.people_enabled` is off.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};
use pf_analysis::{is_main, rel_sizes};
use pf_core::config::PEOPLE_COS;
use pf_core::types::{EventId, FaceId, PhotoId};
use pf_core::{Error, Result};
use pf_people::{
    FaceIn, Grade, PersonKey, Pin, attach_one, cluster, family_groups, grade, keep_ids,
    likely_couple, merge_suggestions, resolve_pins,
};
use pf_search::EventIndex;
use pf_store::{EventRow, GroupWrite, NewFace, PeopleInputs, Store};

/// A refused write starts the regroup again at most this many times.
const RETRIES: usize = 3;

/// Neighbours a new face looks at when it is attached live.
const ATTACH_NEIGHBOURS: usize = 8;

/// Held for a whole regroup (read, cluster, write, retries). The manager runs one regroup per
/// event at a time already; this also keeps any other caller from interleaving with it.
static REGROUP: Mutex<()> = Mutex::new(());

/// Per event, goes up after every regroup that wrote its result: a [`KnownPeople`] read
/// before it is stale. (Regroups do not move `people_rev`.) Keyed by event id alone, so two
/// stores in one process (tests) can only cause an extra reload, never a missed one.
static REGROUP_WRITES: Mutex<BTreeMap<EventId, u64>> = Mutex::new(BTreeMap::new());

/// How many regroups have written the people of `event` since the process started (0 when
/// none). Regroups do not move `people_rev`, so anything computed from the event's people
/// (a guest's link set, the live-attach map) is stale once this moved too. Read it before
/// reading the people: a regroup that writes in between then makes the result stale, never
/// current. It lives only in memory, as must what is stamped with it.
pub fn people_generation(event: EventId) -> u64 {
    REGROUP_WRITES.lock().get(&event).copied().unwrap_or(0)
}

/// Raises [`people_generation`] of `event`: what a regroup does once its write is committed.
/// Public only for tests that write a grouping with `Store::apply_grouping` themselves.
#[doc(hidden)]
pub fn note_regroup_write(event: EventId) {
    *REGROUP_WRITES.lock().entry(event).or_default() += 1;
}

/// One regroup, blocking. `Ok(false)` when people grouping is off for the event.
pub(crate) fn regroup_once(store: &Store, event: EventId, threads: usize) -> Result<bool> {
    regroup_reading(store, event, threads, &mut |s: &Store| {
        s.people_inputs(event)
    })
}

/// [`regroup_once`] with the step-1 read supplied (a test seam): `read` is called once per
/// attempt, at most `1 + RETRIES` times.
fn regroup_reading(
    store: &Store,
    event: EventId,
    threads: usize,
    read: &mut dyn FnMut(&Store) -> Result<PeopleInputs>,
) -> Result<bool> {
    let _one_at_a_time = REGROUP.lock();
    for _ in 0..=RETRIES {
        let row = store.get_event(event)?.ok_or(Error::NotFound)?;
        if !row.features.people_enabled {
            return Ok(false);
        }
        let inputs = read(store)?;
        if regroup_with(store, event, threads, inputs)? {
            return Ok(true);
        }
    }
    tracing::warn!(
        "the people of event {event} kept changing while they were being regrouped; \
         they are left as they are until the next regroup"
    );
    Ok(true)
}

/// Steps 2 to 7 of a regroup over `inputs` (read earlier). `Ok(false)` when the write was
/// refused because the owner corrected something since `inputs` were read: nothing was
/// written.
pub(crate) fn regroup_with(
    store: &Store,
    event: EventId,
    threads: usize,
    mut inputs: PeopleInputs,
) -> Result<bool> {
    let features = store.get_event(event)?.ok_or(Error::NotFound)?.features;
    let cos_min = PEOPLE_COS[features.people_strictness.idx()];

    // 2. The owner's pins as constraints.
    let mut rules = constraints(&inputs);

    // What the later steps need of each face, before the embeddings move into the clustering.
    let photo_of: HashMap<FaceId, PhotoId> =
        inputs.faces.iter().map(|f| (f.id, f.photo_id)).collect();
    let pinned: HashSet<i64> = inputs
        .people
        .iter()
        .filter(|p| p.pinned)
        .map(|p| p.id)
        .collect();
    let old: HashMap<FaceId, PersonKey> = inputs
        .faces
        .iter()
        .filter_map(|f| f.person_id.map(|p| (f.id, p)))
        .filter(|(_, p)| !pinned.contains(p))
        .collect();
    let main = main_faces(&inputs, features.bg_face_ratio);

    // 3. Grade and cluster.
    let faces: Vec<FaceIn> = inputs
        .faces
        .iter_mut()
        .map(|f| {
            let (fixed, never) = rules.remove(&f.id).unwrap_or_default();
            FaceIn {
                id: f.id,
                photo: f.photo_id,
                embedding: std::mem::take(&mut f.embedding),
                grade: grade(f.det_score, f.bbox.w.min(f.bbox.h), f.signals.as_ref()),
                fixed,
                never,
            }
        })
        .collect();
    let groups = cluster(&faces, cos_min, threads);
    let never: HashMap<FaceId, &[PersonKey]> = faces
        .iter()
        .filter(|f| !f.never.is_empty())
        .map(|f| (f.id, f.never.as_slice()))
        .collect();

    // 4. Person ids: pinned groups keep theirs, the others continue the unpinned person they
    // overlap most, the rest are new.
    let free: Vec<usize> = (0..groups.len())
        .filter(|&g| groups[g].person.is_none())
        .collect();
    let free_faces: Vec<Vec<FaceId>> = free.iter().map(|&g| groups[g].faces.clone()).collect();
    let mut person: Vec<Option<PersonKey>> = groups.iter().map(|g| g.person).collect();
    for (&g, id) in free.iter().zip(kept_ids(&old, &free_faces, &never)) {
        person[g] = id;
    }

    // 5. Merge suggestions over the group centres; the keys are group indices.
    let index_of: HashMap<FaceId, usize> =
        faces.iter().enumerate().map(|(i, f)| (f.id, i)).collect();
    let centres: Vec<(PersonKey, Vec<f32>)> = groups
        .iter()
        .enumerate()
        .map(|(g, group)| {
            let embs = group
                .faces
                .iter()
                .map(|f| faces[index_of[f]].embedding.as_slice());
            (g as PersonKey, centre(embs))
        })
        .collect();
    let photos: Vec<HashSet<PhotoId>> = groups
        .iter()
        .map(|g| g.faces.iter().map(|f| photo_of[f]).collect())
        .collect();
    let group_of_person: HashMap<i64, usize> = person
        .iter()
        .enumerate()
        .filter_map(|(g, p)| p.map(|p| (p, g)))
        .collect();
    let distinct: HashSet<(PersonKey, PersonKey)> = inputs
        .distinct
        .iter()
        .filter_map(|(a, b)| {
            let (a, b) = (*group_of_person.get(a)?, *group_of_person.get(b)?);
            Some((a.min(b) as PersonKey, a.max(b) as PersonKey))
        })
        .collect();
    let share = |a: PersonKey, b: PersonKey| !photos[a as usize].is_disjoint(&photos[b as usize]);
    let merge_pairs: Vec<(usize, usize, f32)> =
        merge_suggestions(&centres, &share, &distinct, cos_min)
            .into_iter()
            .map(|(a, b, score)| (a as usize, b as usize, score))
            .collect();

    // 6. Families, from the groups that are main subjects of each photo.
    let group_of_face: HashMap<FaceId, usize> = groups
        .iter()
        .enumerate()
        .flat_map(|(g, group)| group.faces.iter().map(move |&f| (f, g)))
        .collect();
    let mut by_photo: HashMap<PhotoId, BTreeSet<PersonKey>> = HashMap::new();
    for (face, g) in &group_of_face {
        if main.contains(face) {
            by_photo
                .entry(photo_of[face])
                .or_default()
                .insert(*g as PersonKey);
        }
    }
    let mut family_photos: Vec<(PhotoId, Vec<PersonKey>)> = by_photo
        .into_iter()
        .map(|(photo, people)| (photo, people.into_iter().collect()))
        .collect();
    family_photos.sort_unstable();
    let family_photos: Vec<Vec<PersonKey>> = family_photos.into_iter().map(|(_, p)| p).collect();
    let marked: Vec<PersonKey> = inputs
        .people
        .iter()
        .filter(|p| p.is_couple)
        .filter_map(|p| group_of_person.get(&p.id).map(|&g| g as PersonKey))
        .collect();
    let couple = if marked.len() >= 2 {
        marked
    } else {
        likely_couple(&family_photos)
    };
    let families: Vec<Vec<usize>> = family_groups(&family_photos, &couple)
        .into_iter()
        .map(|f| f.into_iter().map(|g| g as usize).collect())
        .collect();

    // 7. Write, unless the owner corrected something meanwhile.
    let writes: Vec<GroupWrite> = groups
        .into_iter()
        .zip(person)
        .map(|(g, person)| GroupWrite {
            person,
            faces: g.faces,
        })
        .collect();
    let written = store.apply_grouping(
        event,
        inputs.rev,
        inputs.max_face_id,
        &writes,
        &merge_pairs,
        &families,
        unix_secs(),
    )?;
    if written.is_some() {
        note_regroup_write(event);
    }
    Ok(written.is_some())
}

/// The owner's pins resolved to the faces read: per face, the person it is pinned to and the
/// people it must never join.
///
/// When `is` pins of different people name one face, the pin whose embedding is closest to the
/// face wins (on a tie the lower person id). A face pinned both to and away from one person
/// stays away from it: it is not pinned.
fn constraints(inputs: &PeopleInputs) -> HashMap<FaceId, (Option<PersonKey>, Vec<PersonKey>)> {
    let pins: Vec<Pin> = inputs
        .pins
        .iter()
        .map(|p| Pin {
            person: p.person_id,
            is: p.is,
            rel_path: p.rel_path.clone(),
            embedding: p.embedding.clone(),
        })
        .collect();
    let faces: Vec<(FaceId, &str, &[f32])> = inputs
        .faces
        .iter()
        .map(|f| (f.id, f.rel_path.as_str(), f.embedding.as_slice()))
        .collect();
    let embedding: HashMap<FaceId, &[f32]> = faces.iter().map(|&(id, _, e)| (id, e)).collect();

    let mut best: HashMap<FaceId, (f32, PersonKey)> = HashMap::new();
    let mut never: HashMap<FaceId, Vec<PersonKey>> = HashMap::new();
    for (pin, face) in pins.iter().zip(resolve_pins(&pins, &faces)) {
        let Some(face) = face else { continue };
        if !pin.is {
            let list = never.entry(face).or_default();
            if !list.contains(&pin.person) {
                list.push(pin.person);
            }
            continue;
        }
        let cos = cosine(&pin.embedding, embedding[&face]);
        let better = best
            .get(&face)
            .is_none_or(|&(c, p)| cos.total_cmp(&c).then(p.cmp(&pin.person)).is_gt());
        if better {
            best.insert(face, (cos, pin.person));
        }
    }
    let mut out: HashMap<FaceId, (Option<PersonKey>, Vec<PersonKey>)> = HashMap::new();
    for (face, (_, person)) in best {
        out.entry(face).or_default().0 = Some(person);
    }
    for (face, mut list) in never {
        list.sort_unstable();
        let entry = out.entry(face).or_default();
        if entry.0.is_some_and(|p| list.contains(&p)) {
            entry.0 = None;
        }
        entry.1 = list;
    }
    out
}

/// [`keep_ids`], except that a group never continues a person one of its faces must never join
/// (a face the owner moved out of that person): that pair is taken out and the rest decided
/// again.
fn kept_ids(
    old: &HashMap<FaceId, PersonKey>,
    groups: &[Vec<FaceId>],
    never: &HashMap<FaceId, &[PersonKey]>,
) -> Vec<Option<PersonKey>> {
    let mut old = old.clone();
    loop {
        let ids = keep_ids(&old, groups);
        let mut refused = false;
        for (faces, id) in groups.iter().zip(&ids) {
            let Some(p) = *id else { continue };
            if faces
                .iter()
                .any(|f| never.get(f).is_some_and(|n| n.contains(&p)))
            {
                for f in faces {
                    if old.get(f) == Some(&p) {
                        old.remove(f);
                    }
                }
                refused = true;
            }
        }
        if !refused {
            return ids;
        }
    }
}

/// The faces that are main subjects of their photo, by box area as `pf_analysis` judges it.
fn main_faces(inputs: &PeopleInputs, bg_face_ratio: f32) -> HashSet<FaceId> {
    let mut by_photo: HashMap<PhotoId, Vec<(FaceId, pf_core::types::BBox)>> = HashMap::new();
    for f in &inputs.faces {
        by_photo.entry(f.photo_id).or_default().push((f.id, f.bbox));
    }
    let mut out = HashSet::new();
    for faces in by_photo.values() {
        let boxes: Vec<_> = faces.iter().map(|f| f.1).collect();
        for (f, rel) in faces.iter().zip(rel_sizes(&boxes)) {
            if is_main(rel, bg_face_ratio) {
                out.insert(f.0);
            }
        }
    }
    out
}

/// The mean of the embeddings, unit length (all zeros when there is none).
fn centre<'a>(embeddings: impl Iterator<Item = &'a [f32]>) -> Vec<f32> {
    let mut sum: Vec<f32> = Vec::new();
    for e in embeddings {
        if sum.len() < e.len() {
            sum.resize(e.len(), 0.0);
        }
        for (s, x) in sum.iter_mut().zip(e) {
            *s += x;
        }
    }
    let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 && norm.is_finite() {
        sum.iter_mut().for_each(|x| *x /= norm);
    }
    sum
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na > 0.0 && nb > 0.0 {
        dot / (na * nb)
    } else {
        0.0
    }
}

/// Who the event's grouped faces belong to, as live attaching sees them. The store has no
/// lookup from a face to its person, so the map is read once and kept up to date with the
/// faces attached through it; it is read again after a correction (`people_rev` moved) or a
/// regroup of this event wrote people.
#[derive(Debug, Default)]
pub(crate) struct KnownPeople {
    /// `(people_rev, regroup writes of the event)` when the map was read.
    stamp: Option<(i64, u64)>,
    of: HashMap<FaceId, PersonKey>,
}

impl KnownPeople {
    fn refresh(&mut self, store: &Store, event: &EventRow) -> Result<()> {
        // Read the stamp first: a regroup that writes while the map is read makes it stale.
        let stamp = (event.people_rev, people_generation(event.id));
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        let mut of = HashMap::new();
        for person in store.list_people(event.id, event.features.bg_face_ratio)? {
            let (faces, _) = store.person_faces(event.id, person.id, 0, u32::MAX)?;
            of.extend(faces.into_iter().map(|f| (f.face_id, person.id)));
        }
        self.of = of;
        self.stamp = Some(stamp);
        Ok(())
    }
}

/// Gives the faces of a just-indexed photo a person where one is near. Blocking; errors are
/// logged by the caller.
///
/// Each new face that is not `Skip` looks at its [`ATTACH_NEIGHBOURS`] nearest faces of other
/// photos and takes the person of the nearest grouped one at or above the event's threshold,
/// unless an earlier face of this photo already took that person. `event` is read after the
/// photo was stored; `known` is the run's map of grouped faces. The index is read-locked only
/// while the neighbours are found: the map's reload and the write happen without it, so other
/// workers can push their faces meanwhile.
pub(crate) fn attach_new(
    store: &Store,
    index: &RwLock<EventIndex>,
    event: &EventRow,
    photo: PhotoId,
    faces: &[(FaceId, &NewFace)],
    known: &mut KnownPeople,
) -> Result<()> {
    if !event.features.people_enabled || faces.is_empty() {
        return Ok(());
    }
    let cos_min = PEOPLE_COS[event.features.people_strictness.idx()];
    known.refresh(store, event)?;
    let wanted: Vec<(FaceId, &NewFace)> = faces
        .iter()
        .copied()
        .filter(|(_, face)| {
            grade(
                face.det_score,
                face.bbox.w.min(face.bbox.h),
                face.signals.as_ref(),
            ) != Grade::Skip
        })
        .collect();
    let neighbours: Vec<(FaceId, Vec<(FaceId, f32)>)> = {
        let index = index.read();
        wanted
            .iter()
            .map(|&(id, face)| {
                let near = index
                    .nearest_faces(&face.embedding, ATTACH_NEIGHBOURS + faces.len())
                    .into_iter()
                    .filter(|&(_, p, _)| p != photo)
                    .take(ATTACH_NEIGHBOURS)
                    .map(|(f, _, c)| (f, c))
                    .collect();
                (id, near)
            })
            .collect()
    };
    let mut taken: HashSet<PersonKey> = HashSet::new();
    let mut pairs: Vec<(FaceId, PersonKey)> = Vec::new();
    for (id, near) in neighbours {
        let person_of = |f: FaceId| known.of.get(&f).copied();
        if let Some(p) = attach_one(&near, &person_of, &taken, cos_min) {
            taken.insert(p);
            pairs.push((id, p));
        }
    }
    store.attach_faces(&pairs)?;
    known.of.extend(pairs);
    Ok(())
}

fn unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_core::api::SplitTo;
    use pf_core::config::EMBED_DIM;
    use pf_core::types::{BBox, FaceExtras, FaceSignals};
    use pf_store::{FaceFeat, NewEvent, NewPhoto, PinRow};

    fn one_hot(i: usize) -> Vec<f32> {
        let mut v = vec![0.0; EMBED_DIM];
        v[i] = 1.0;
        v
    }

    /// `a·u(i) + b·u(j)`, unit length.
    fn mix(a: f32, i: usize, b: f32, j: usize) -> Vec<f32> {
        let mut v = vec![0.0; EMBED_DIM];
        v[i] += a;
        v[j] += b;
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    /// A face good enough to start a person.
    fn seed_face(x: f32, embedding: Vec<f32>) -> NewFace {
        NewFace {
            bbox: BBox {
                x,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
            det_score: 0.99,
            embedding,
            signals: Some(FaceSignals {
                landmarks: [
                    [x + 30.0, 40.0],
                    [x + 70.0, 40.0],
                    [x + 50.0, 60.0],
                    [x + 35.0, 80.0],
                    [x + 65.0, 80.0],
                ],
                norm: 20.0,
                rel_size: 1.0,
                blur: 100.0,
                roll: 0.0,
                yaw: 0.0,
                pitch: 0.0,
                extras: FaceExtras::default(),
            }),
        }
    }

    fn store_with_event() -> (Store, EventId) {
        let store = Store::open_in_memory().unwrap();
        let event = store
            .create_event(NewEvent {
                slug: "party".into(),
                name: "Party".into(),
                photo_dir: "C:/photos".into(),
                password_hash: "x".into(),
                created_at: 1,
            })
            .unwrap()
            .id;
        (store, event)
    }

    /// A photo whose faces have the given identities (one-hot embeddings), side by side.
    fn photo(store: &Store, event: EventId, rel_path: &str, people: &[usize]) -> Vec<FaceId> {
        let faces: Vec<NewFace> = people
            .iter()
            .enumerate()
            .map(|(i, &p)| seed_face(i as f32 * 120.0, one_hot(p)))
            .collect();
        store
            .insert_photo(
                NewPhoto {
                    event_id: event,
                    rel_path: rel_path.into(),
                    file_size: 10,
                    mtime_ms: 1,
                    width: 400,
                    height: 200,
                    indexed_at: 1,
                    converted: false,
                    analysis: None,
                },
                &faces,
            )
            .unwrap()
            .1
    }

    /// Person id -> its face ids, ascending.
    fn people(store: &Store, event: EventId) -> HashMap<i64, Vec<FaceId>> {
        store
            .list_people(event, 0.33)
            .unwrap()
            .into_iter()
            .map(|p| {
                let mut faces: Vec<FaceId> = store
                    .person_faces(event, p.id, 0, 1000)
                    .unwrap()
                    .0
                    .into_iter()
                    .map(|f| f.face_id)
                    .collect();
                faces.sort_unstable();
                (p.id, faces)
            })
            .collect()
    }

    fn person_of(people: &HashMap<i64, Vec<FaceId>>, face: FaceId) -> Option<i64> {
        people
            .iter()
            .find(|(_, faces)| faces.contains(&face))
            .map(|(p, _)| *p)
    }

    #[test]
    fn a_correction_during_regroup_is_not_lost() {
        let (store, event) = store_with_event();
        let a: Vec<FaceId> = (0..3)
            .flat_map(|i| photo(&store, event, &format!("a{i}.jpg"), &[1]))
            .collect();
        let b: Vec<FaceId> = (0..3)
            .flat_map(|i| photo(&store, event, &format!("b{i}.jpg"), &[2]))
            .collect();
        assert!(regroup_once(&store, event, 2).unwrap());
        let before = people(&store, event);
        assert_eq!(before.len(), 2);
        let pa = person_of(&before, a[0]).unwrap();
        let pb = person_of(&before, b[0]).unwrap();

        // The regroup reads, then the owner merges, then the regroup tries to write.
        let stale = store.people_inputs(event).unwrap();
        store.merge_people(event, pa, &[pb]).unwrap();
        let merged = people(&store, event);
        let suggestions = store.list_merge_suggestions(event).unwrap();
        assert!(!regroup_with(&store, event, 2, stale).unwrap());
        assert_eq!(
            people(&store, event),
            merged,
            "a stale regroup wrote people"
        );
        assert_eq!(store.list_merge_suggestions(event).unwrap(), suggestions);

        // The next regroup builds on the merge.
        assert!(regroup_once(&store, event, 2).unwrap());
        let after = people(&store, event);
        let mut all: Vec<FaceId> = a.iter().chain(&b).copied().collect();
        all.sort_unstable();
        assert_eq!(after, HashMap::from([(pa, all)]));
    }

    #[test]
    fn a_refused_regroup_retries_a_bounded_number_of_times_and_then_gives_up() {
        let (store, event) = store_with_event();
        let a: Vec<FaceId> = (0..3)
            .flat_map(|i| photo(&store, event, &format!("a{i}.jpg"), &[1]))
            .collect();
        assert!(regroup_once(&store, event, 1).unwrap());
        let pa = person_of(&people(&store, event), a[0]).unwrap();
        // A new face no regroup has seen yet: a refused write leaves it ungrouped.
        let late = photo(&store, event, "a3.jpg", &[1])[0];
        let before = people(&store, event);

        // The owner corrects someone after every read: every write is refused.
        let mut reads = 0;
        let mut always = |s: &Store| {
            reads += 1;
            let inputs = s.people_inputs(event)?;
            s.patch_person(event, pa, &Default::default())?;
            Ok(inputs)
        };
        assert!(regroup_reading(&store, event, 1, &mut always).unwrap());
        assert_eq!(reads, 1 + RETRIES);
        assert_eq!(
            people(&store, event),
            before,
            "a refused regroup wrote people"
        );
        assert_eq!(person_of(&people(&store, event), late), None);

        // Corrected only during the first read: the second attempt writes.
        let mut reads = 0;
        let mut once = |s: &Store| {
            reads += 1;
            let inputs = s.people_inputs(event)?;
            if reads == 1 {
                s.patch_person(event, pa, &Default::default())?;
            }
            Ok(inputs)
        };
        assert!(regroup_reading(&store, event, 1, &mut once).unwrap());
        assert_eq!(reads, 2);
        assert_eq!(person_of(&people(&store, event), late), Some(pa));
    }

    #[test]
    fn a_split_face_never_takes_its_old_unpinned_person_back() {
        // The face moved out of 7 is the group's only overlap with 7: the group is new.
        let old = HashMap::from([(1, 7), (2, 7), (3, 8)]);
        let groups = vec![vec![1, 2, 9], vec![3]];
        let never_7: &[PersonKey] = &[7];
        let never = HashMap::from([(1, never_7)]);
        assert_eq!(keep_ids(&old, &groups), [Some(7), Some(8)]);
        assert_eq!(kept_ids(&old, &groups, &never), [None, Some(8)]);

        // A refused pair leaves the person free for another group that overlaps it less.
        let old = HashMap::from([(1, 7), (2, 7), (3, 7)]);
        let groups = vec![vec![1, 2], vec![3, 4]];
        let never = HashMap::from([(2, never_7)]);
        assert_eq!(kept_ids(&old, &groups, &never), [None, Some(7)]);
    }

    fn feat(id: FaceId, rel_path: &str, embedding: Vec<f32>) -> FaceFeat {
        FaceFeat {
            id,
            photo_id: id,
            rel_path: rel_path.into(),
            bbox: BBox {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
            det_score: 0.99,
            embedding,
            signals: None,
            person_id: None,
        }
    }

    fn pin(person: i64, is: bool, rel_path: &str, embedding: Vec<f32>) -> PinRow {
        PinRow {
            person_id: person,
            is,
            rel_path: rel_path.into(),
            embedding,
        }
    }

    fn inputs(faces: Vec<FaceFeat>, pins: Vec<PinRow>) -> PeopleInputs {
        PeopleInputs {
            rev: 0,
            max_face_id: faces.iter().map(|f| f.id).max().unwrap_or(0),
            faces,
            people: Vec::new(),
            pins,
            distinct: Vec::new(),
        }
    }

    #[test]
    fn two_is_pins_on_one_face_the_closer_wins() {
        let face = one_hot(0);
        for pins in [
            vec![
                pin(5, true, "a.jpg", mix(0.95, 0, 0.3, 1)),
                pin(6, true, "a.jpg", mix(0.7, 0, 0.7, 2)),
            ],
            vec![
                pin(6, true, "a.jpg", mix(0.7, 0, 0.7, 2)),
                pin(5, true, "a.jpg", mix(0.95, 0, 0.3, 1)),
            ],
        ] {
            let rules = constraints(&inputs(vec![feat(1, "a.jpg", face.clone())], pins));
            assert_eq!(rules[&1], (Some(5), vec![]));
        }
        // An `is_not` pin goes to `never`; a pin whose path is gone names nothing unless the same
        // picture is there under another name (see `a_split_face_stays_split_after_...`).
        let rules = constraints(&inputs(
            vec![feat(1, "a.jpg", face.clone()), feat(2, "b.jpg", one_hot(3))],
            vec![
                pin(5, false, "a.jpg", face.clone()),
                pin(6, true, "c.jpg", one_hot(7)),
            ],
        ));
        assert_eq!(rules.get(&1), Some(&(None, vec![5])));
        assert_eq!(rules.get(&2), None);
        // Pinned to and away from one person: kept away, not pinned.
        let rules = constraints(&inputs(
            vec![feat(1, "a.jpg", face.clone())],
            vec![
                pin(5, true, "a.jpg", face.clone()),
                pin(5, false, "a.jpg", face.clone()),
            ],
        ));
        assert_eq!(rules[&1], (None, vec![5]));
    }

    #[test]
    fn a_moved_face_is_kept_out_and_its_photo_mates_keep_theirs() {
        let (store, event) = store_with_event();
        let a: Vec<FaceId> = (0..4)
            .flat_map(|i| photo(&store, event, &format!("a{i}.jpg"), &[1]))
            .collect();
        assert!(regroup_once(&store, event, 2).unwrap());
        let pa = person_of(&people(&store, event), a[0]).unwrap();
        store
            .split_faces(event, &[a[3]], SplitTo::Nobody, None, 5)
            .unwrap();
        for _ in 0..2 {
            assert!(regroup_once(&store, event, 2).unwrap());
            let now = people(&store, event);
            assert_eq!(now[&pa], a[..3].to_vec());
        }
    }

    #[test]
    fn people_off_writes_nothing() {
        let (store, event) = store_with_event();
        for i in 0..3 {
            photo(&store, event, &format!("a{i}.jpg"), &[1]);
        }
        store
            .update_event(
                event,
                pf_store::EventUpdate {
                    features: Some(pf_core::api::EventFeaturesPatch {
                        people_enabled: Some(false),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!regroup_once(&store, event, 1).unwrap());
        assert!(people(&store, event).is_empty());
    }

    fn photo_id(store: &Store, event: EventId, rel_path: &str) -> PhotoId {
        store
            .list_photo_files(event)
            .unwrap()
            .into_iter()
            .find(|f| f.rel_path == rel_path)
            .unwrap()
            .id
    }

    #[test]
    fn a_split_merged_back_stays_together_after_a_regroup() {
        let (store, event) = store_with_event();
        // More faces than one correction pins.
        let n = pf_core::config::PIN_FACES_PER_ACTION + 8;
        let mut all: Vec<FaceId> = (0..n)
            .flat_map(|i| photo(&store, event, &format!("g{i:02}.jpg"), &[1]))
            .collect();
        all.sort_unstable();
        assert!(regroup_once(&store, event, 2).unwrap());
        let greta = person_of(&people(&store, event), all[0]).unwrap();

        let moved = &all[..n - 3];
        let new = store
            .split_faces(event, moved, SplitTo::New, None, 2)
            .unwrap()
            .unwrap();
        assert!(regroup_once(&store, event, 2).unwrap());
        assert_eq!(
            people(&store, event)[&new],
            moved.to_vec(),
            "the split holds"
        );

        store.merge_people(event, greta, &[new]).unwrap();
        assert!(regroup_once(&store, event, 2).unwrap());
        assert_eq!(
            people(&store, event),
            HashMap::from([(greta, all.clone())]),
            "the merge holds after a regroup"
        );
    }

    #[test]
    fn renaming_a_folder_keeps_named_people() {
        let (store, event) = store_with_event();
        let mut first = None;
        for i in 0..3 {
            first.get_or_insert(photo(&store, event, &format!("Ceremony/a{i}.jpg"), &[1])[0]);
            photo(&store, event, &format!("Party/b{i}.jpg"), &[2]);
        }
        assert!(regroup_once(&store, event, 2).unwrap());
        let greta = person_of(&people(&store, event), first.unwrap()).unwrap();
        store
            .patch_person(
                event,
                greta,
                &pf_core::api::PersonPatch {
                    name: Some(Some("Greta".into())),
                    ..Default::default()
                },
            )
            .unwrap();

        // "Ceremony" becomes "1 - Ceremony": the old rows go, the same pictures come back under
        // new paths with new ids.
        let old: Vec<PhotoId> = (0..3)
            .map(|i| photo_id(&store, event, &format!("Ceremony/a{i}.jpg")))
            .collect();
        store.delete_photos(&old).unwrap();
        let mut renamed: Vec<FaceId> = (0..3)
            .flat_map(|i| photo(&store, event, &format!("1 - Ceremony/a{i}.jpg"), &[1]))
            .collect();
        renamed.sort_unstable();

        assert!(regroup_once(&store, event, 2).unwrap());
        let after = people(&store, event);
        assert_eq!(after.get(&greta), Some(&renamed), "Greta keeps her photos");
        assert_eq!(after.len(), 2, "no unnamed copy of Greta");
    }

    /// A photo with one face of embedding `e`; its face id.
    fn one(store: &Store, event: EventId, rel_path: &str, e: Vec<f32>) -> FaceId {
        store
            .insert_photo(
                NewPhoto {
                    event_id: event,
                    rel_path: rel_path.into(),
                    file_size: 10,
                    mtime_ms: 1,
                    width: 400,
                    height: 200,
                    indexed_at: 1,
                    converted: false,
                    analysis: None,
                },
                &[seed_face(0.0, e)],
            )
            .unwrap()
            .1[0]
    }

    #[test]
    fn a_split_face_stays_split_after_its_photo_is_renamed() {
        let (store, event) = store_with_event();
        // One person in four photos: alike enough to group (0.64), each face its own picture.
        let face = |k: usize| mix(0.8, 1, 0.6, 10 + k);
        let mut greta_faces: Vec<FaceId> = (0..3)
            .map(|k| one(&store, event, &format!("Ceremony/g{k}.jpg"), face(k)))
            .collect();
        let split = one(&store, event, "Ceremony/s.jpg", face(3));
        assert!(regroup_once(&store, event, 2).unwrap());
        let greta = person_of(&people(&store, event), split).unwrap();
        assert_eq!(
            person_of(&people(&store, event), greta_faces[0]),
            Some(greta)
        );

        // The owner moves the face to someone new: "is not Greta" and "is the new person".
        let new = store
            .split_faces(event, &[split], SplitTo::New, None, 2)
            .unwrap()
            .unwrap();
        assert!(regroup_once(&store, event, 2).unwrap());
        assert_eq!(people(&store, event)[&new], vec![split]);

        // "Ceremony" is renamed: the same pictures come back with new paths and ids.
        let old: Vec<PhotoId> = ["g0", "g1", "g2", "s"]
            .iter()
            .map(|n| photo_id(&store, event, &format!("Ceremony/{n}.jpg")))
            .collect();
        store.delete_photos(&old).unwrap();
        greta_faces = (0..3)
            .map(|k| one(&store, event, &format!("1 - Ceremony/g{k}.jpg"), face(k)))
            .collect();
        greta_faces.sort_unstable();
        let renamed = one(&store, event, "1 - Ceremony/s.jpg", face(3));

        assert!(regroup_once(&store, event, 2).unwrap());
        let after = people(&store, event);
        assert_eq!(
            after.get(&new),
            Some(&vec![renamed]),
            "the new person keeps the face"
        );
        assert_eq!(
            after.get(&greta),
            Some(&greta_faces),
            "Greta does not take it back"
        );
    }
}
