//! People, their corrections ("pins"), merge suggestions, families, person and family links,
//! and guests' "Not me".

use std::collections::HashSet;

use pf_core::Error;
use pf_core::api::{
    FamilyPatch, FamilyStatus, LinkKind, MergeSuggestion, PersonGroupFilter, PersonPatch,
    PersonSummary, SplitTo,
};
use pf_core::config::BG_FACE_RATIO_DEFAULT;
use pf_core::types::{BBox, EventId, FaceExtras, FaceId, FaceSignals, GuestId, PhotoId};
use pf_store::*;

const RATIO: f32 = BG_FACE_RATIO_DEFAULT;
const DIM: usize = 8;

/// Indexes into the faces `seed` returns.
const A: [usize; 3] = [0, 1, 2];
const B: [usize; 3] = [3, 4, 5];
const C: [usize; 1] = [6];

fn store() -> Store {
    Store::open_in_memory().expect("open in-memory store")
}

fn event(s: &Store, slug: &str) -> EventId {
    s.create_event(NewEvent {
        slug: slug.into(),
        name: slug.into(),
        photo_dir: format!("C:/photos/{slug}"),
        password_hash: "x".into(),
        created_at: 1,
    })
    .unwrap()
    .id
}

/// One-hot on the person's dimension, with a per-face mark in the last one so pins can be told
/// apart.
fn emb(person: usize, mark: usize) -> Vec<f32> {
    let mut v = vec![0.0; DIM];
    v[person] = 1.0;
    v[DIM - 1] = mark as f32 * 0.01;
    v
}

fn signals() -> FaceSignals {
    FaceSignals {
        landmarks: [[1.0, 2.0], [3.0, 4.0], [5.0, 6.0], [7.0, 8.0], [9.0, 10.0]],
        norm: 20.0,
        rel_size: 1.0,
        blur: 90.0,
        roll: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        extras: FaceExtras::default(),
    }
}

/// A square face of `size` pixels at `x`.
fn face(person: usize, mark: usize, x: f32, size: f32, det: f32) -> NewFace {
    NewFace {
        bbox: BBox {
            x,
            y: 10.0,
            w: size,
            h: size,
        },
        det_score: det,
        embedding: emb(person, mark),
        signals: Some(signals()),
    }
}

fn add(s: &Store, ev: EventId, rel_path: &str, faces: &[NewFace]) -> (PhotoId, Vec<FaceId>) {
    s.insert_photo(
        NewPhoto {
            event_id: ev,
            rel_path: rel_path.into(),
            file_size: 10,
            mtime_ms: 1,
            width: 800,
            height: 600,
            indexed_at: 1,
            converted: false,
            analysis: None,
        },
        faces,
    )
    .unwrap()
}

/// Six photos of three people: A in a1, a2 and ab; B in ab, b1 and b2; C in c1. The faces come
/// back in the order of the constants `A`, `B` and `C`.
fn seed(s: &Store) -> (EventId, Vec<FaceId>) {
    let ev = event(s, "seed");
    seed_into(s, ev)
}

fn seed_into(s: &Store, ev: EventId) -> (EventId, Vec<FaceId>) {
    let (_, a1) = add(s, ev, "a1.jpg", &[face(0, 1, 10.0, 100.0, 0.9)]);
    let (_, a2) = add(s, ev, "a2.jpg", &[face(0, 2, 10.0, 100.0, 0.8)]);
    let (_, ab) = add(
        s,
        ev,
        "ab.jpg",
        &[face(0, 3, 10.0, 100.0, 0.95), face(1, 4, 300.0, 100.0, 0.9)],
    );
    let (_, b1) = add(s, ev, "b1.jpg", &[face(1, 5, 10.0, 100.0, 0.9)]);
    let (_, b2) = add(s, ev, "b2.jpg", &[face(1, 6, 10.0, 80.0, 0.9)]);
    let (_, c1) = add(s, ev, "c1.jpg", &[face(2, 7, 10.0, 100.0, 0.9)]);
    let faces = vec![a1[0], a2[0], ab[0], ab[1], b1[0], b2[0], c1[0]];
    (ev, faces)
}

fn ids(faces: &[FaceId], idx: &[usize]) -> Vec<FaceId> {
    idx.iter().map(|&i| faces[i]).collect()
}

/// The largest face id a regroup reading now would see.
fn cut(s: &Store, ev: EventId) -> FaceId {
    s.people_inputs(ev).unwrap().max_face_id
}

fn rev(s: &Store, ev: EventId) -> i64 {
    s.get_event(ev).unwrap().unwrap().people_rev
}

/// The seed's three people, freshly grouped: `[a, b, c]`.
fn group(s: &Store, ev: EventId, faces: &[FaceId]) -> [i64; 3] {
    group_with(s, ev, faces, &[])
}

fn group_with(s: &Store, ev: EventId, faces: &[FaceId], families: &[Vec<usize>]) -> [i64; 3] {
    let groups = [&A[..], &B[..], &C[..]].map(|idx| GroupWrite {
        person: None,
        faces: ids(faces, idx),
    });
    let out = s
        .apply_grouping(ev, rev(s, ev), cut(s, ev), &groups, &[], families, 10)
        .unwrap()
        .expect("fresh revision");
    [out[0], out[1], out[2]]
}

fn person(s: &Store, ev: EventId, id: i64) -> Option<PersonSummary> {
    s.list_people(ev, RATIO)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
}

fn person_row(s: &Store, ev: EventId, id: i64) -> Option<PersonRow> {
    s.people_inputs(ev)
        .unwrap()
        .people
        .into_iter()
        .find(|p| p.id == id)
}

fn person_of(s: &Store, ev: EventId, face: FaceId) -> Option<i64> {
    s.people_inputs(ev)
        .unwrap()
        .faces
        .into_iter()
        .find(|f| f.id == face)
        .expect("face exists")
        .person_id
}

/// A pin or face as `(rel_path, embedding bits)`, comparable and hashable.
type Key = (String, Vec<u32>);

fn key(rel_path: &str, embedding: &[f32]) -> Key {
    (
        rel_path.to_string(),
        embedding.iter().map(|f| f.to_bits()).collect(),
    )
}

fn face_keys(s: &Store, ev: EventId, faces: &[FaceId]) -> HashSet<Key> {
    let inputs = s.people_inputs(ev).unwrap();
    faces
        .iter()
        .map(|id| {
            let f = inputs.faces.iter().find(|f| f.id == *id).expect("face");
            key(&f.rel_path, &f.embedding)
        })
        .collect()
}

fn pin_keys(s: &Store, ev: EventId, person: i64, is: bool) -> HashSet<Key> {
    s.people_inputs(ev)
        .unwrap()
        .pins
        .into_iter()
        .filter(|p| p.person_id == person && p.is == is)
        .map(|p| key(&p.rel_path, &p.embedding))
        .collect()
}

/// The person is pinned and its `is` pins are exactly these faces.
fn assert_pinned(s: &Store, ev: EventId, person: i64, faces: &[FaceId], what: &str) {
    let row = person_row(s, ev, person).unwrap_or_else(|| panic!("{what}: person exists"));
    assert!(row.pinned, "{what}: person {person} is pinned");
    assert_eq!(
        pin_keys(s, ev, person, true),
        face_keys(s, ev, faces),
        "{what}: is pins of {person}"
    );
}

fn photo_paths(s: &Store, ev: EventId, ids: &[PhotoId]) -> Vec<String> {
    s.get_photos_by_ids(ev, ids)
        .unwrap()
        .into_iter()
        .map(|p| p.rel_path)
        .collect()
}

fn photo_id(s: &Store, ev: EventId, rel_path: &str) -> PhotoId {
    s.list_photos(ev, 0, 1000)
        .unwrap()
        .into_iter()
        .find(|p| p.rel_path == rel_path)
        .expect("photo")
        .id
}

fn guest(s: &Store, ev: EventId, token: u8, link_id: Option<i64>) -> GuestId {
    s.create_guest(NewGuest {
        event_id: ev,
        name: format!("g{token}"),
        contact: Default::default(),
        token_hash: [token; 32],
        password_version: 1,
        ip: None,
        country: None,
        user_agent: None,
        now: 1,
        link_id,
    })
    .unwrap()
    .id
}

fn rename(name: &str) -> PersonPatch {
    PersonPatch {
        name: Some(Some(name.into())),
        ..Default::default()
    }
}

fn family_status(status: FamilyStatus) -> FamilyPatch {
    FamilyPatch {
        status: Some(status),
        name: None,
    }
}

fn query(group: PersonGroupFilter, with: &[i64], main_only: bool) -> PersonQuery {
    PersonQuery {
        group,
        with: with.to_vec(),
        main_only,
        offset: 0,
        limit: 100,
    }
}

#[test]
fn apply_grouping_creates_people_and_assigns_faces() {
    let s = store();
    let (ev, faces) = seed(&s);
    let before = s.people_inputs(ev).unwrap();
    assert_eq!(before.rev, 0);
    assert_eq!(before.faces.len(), 7);
    assert_eq!(before.max_face_id, *faces.iter().max().unwrap());
    assert!(before.people.is_empty());
    assert!(before.faces.iter().all(|f| f.person_id.is_none()));
    assert!(before.faces.iter().all(|f| f.signals.is_some()));
    assert_eq!(s.count_ungrouped_faces(ev).unwrap(), 7);

    let groups = [&A[..], &B[..], &C[..]].map(|idx| GroupWrite {
        person: None,
        faces: ids(&faces, idx),
    });
    let out = s
        .apply_grouping(
            ev,
            0,
            cut(&s, ev),
            &groups,
            &[(0, 2, 0.42)],
            &[vec![1, 0]],
            10,
        )
        .unwrap()
        .expect("fresh revision");
    assert_eq!(out.len(), 3);
    let [a, b, c] = [out[0], out[1], out[2]];
    assert_eq!(HashSet::from([a, b, c]).len(), 3);

    let inputs = s.people_inputs(ev).unwrap();
    assert_eq!(inputs.rev, 0, "a regroup is not a correction");
    for (idx, want) in [(&A[..], a), (&B[..], b), (&C[..], c)] {
        for &i in idx {
            assert_eq!(person_of(&s, ev, faces[i]), Some(want));
        }
    }
    assert!(
        inputs
            .people
            .iter()
            .all(|p| !p.pinned && p.created_at == 10)
    );
    assert_eq!(s.count_ungrouped_faces(ev).unwrap(), 0);

    let people = s.list_people(ev, RATIO).unwrap();
    assert_eq!(people.len(), 3);
    let pa = person(&s, ev, a).unwrap();
    assert_eq!((pa.face_count, pa.photo_count), (3, 3));
    // The strongest of A's faces is the one in ab.jpg (0.95 at 100 px).
    assert_eq!(pa.cover_face_id, Some(faces[2]));
    let pb = person(&s, ev, b).unwrap();
    assert_eq!((pb.face_count, pb.photo_count), (3, 3));
    assert_eq!(person(&s, ev, c).unwrap().face_count, 1);

    assert_eq!(
        s.list_merge_suggestions(ev).unwrap(),
        vec![MergeSuggestion {
            a: a.min(c),
            b: a.max(c),
            score: 0.42
        }]
    );
    let families = s.list_families(ev).unwrap();
    assert_eq!(families.len(), 1);
    assert_eq!(families[0].status, FamilyStatus::Suggested);
    let mut members = vec![a, b];
    members.sort();
    assert_eq!(families[0].person_ids, members);
}

#[test]
fn faces_in_no_group_lose_their_person() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, c] = group(&s, ev, &faces);
    // A loses its face in a2.jpg, C is in no group at all.
    let groups = [
        GroupWrite {
            person: Some(a),
            faces: ids(&faces, &[0, 2]),
        },
        GroupWrite {
            person: Some(b),
            faces: ids(&faces, &B),
        },
    ];
    let out = s
        .apply_grouping(ev, rev(&s, ev), cut(&s, ev), &groups, &[], &[], 20)
        .unwrap()
        .unwrap();
    assert_eq!(out, vec![a, b]);
    assert_eq!(person_of(&s, ev, faces[1]), None);
    assert_eq!(person_of(&s, ev, faces[6]), None);
    assert_eq!(person_of(&s, ev, faces[0]), Some(a));
    assert_eq!(s.count_ungrouped_faces(ev).unwrap(), 2);
    assert_eq!(person(&s, ev, a).unwrap().face_count, 2);
    assert!(person(&s, ev, c).is_none(), "C had no face left");
}

#[test]
fn unpinned_people_without_faces_are_deleted_and_pinned_ones_stay() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, c] = group(&s, ev, &faces);
    s.patch_person(ev, b, &rename("Bea")).unwrap();
    let groups = [GroupWrite {
        person: Some(a),
        faces: ids(&faces, &A),
    }];
    s.apply_grouping(ev, rev(&s, ev), cut(&s, ev), &groups, &[], &[], 30)
        .unwrap()
        .unwrap();
    let listed: Vec<i64> = s
        .list_people(ev, RATIO)
        .unwrap()
        .iter()
        .map(|p| p.id)
        .collect();
    assert!(listed.contains(&a));
    assert!(!listed.contains(&c), "unpinned C without faces is deleted");
    let pb = person(&s, ev, b).expect("pinned B stays");
    assert_eq!(pb.name.as_deref(), Some("Bea"));
    assert!(pb.pinned);
    assert_eq!(pb.face_count, 0);
    assert_eq!(pb.cover_face_id, None);
    assert_eq!(
        pin_keys(&s, ev, b, true),
        face_keys(&s, ev, &ids(&faces, &B))
    );
}

#[test]
fn a_stale_regroup_writes_nothing() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, c] = group(&s, ev, &faces);
    let inputs = s.people_inputs(ev).unwrap();
    s.patch_person(ev, a, &rename("Asha")).unwrap();
    // A stale result that would move every face into one new person.
    let groups = [GroupWrite {
        person: None,
        faces: faces.clone(),
    }];
    let out = s
        .apply_grouping(
            ev,
            inputs.rev,
            inputs.max_face_id,
            &groups,
            &[(0, 0, 0.9)],
            &[vec![0]],
            40,
        )
        .unwrap();
    assert_eq!(out, None);
    assert_eq!(rev(&s, ev), inputs.rev + 1);
    let people = s.list_people(ev, RATIO).unwrap();
    assert_eq!(people.len(), 3);
    assert_eq!(person(&s, ev, a).unwrap().name.as_deref(), Some("Asha"));
    for (idx, want) in [(&A[..], a), (&B[..], b), (&C[..], c)] {
        for &i in idx {
            assert_eq!(person_of(&s, ev, faces[i]), Some(want));
        }
    }
    assert!(s.list_families(ev).unwrap().is_empty());
}

#[test]
fn every_correction_bumps_the_revision_and_pins() {
    type Action = fn(&Store, EventId, &[FaceId], [i64; 3]);
    let actions: Vec<(&str, Action)> = vec![
        ("rename", |s, ev, f, [a, ..]| {
            let row = s.patch_person(ev, a, &rename("Asha")).unwrap();
            assert_eq!(row.name.as_deref(), Some("Asha"));
            assert_pinned(s, ev, a, &ids(f, &A), "rename");
        }),
        ("hide", |s, ev, f, [a, ..]| {
            let patch = PersonPatch {
                hidden: Some(true),
                ..Default::default()
            };
            assert!(s.patch_person(ev, a, &patch).unwrap().hidden);
            assert!(person(s, ev, a).unwrap().hidden, "hidden people are listed");
            assert_pinned(s, ev, a, &ids(f, &A), "hide");
        }),
        ("couple", |s, ev, f, [a, ..]| {
            let patch = PersonPatch {
                is_couple: Some(true),
                ..Default::default()
            };
            assert!(s.patch_person(ev, a, &patch).unwrap().is_couple);
            assert_pinned(s, ev, a, &ids(f, &A), "couple");
        }),
        ("merge", |s, ev, f, [a, b, _]| {
            s.merge_people(ev, a, &[b]).unwrap();
            let all: Vec<FaceId> = ids(f, &A).into_iter().chain(ids(f, &B)).collect();
            assert_pinned(s, ev, a, &all, "merge");
        }),
        ("split", |s, ev, f, [a, ..]| {
            let new = s
                .split_faces(ev, &[f[2]], SplitTo::New, None, 50)
                .unwrap()
                .expect("a new person");
            assert_pinned(s, ev, new, &[f[2]], "split target");
            assert_pinned(s, ev, a, &ids(f, &[0, 1]), "split source");
            assert_eq!(pin_keys(s, ev, a, false), face_keys(s, ev, &[f[2]]));
        }),
        ("distinct", |s, ev, f, [a, b, _]| {
            s.mark_distinct(ev, b, a).unwrap();
            assert_pinned(s, ev, a, &ids(f, &A), "distinct a");
            assert_pinned(s, ev, b, &ids(f, &B), "distinct b");
        }),
        ("accept family", |s, ev, f, [a, b, _]| {
            let family = s.list_families(ev).unwrap()[0].id;
            let out = s
                .patch_family(ev, family, &family_status(FamilyStatus::Accepted))
                .unwrap();
            assert_eq!(out.status, FamilyStatus::Accepted);
            assert_pinned(s, ev, a, &ids(f, &A), "family a");
            assert_pinned(s, ev, b, &ids(f, &B), "family b");
        }),
        ("create link", |s, ev, f, [a, ..]| {
            s.create_link(ev, LinkKind::Person, a, "tok", 60).unwrap();
            assert_pinned(s, ev, a, &ids(f, &A), "link");
        }),
    ];
    for (name, action) in actions {
        let s = store();
        let (ev, faces) = seed(&s);
        let people = group_with(&s, ev, &faces, &[vec![0, 1]]);
        for p in people {
            assert!(!person_row(&s, ev, p).unwrap().pinned);
        }
        let before = rev(&s, ev);
        action(&s, ev, &faces, people);
        assert_eq!(rev(&s, ev), before + 1, "{name} bumps people_rev once");
        // Untouched people stay unpinned.
        if !matches!(name, "merge" | "distinct" | "accept family") {
            assert!(!person_row(&s, ev, people[1]).unwrap().pinned, "{name}");
        }
    }
}

#[test]
fn pins_hold_at_most_the_strongest_faces() {
    let s = store();
    let ev = event(&s, "many");
    let mut faces = Vec::new();
    for i in 0..25 {
        // Face strength grows with i: the last 20 are the strongest.
        let (_, f) = add(
            &s,
            ev,
            &format!("p{i:02}.jpg"),
            &[face(0, i, 10.0, 50.0 + i as f32, 0.9)],
        );
        faces.push(f[0]);
    }
    let out = s
        .apply_grouping(
            ev,
            0,
            cut(&s, ev),
            &[GroupWrite {
                person: None,
                faces: faces.clone(),
            }],
            &[],
            &[],
            1,
        )
        .unwrap()
        .unwrap();
    s.patch_person(ev, out[0], &rename("Many")).unwrap();
    assert_pinned(&s, ev, out[0], &faces[5..], "strongest 20");
    // A second action does not add more pins: the person already has `is` pins.
    s.patch_person(ev, out[0], &rename("Many again")).unwrap();
    assert_eq!(pin_keys(&s, ev, out[0], true).len(), 20);
    assert_eq!(
        s.people_inputs(ev)
            .unwrap()
            .pins
            .iter()
            .filter(|p| p.person_id == out[0])
            .count(),
        20
    );
}

#[test]
fn merge_moves_everything() {
    let s = store();
    let (ev, faces) = seed(&s);
    // Families: {B, C}.
    let [a, b, c] = group_with(&s, ev, &faces, &[vec![1, 2]]);
    let family = s.list_families(ev).unwrap()[0].id;
    s.patch_family(ev, family, &family_status(FamilyStatus::Accepted))
        .unwrap();
    s.patch_person(ev, b, &rename("Bea")).unwrap();
    let link = s.create_link(ev, LinkKind::Person, b, "tok-b", 5).unwrap();
    let b_pins = pin_keys(&s, ev, b, true);
    assert_eq!(b_pins.len(), 3);

    let before = rev(&s, ev);
    let row = s.merge_people(ev, a, &[b]).unwrap();
    assert_eq!(row.id, a);
    assert!(row.pinned);
    assert_eq!(rev(&s, ev), before + 1);

    for &i in A.iter().chain(&B) {
        assert_eq!(person_of(&s, ev, faces[i]), Some(a));
    }
    assert!(person_row(&s, ev, b).is_none(), "from is gone");
    assert!(
        s.people_inputs(ev)
            .unwrap()
            .pins
            .iter()
            .all(|p| p.person_id != b)
    );
    assert!(pin_keys(&s, ev, a, true).is_superset(&b_pins));
    let pa = person(&s, ev, a).unwrap();
    assert_eq!(pa.face_count, 6);
    assert_eq!(
        pa.name.as_deref(),
        Some("Bea"),
        "into had no name: it takes from's"
    );

    let link_now = s.link_by_token(ev, "tok-b").unwrap().unwrap();
    assert_eq!(link_now.id, link.id);
    assert_eq!(link_now.person_id, Some(a));
    assert!(s.link_live(link.id).unwrap());
    assert_eq!(
        photo_paths(&s, ev, &s.link_photo_ids(link.id, RATIO).unwrap()),
        ["a1.jpg", "a2.jpg", "ab.jpg", "b1.jpg", "b2.jpg"]
    );

    let fam = s.list_families(ev).unwrap();
    let mut members = vec![a, c];
    members.sort();
    assert_eq!(fam[0].person_ids, members);

    // Refused merges change nothing.
    let before = rev(&s, ev);
    assert!(matches!(
        s.merge_people(ev, a, &[a]),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(s.merge_people(ev, a, &[]), Err(Error::Invalid(_))));
    let other = event(&s, "other");
    let (_, other_faces) = seed_into(&s, other);
    let [oa, ..] = group(&s, other, &other_faces);
    assert!(matches!(
        s.merge_people(ev, a, &[c, oa]),
        Err(Error::NotFound)
    ));
    assert!(matches!(s.merge_people(ev, oa, &[c]), Err(Error::NotFound)));
    assert_eq!(rev(&s, ev), before);
    assert!(person(&s, ev, c).is_some(), "a refused merge rolls back");
    assert!(person(&s, other, oa).is_some());
}

#[test]
fn split_writes_is_not_pins_and_can_target_new_existing_or_nobody() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, c] = group(&s, ev, &faces);
    let r0 = rev(&s, ev);

    // New.
    let new = s
        .split_faces(ev, &[faces[0]], SplitTo::New, None, 70)
        .unwrap()
        .expect("new person");
    assert!(![a, b, c].contains(&new));
    assert_eq!(person_of(&s, ev, faces[0]), Some(new));
    assert_eq!(pin_keys(&s, ev, a, false), face_keys(&s, ev, &[faces[0]]));
    assert_eq!(pin_keys(&s, ev, new, true), face_keys(&s, ev, &[faces[0]]));
    let row = person_row(&s, ev, new).unwrap();
    assert!(row.pinned);
    assert_eq!(row.created_at, 70);
    assert_eq!(rev(&s, ev), r0 + 1);

    // An existing person.
    let to_b = s
        .split_faces(ev, &[faces[1]], SplitTo::Person, Some(b), 71)
        .unwrap();
    assert_eq!(to_b, Some(b));
    assert_eq!(person_of(&s, ev, faces[1]), Some(b));
    assert_eq!(
        pin_keys(&s, ev, a, false),
        face_keys(&s, ev, &[faces[0], faces[1]])
    );
    assert!(pin_keys(&s, ev, b, true).is_superset(&face_keys(&s, ev, &[faces[1]])));
    assert!(person_row(&s, ev, b).unwrap().pinned);
    assert_eq!(rev(&s, ev), r0 + 2);

    // Refused: into the person they leave, or `person` without an id.
    assert!(matches!(
        s.split_faces(ev, &[faces[4]], SplitTo::Person, Some(b), 72),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.split_faces(ev, &[faces[4]], SplitTo::Person, None, 72),
        Err(Error::Invalid(_))
    ));
    assert_eq!(person_of(&s, ev, faces[4]), Some(b));
    assert_eq!(rev(&s, ev), r0 + 2);

    // Nobody.
    let none = s
        .split_faces(ev, &[faces[6]], SplitTo::Nobody, None, 73)
        .unwrap();
    assert_eq!(none, None);
    assert_eq!(person_of(&s, ev, faces[6]), None);
    assert_eq!(pin_keys(&s, ev, c, false), face_keys(&s, ev, &[faces[6]]));
    assert!(person_row(&s, ev, c).unwrap().pinned, "C keeps its row");
    assert_eq!(rev(&s, ev), r0 + 3);

    // A face of another event is refused.
    let other = event(&s, "other");
    let (_, other_faces) = seed_into(&s, other);
    assert!(matches!(
        s.split_faces(ev, &[other_faces[0]], SplitTo::Nobody, None, 74),
        Err(Error::NotFound)
    ));
}

#[test]
fn moving_a_face_back_drops_the_contradicting_pin() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, _] = group(&s, ev, &faces);
    s.split_faces(ev, &[faces[0]], SplitTo::Person, Some(b), 1)
        .unwrap();
    assert_eq!(pin_keys(&s, ev, a, false).len(), 1);
    s.split_faces(ev, &[faces[0]], SplitTo::Person, Some(a), 2)
        .unwrap();
    assert!(
        pin_keys(&s, ev, a, false).is_empty(),
        "the face is A's again"
    );
    assert!(pin_keys(&s, ev, a, true).contains(&key("a1.jpg", &emb(0, 1))));
    assert!(!pin_keys(&s, ev, b, true).contains(&key("a1.jpg", &emb(0, 1))));
    assert_eq!(pin_keys(&s, ev, b, false), face_keys(&s, ev, &[faces[0]]));
}

#[test]
fn distinct_pairs_are_stored_once_and_drop_their_suggestion() {
    let s = store();
    let (ev, faces) = seed(&s);
    let groups = [&A[..], &B[..], &C[..]].map(|idx| GroupWrite {
        person: None,
        faces: ids(&faces, idx),
    });
    let out = s
        .apply_grouping(
            ev,
            0,
            cut(&s, ev),
            &groups,
            &[(1, 0, 0.5), (0, 2, 0.4)],
            &[],
            1,
        )
        .unwrap()
        .unwrap();
    let [a, b, c] = [out[0], out[1], out[2]];
    assert_eq!(s.list_merge_suggestions(ev).unwrap().len(), 2);
    s.mark_distinct(ev, b, a).unwrap();
    s.mark_distinct(ev, a, b).unwrap();
    let inputs = s.people_inputs(ev).unwrap();
    assert_eq!(inputs.distinct, vec![(a.min(b), a.max(b))]);
    let left = s.list_merge_suggestions(ev).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].a, left[0].b), (a.min(c), a.max(c)));
    assert!(matches!(s.mark_distinct(ev, a, a), Err(Error::Invalid(_))));
    assert!(matches!(
        s.mark_distinct(ev, a, 999_999),
        Err(Error::NotFound)
    ));
    // A regroup does not suggest a pair marked distinct.
    let groups = [a, b, c]
        .iter()
        .zip([&A[..], &B[..], &C[..]])
        .map(|(&p, idx)| GroupWrite {
            person: Some(p),
            faces: ids(&faces, idx),
        })
        .collect::<Vec<_>>();
    s.apply_grouping(
        ev,
        rev(&s, ev),
        cut(&s, ev),
        &groups,
        &[(0, 1, 0.6)],
        &[],
        2,
    )
    .unwrap()
    .unwrap();
    assert!(s.list_merge_suggestions(ev).unwrap().is_empty());
}

#[test]
fn deleting_a_photo_drops_its_faces_from_people_without_touching_pins() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, ..] = group(&s, ev, &faces);
    s.patch_person(ev, a, &rename("Asha")).unwrap();
    let pins = pin_keys(&s, ev, a, true);
    assert_eq!(pins.len(), 3);
    let before = person(&s, ev, a).unwrap();
    assert_eq!((before.face_count, before.photo_count), (3, 3));

    s.delete_photos(&[photo_id(&s, ev, "a1.jpg")]).unwrap();
    let after = person(&s, ev, a).unwrap();
    assert_eq!((after.face_count, after.photo_count), (2, 2));
    assert_eq!(pin_keys(&s, ev, a, true), pins, "pins are kept by path");
    assert!(pins.contains(&key("a1.jpg", &emb(0, 1))));
}

#[test]
fn person_photo_filters() {
    let s = store();
    let ev = event(&s, "filters");
    // A alone; A with B; A in a group of six; A small behind B.
    let (_, alone) = add(&s, ev, "1-alone.jpg", &[face(0, 1, 10.0, 100.0, 0.9)]);
    let (_, with) = add(
        &s,
        ev,
        "2-with.jpg",
        &[face(0, 2, 10.0, 100.0, 0.9), face(1, 3, 200.0, 100.0, 0.9)],
    );
    let group_faces: Vec<NewFace> = (0..6)
        .map(|i| {
            face(
                if i == 0 { 0 } else { i + 1 },
                10 + i,
                10.0 + 110.0 * i as f32,
                100.0,
                0.9,
            )
        })
        .collect();
    let (_, group6) = add(&s, ev, "3-group.jpg", &group_faces);
    let (_, bg) = add(
        &s,
        ev,
        "4-bg.jpg",
        &[face(1, 4, 10.0, 100.0, 0.9), face(0, 5, 300.0, 20.0, 0.9)],
    );
    let mut groups = vec![
        GroupWrite {
            person: None,
            faces: vec![alone[0], with[0], group6[0], bg[1]],
        },
        GroupWrite {
            person: None,
            faces: vec![with[1], bg[0]],
        },
    ];
    for f in &group6[1..] {
        groups.push(GroupWrite {
            person: None,
            faces: vec![*f],
        });
    }
    let out = s
        .apply_grouping(ev, 0, cut(&s, ev), &groups, &[], &[], 1)
        .unwrap()
        .unwrap();
    let (a, b, c) = (out[0], out[1], out[2]);

    let names = |q: PersonQuery| -> (Vec<String>, u32) {
        let (rows, total) = s.person_photos(ev, a, RATIO, &q).unwrap();
        (rows.into_iter().map(|p| p.rel_path).collect(), total)
    };
    let all = ["1-alone.jpg", "2-with.jpg", "3-group.jpg", "4-bg.jpg"];
    assert_eq!(
        names(query(PersonGroupFilter::Any, &[], false)),
        (all.map(String::from).to_vec(), 4)
    );
    let main = |g, with: &[i64], m| names(query(g, with, m)).0;
    assert_eq!(
        main(PersonGroupFilter::Any, &[], true),
        ["1-alone.jpg", "2-with.jpg", "3-group.jpg"]
    );
    assert_eq!(
        main(PersonGroupFilter::Alone, &[], false),
        ["1-alone.jpg", "4-bg.jpg"]
    );
    assert_eq!(main(PersonGroupFilter::Alone, &[], true), ["1-alone.jpg"]);
    assert_eq!(
        main(PersonGroupFilter::WithOthers, &[], false),
        ["2-with.jpg"]
    );
    assert_eq!(main(PersonGroupFilter::Group, &[], false), ["3-group.jpg"]);
    assert_eq!(
        main(PersonGroupFilter::Any, &[b], false),
        ["2-with.jpg", "4-bg.jpg"]
    );
    assert_eq!(main(PersonGroupFilter::Any, &[b], true), ["2-with.jpg"]);
    assert_eq!(main(PersonGroupFilter::Any, &[c], false), ["3-group.jpg"]);
    assert!(main(PersonGroupFilter::Any, &[b, c], false).is_empty());

    let page = PersonQuery {
        offset: 1,
        limit: 2,
        ..query(PersonGroupFilter::Any, &[], false)
    };
    assert_eq!(
        names(page),
        (vec!["2-with.jpg".to_string(), "3-group.jpg".to_string()], 4)
    );

    let pa = person(&s, ev, a).unwrap();
    assert_eq!((pa.face_count, pa.photo_count), (4, 3));
    let (faces_page, total) = s.person_faces(ev, a, 1, 2).unwrap();
    assert_eq!(total, 4);
    assert_eq!(faces_page.len(), 2);
    assert!(matches!(
        s.person_photos(
            ev,
            999_999,
            RATIO,
            &query(PersonGroupFilter::Any, &[], false)
        ),
        Err(Error::NotFound)
    ));
}

#[test]
fn faces_and_their_boxes() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, ..] = group(&s, ev, &faces);
    let (items, total) = s.person_faces(ev, a, 0, 10).unwrap();
    assert_eq!(total, 3);
    let got: Vec<FaceId> = items.iter().map(|f| f.face_id).collect();
    assert_eq!(got, ids(&faces, &A), "ordered by the photo's path");
    assert_eq!(items[0].photo_id, photo_id(&s, ev, "a1.jpg"));

    let (photo, bbox, w, h) = s.face_box(ev, faces[3]).unwrap().unwrap();
    assert_eq!(photo, photo_id(&s, ev, "ab.jpg"));
    assert_eq!(
        bbox,
        BBox {
            x: 300.0,
            y: 10.0,
            w: 100.0,
            h: 100.0
        }
    );
    assert_eq!((w, h), (800, 600));
    let other = event(&s, "other");
    assert_eq!(s.face_box(other, faces[3]).unwrap(), None);
}

#[test]
fn attach_faces_gives_new_faces_a_person_without_a_bump() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, _] = group(&s, ev, &faces);
    let (_, new) = add(
        &s,
        ev,
        "new.jpg",
        &[face(0, 8, 10.0, 100.0, 0.9), face(1, 9, 200.0, 100.0, 0.9)],
    );
    let before = rev(&s, ev);
    s.attach_faces(&[(new[0], a), (new[1], b)]).unwrap();
    assert_eq!(person_of(&s, ev, new[0]), Some(a));
    assert_eq!(person_of(&s, ev, new[1]), Some(b));
    assert_eq!(rev(&s, ev), before);
    // A person of another event is not given.
    let other = event(&s, "other");
    let (_, other_faces) = seed_into(&s, other);
    let [oa, ..] = group(&s, other, &other_faces);
    s.attach_faces(&[(new[0], oa)]).unwrap();
    assert_eq!(person_of(&s, ev, new[0]), Some(a));
}

#[test]
fn suggested_families_are_replaced_but_decisions_stay() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, c] = group_with(&s, ev, &faces, &[vec![0, 1], vec![1, 2]]);
    let fams = s.list_families(ev).unwrap();
    assert_eq!(fams.len(), 2);
    let find = |members: &[i64]| {
        let mut m = members.to_vec();
        m.sort();
        s.list_families(ev)
            .unwrap()
            .into_iter()
            .filter(|f| f.person_ids == m)
            .collect::<Vec<_>>()
    };
    let ab = find(&[a, b])[0].id;
    let bc = find(&[b, c])[0].id;
    s.patch_family(ev, ab, &family_status(FamilyStatus::Dismissed))
        .unwrap();
    let named = s
        .patch_family(
            ev,
            bc,
            &FamilyPatch {
                status: Some(FamilyStatus::Accepted),
                name: Some(Some("The Bs".into())),
            },
        )
        .unwrap();
    assert_eq!(named.name.as_deref(), Some("The Bs"));

    let regroup = |families: &[Vec<usize>]| {
        let groups: Vec<GroupWrite> = [a, b, c]
            .iter()
            .zip([&A[..], &B[..], &C[..]])
            .map(|(&p, idx)| GroupWrite {
                person: Some(p),
                faces: ids(&faces, idx),
            })
            .collect();
        s.apply_grouping(ev, rev(&s, ev), cut(&s, ev), &groups, &[], families, 2)
            .unwrap()
            .unwrap();
    };
    // The dismissed set is suggested again: not stored twice. {B, C} is no longer suggested.
    regroup(&[vec![1, 0]]);
    let fams = s.list_families(ev).unwrap();
    assert_eq!(fams.len(), 2);
    assert_eq!(find(&[a, b])[0].status, FamilyStatus::Dismissed);
    let kept = &find(&[b, c])[0];
    assert_eq!(kept.status, FamilyStatus::Accepted);
    assert_eq!(kept.name.as_deref(), Some("The Bs"));

    regroup(&[vec![0, 2]]);
    let fresh = find(&[a, c]);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].status, FamilyStatus::Suggested);
    regroup(&[]);
    assert!(find(&[a, c]).is_empty(), "old suggestions are replaced");
    assert_eq!(s.list_families(ev).unwrap().len(), 2);

    assert!(matches!(
        s.patch_family(ev, 999_999, &family_status(FamilyStatus::Accepted)),
        Err(Error::NotFound)
    ));
}

#[test]
fn links() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, c] = group_with(&s, ev, &faces, &[vec![0, 2]]);
    let other = event(&s, "other");
    let (_, other_faces) = seed_into(&s, other);
    let [oa, ..] = group(&s, other, &other_faces);

    let link = s.create_link(ev, LinkKind::Person, a, "t1", 100).unwrap();
    assert_eq!(link.event_id, ev);
    assert_eq!(link.person_id, Some(a));
    assert_eq!(link.family_id, None);
    assert_eq!(link.created_at, 100);
    assert_eq!(link.revoked_at, None);
    let other_link = s
        .create_link(other, LinkKind::Person, oa, "t2", 100)
        .unwrap();
    assert_eq!(s.link_by_token(ev, "t1").unwrap(), Some(link.clone()));
    assert_eq!(s.link_by_token(ev, "t2").unwrap(), None);
    assert_eq!(s.link_by_token(other, "t1").unwrap(), None);
    assert!(s.link_live(link.id).unwrap());
    assert!(!s.link_live(999_999).unwrap());
    assert!(matches!(
        s.create_link(ev, LinkKind::Person, oa, "t3", 1),
        Err(Error::NotFound)
    ));

    // Labels.
    assert_eq!(
        s.link_label(link.id).unwrap().as_deref(),
        Some("Photos picked for you")
    );
    s.patch_person(ev, a, &rename("Asha")).unwrap();
    assert_eq!(s.link_label(link.id).unwrap().as_deref(), Some("Asha"));
    assert_eq!(s.link_label(999_999).unwrap(), None);

    // Photos: shared ones where A is a main subject.
    let (_, bg) = add(
        &s,
        ev,
        "a3-bg.jpg",
        &[face(1, 8, 10.0, 200.0, 0.9), face(0, 9, 400.0, 30.0, 0.9)],
    );
    s.attach_faces(&[(bg[0], b), (bg[1], a)]).unwrap();
    s.set_photos_excluded(ev, &[photo_id(&s, ev, "a2.jpg")], true, 1)
        .unwrap();
    assert_eq!(
        photo_paths(&s, ev, &s.link_photo_ids(link.id, RATIO).unwrap()),
        ["a1.jpg", "ab.jpg"]
    );

    // Visits: guests who came in through the link.
    guest(&s, ev, 1, Some(link.id));
    guest(&s, ev, 2, Some(link.id));
    guest(&s, ev, 3, None);
    let listed = s.list_links(ev).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, link);
    assert_eq!(listed[0].1, "Asha");
    assert_eq!(listed[0].2, 2);

    // Family links need an accepted family; the label and photos follow the members.
    let family = s.list_families(ev).unwrap()[0].id;
    assert!(matches!(
        s.create_link(ev, LinkKind::Family, family, "f1", 1),
        Err(Error::Invalid(code)) if code == "family_not_accepted"
    ));
    s.patch_family(ev, family, &family_status(FamilyStatus::Accepted))
        .unwrap();
    let flink = s
        .create_link(ev, LinkKind::Family, family, "f1", 2)
        .unwrap();
    assert_eq!(flink.family_id, Some(family));
    assert_eq!(
        s.link_label(flink.id).unwrap().as_deref(),
        Some("Family photos")
    );
    assert_eq!(
        photo_paths(&s, ev, &s.link_photo_ids(flink.id, RATIO).unwrap()),
        ["a1.jpg", "ab.jpg", "c1.jpg"]
    );
    s.patch_family(
        ev,
        family,
        &FamilyPatch {
            status: None,
            name: Some(Some("Asha and Cy".into())),
        },
    )
    .unwrap();
    assert_eq!(
        s.link_label(flink.id).unwrap().as_deref(),
        Some("Asha and Cy")
    );

    // Revoking.
    assert_eq!(s.revoke_link(other, link.id, 5).unwrap(), None);
    let revoked = s.revoke_link(ev, link.id, 200).unwrap().unwrap();
    assert_eq!(revoked.revoked_at, Some(200));
    assert!(!s.link_live(link.id).unwrap());
    assert!(s.link_photo_ids(link.id, RATIO).unwrap().is_empty());
    let again = s.revoke_link(ev, link.id, 300).unwrap().unwrap();
    assert_eq!(again.revoked_at, Some(200), "the first revocation is kept");
    assert!(s.link_live(other_link.id).unwrap());

    // A link to C dies with C (the event goes, and with it the person).
    let clink = s.create_link(ev, LinkKind::Person, c, "t4", 3).unwrap();
    assert!(s.link_live(clink.id).unwrap());
    s.delete_event(ev).unwrap();
    assert!(!s.link_live(clink.id).unwrap());
    assert!(s.link_photo_ids(clink.id, RATIO).unwrap().is_empty());
    assert!(s.link_live(other_link.id).unwrap());
}

#[test]
fn not_me_is_per_guest_and_goes_with_the_guest() {
    let s = store();
    let (ev, _) = seed(&s);
    let p1 = photo_id(&s, ev, "a1.jpg");
    let p2 = photo_id(&s, ev, "a2.jpg");
    let g1 = guest(&s, ev, 1, None);
    let g2 = guest(&s, ev, 2, None);
    s.set_not_me(g1, p1, true).unwrap();
    s.set_not_me(g1, p1, true).unwrap();
    s.set_not_me(g1, p2, true).unwrap();
    assert_eq!(s.not_me_ids(g1).unwrap(), HashSet::from([p1, p2]));
    assert!(s.not_me_ids(g2).unwrap().is_empty());
    s.set_not_me(g1, p2, false).unwrap();
    s.set_not_me(g2, p2, false).unwrap();
    assert_eq!(s.not_me_ids(g1).unwrap(), HashSet::from([p1]));
    s.delete_event(ev).unwrap();
    assert!(s.not_me_ids(g1).unwrap().is_empty());
}

#[test]
fn a_family_link_lives_only_while_the_family_is_accepted() {
    let s = store();
    let (ev, faces) = seed(&s);
    group_with(&s, ev, &faces, &[vec![0, 2]]);
    let family = s.list_families(ev).unwrap()[0].id;
    s.patch_family(ev, family, &family_status(FamilyStatus::Accepted))
        .unwrap();
    let link = s.create_link(ev, LinkKind::Family, family, "f", 1).unwrap();
    assert!(s.link_live(link.id).unwrap());
    assert!(!s.link_photo_ids(link.id, RATIO).unwrap().is_empty());

    for status in [FamilyStatus::Dismissed, FamilyStatus::Suggested] {
        s.patch_family(ev, family, &family_status(status)).unwrap();
        assert!(!s.link_live(link.id).unwrap(), "{status:?}");
        assert!(s.link_photo_ids(link.id, RATIO).unwrap().is_empty());
    }

    s.patch_family(ev, family, &family_status(FamilyStatus::Accepted))
        .unwrap();
    assert!(s.link_live(link.id).unwrap(), "accepting again revives it");
    assert_eq!(
        photo_paths(&s, ev, &s.link_photo_ids(link.id, RATIO).unwrap()),
        ["a1.jpg", "a2.jpg", "ab.jpg", "c1.jpg"]
    );
}

#[test]
fn a_face_attached_after_the_read_keeps_its_person() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, c] = group(&s, ev, &faces);
    let inputs = s.people_inputs(ev).unwrap();
    let (_, new) = add(&s, ev, "new.jpg", &[face(0, 8, 10.0, 100.0, 0.9)]);
    s.attach_faces(&[(new[0], a)]).unwrap();
    // The result computed from `inputs`: A lost its face in a2.jpg, C (the read's newest
    // face) is in no group.
    let groups = [
        GroupWrite {
            person: Some(a),
            faces: ids(&faces, &[0, 2]),
        },
        GroupWrite {
            person: Some(b),
            faces: ids(&faces, &B),
        },
    ];
    s.apply_grouping(ev, inputs.rev, inputs.max_face_id, &groups, &[], &[], 2)
        .unwrap()
        .unwrap();
    assert_eq!(
        person_of(&s, ev, new[0]),
        Some(a),
        "attached after the read"
    );
    assert_eq!(person_of(&s, ev, faces[1]), None, "read and left out");
    assert_eq!(
        person_of(&s, ev, faces[6]),
        None,
        "the newest face read, left out"
    );
    assert!(person(&s, ev, c).is_none());
    assert_eq!(person(&s, ev, a).unwrap().face_count, 3);
}

#[test]
fn merge_drops_pins_that_contradict_into() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, _] = group(&s, ev, &faces);
    // b1's face leaves B for A: "is not B" and "is A".
    s.split_faces(ev, &[faces[4]], SplitTo::Person, Some(a), 1)
        .unwrap();
    let b1 = face_keys(&s, ev, &[faces[4]]);
    assert_eq!(pin_keys(&s, ev, b, false), b1);
    assert!(pin_keys(&s, ev, a, true).is_superset(&b1));

    s.merge_people(ev, a, &[b]).unwrap();
    assert!(
        pin_keys(&s, ev, a, false).is_disjoint(&b1),
        "into holds no pin against its own face"
    );
    assert!(pin_keys(&s, ev, a, true).is_superset(&b1));
    for k in pin_keys(&s, ev, a, false) {
        assert!(!pin_keys(&s, ev, a, true).contains(&k), "{k:?}");
    }
}

#[test]
fn merging_into_an_empty_name_takes_the_other_name() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, _] = group(&s, ev, &faces);
    s.patch_person(ev, a, &rename("")).unwrap();
    s.patch_person(ev, b, &rename("Bea")).unwrap();
    let row = s.merge_people(ev, a, &[b]).unwrap();
    assert_eq!(row.name.as_deref(), Some("Bea"));
}

fn xrev(s: &Store, ev: EventId) -> i64 {
    s.exclusion_rev(ev).unwrap()
}

fn features(s: &Store, ev: EventId, patch: pf_core::api::EventFeaturesPatch) {
    s.update_event(
        ev,
        EventUpdate {
            features: Some(patch),
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn revoking_a_link_bumps_the_exclusion_revision_once() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, ..] = group(&s, ev, &faces);
    let link = s.create_link(ev, LinkKind::Person, a, "t", 1).unwrap();
    let before = xrev(&s, ev);
    s.revoke_link(ev, link.id, 5).unwrap();
    assert_eq!(xrev(&s, ev), before + 1, "a revoke reaches open pages");
    s.revoke_link(ev, link.id, 9).unwrap();
    assert_eq!(xrev(&s, ev), before + 1, "a second revoke changes nothing");
    assert_eq!(
        s.link_by_token(ev, "t").unwrap().unwrap().revoked_at,
        Some(5)
    );
    // A link of another event is not revoked and bumps nothing.
    let other = event(&s, "other");
    assert_eq!(s.revoke_link(other, link.id, 9).unwrap(), None);
    assert_eq!(xrev(&s, other), 0);
}

#[test]
fn access_settings_bump_the_exclusion_revision() {
    use pf_core::api::EventFeaturesPatch as P;
    let s = store();
    let ev = event(&s, "settings");
    let ev_row = s.get_event(ev).unwrap().unwrap();
    let f = ev_row.features;
    let mut want = xrev(&s, ev);

    let cases: [(&str, P); 3] = [
        (
            "person_links",
            P {
                person_links: Some(!f.person_links),
                ..Default::default()
            },
        ),
        (
            "guest_family",
            P {
                guest_family: Some(!f.guest_family),
                ..Default::default()
            },
        ),
        (
            "people_enabled",
            P {
                people_enabled: Some(!f.people_enabled),
                ..Default::default()
            },
        ),
    ];
    for (what, patch) in cases {
        features(&s, ev, patch.clone());
        want += 1;
        assert_eq!(xrev(&s, ev), want, "{what} changed");
        // The same value again is no change.
        features(&s, ev, patch);
        assert_eq!(xrev(&s, ev), want, "{what} unchanged");
    }
    // Settings that do not change access do not bump.
    features(
        &s,
        ev,
        P {
            upload_max_count: Some(7),
            ..Default::default()
        },
    );
    assert_eq!(xrev(&s, ev), want);
}

#[test]
fn a_family_entering_or_leaving_accepted_bumps_the_exclusion_revision() {
    let s = store();
    let (ev, faces) = seed(&s);
    group_with(&s, ev, &faces, &[vec![0, 2]]);
    let family = s.list_families(ev).unwrap()[0].id;
    let mut want = xrev(&s, ev);

    s.patch_family(ev, family, &family_status(FamilyStatus::Dismissed))
        .unwrap();
    assert_eq!(xrev(&s, ev), want, "suggested to dismissed");
    s.patch_family(ev, family, &family_status(FamilyStatus::Accepted))
        .unwrap();
    want += 1;
    assert_eq!(xrev(&s, ev), want, "into accepted");
    s.patch_family(ev, family, &family_status(FamilyStatus::Accepted))
        .unwrap();
    assert_eq!(xrev(&s, ev), want, "accepted again");
    s.patch_family(
        ev,
        family,
        &FamilyPatch {
            name: Some(Some("The Smiths".into())),
            status: None,
        },
    )
    .unwrap();
    assert_eq!(xrev(&s, ev), want, "a rename");
    s.patch_family(ev, family, &family_status(FamilyStatus::Dismissed))
        .unwrap();
    want += 1;
    assert_eq!(xrev(&s, ev), want, "out of accepted");
}

#[test]
fn merging_back_a_split_drops_every_is_not_pin_into_holds() {
    let s = store();
    let ev = event(&s, "big");
    // One person in 30 photos, more than `PIN_FACES_PER_ACTION` can carry.
    let n = pf_core::config::PIN_FACES_PER_ACTION + 10;
    let faces: Vec<FaceId> = (0..n)
        .map(|i| {
            add(
                &s,
                ev,
                &format!("p{i}.jpg"),
                &[face(0, i, 10.0, 100.0, 0.9)],
            )
            .1[0]
        })
        .collect();
    s.apply_grouping(
        ev,
        rev(&s, ev),
        cut(&s, ev),
        &[GroupWrite {
            person: None,
            faces: faces.clone(),
        }],
        &[],
        &[],
        1,
    )
    .unwrap();
    let greta = person_of(&s, ev, faces[0]).unwrap();
    // Most of her faces go to a new person, then come back.
    let moved = &faces[..n - 2];
    let new = s
        .split_faces(ev, moved, SplitTo::New, None, 2)
        .unwrap()
        .unwrap();
    assert_eq!(pin_keys(&s, ev, greta, false), face_keys(&s, ev, moved));
    s.merge_people(ev, greta, &[new]).unwrap();
    assert!(
        pin_keys(&s, ev, greta, false).is_empty(),
        "the merge is the later decision: no face is still 'not Greta'"
    );
    for &f in &faces {
        assert_eq!(person_of(&s, ev, f), Some(greta));
    }
}

#[test]
fn a_guest_can_take_a_link_later() {
    let s = store();
    let (ev, faces) = seed(&s);
    let [a, b, _] = group(&s, ev, &faces);
    let la = s.create_link(ev, LinkKind::Person, a, "ta", 1).unwrap();
    let lb = s.create_link(ev, LinkKind::Person, b, "tb", 1).unwrap();
    let g = guest(&s, ev, 1, None);
    assert_eq!(s.set_guest_link(g, la.id).unwrap().link_id, Some(la.id));
    assert_eq!(s.set_guest_link(g, lb.id).unwrap().link_id, Some(lb.id));
    assert_eq!(s.get_guest(g).unwrap().unwrap().link_id, Some(lb.id));
    assert!(matches!(
        s.set_guest_link(999_999, la.id),
        Err(Error::NotFound)
    ));
}
