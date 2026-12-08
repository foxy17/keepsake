//! Grouping faces into people: grades, the kNN graph, growth, the photo and pin constraints, pins
//! finding their faces again, stable ids, merge suggestions and live attaching.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Instant;

use pf_core::config::{
    ATTACH_MIN_DET, ATTACH_MIN_EYE_PX, MERGE_SUGGEST_BELOW, PEOPLE_KNN, SEED_MAX_YAW,
    SEED_MIN_BLUR, SEED_MIN_DET, SEED_MIN_FACE_PX, SEED_MIN_QUALITY,
};
use pf_core::types::{FaceExtras, FaceId, FaceSignals, PhotoId};
use pf_people::{
    FaceIn, Grade, Group, PersonKey, Pin, attach_one, cluster, grade, keep_ids, knn,
    merge_suggestions, resolve_pins,
};

const DIM: usize = 512;
/// The Normal grouping threshold.
const COS: f32 = 0.45;
/// Identity directions live in the first dimensions, noise in the rest.
const NOISE_FROM: usize = 64;

// ---- vectors ----

/// splitmix64: a small deterministic generator, so the tests need no crate.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [-1, 1).
    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32 / (1u64 << 23) as f32) - 1.0
    }
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter_mut().for_each(|x| *x /= n);
    v
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// A unit vector in the noise dimensions, different for every seed.
fn noise(seed: u64) -> Vec<f32> {
    let mut rng = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 0x5DEE_CE66);
    let mut v = vec![0.0; DIM];
    for x in &mut v[NOISE_FROM..] {
        *x = rng.next_f32();
    }
    unit(v)
}

/// `axes` weights on the identity dimensions plus `noise_w` of noise; unit length overall.
fn mix(axes: &[(usize, f32)], noise_w: f32, seed: u64) -> Vec<f32> {
    let mut v: Vec<f32> = noise(seed).iter().map(|x| x * noise_w).collect();
    for &(i, w) in axes {
        v[i] += w;
    }
    unit(v)
}

/// A face of `person`: cosine about 0.75 to the same person's other faces, about 0 to others'.
fn emb(person: usize, wobble: u64) -> Vec<f32> {
    mix(
        &[(person, 0.75f32.sqrt())],
        0.5,
        (person as u64) << 32 | wobble,
    )
}

/// A face about 0.5 from both `a` and `b`'s faces.
fn bridge(a: usize, b: usize) -> Vec<f32> {
    bridge_n(a, b, 0)
}

/// Another face like `bridge(a, b)`, with its own noise.
fn bridge_n(a: usize, b: usize, wobble: u64) -> Vec<f32> {
    let w = (1.0f32 / 3.0).sqrt();
    mix(
        &[(a, w), (b, w)],
        w,
        0xB41D_6E00 | (a as u64) << 8 | b as u64 | wobble << 40,
    )
}

// ---- faces and groups ----

fn face(id: FaceId, photo: PhotoId, embedding: Vec<f32>, grade: Grade) -> FaceIn {
    FaceIn {
        id,
        photo,
        embedding,
        grade,
        fixed: None,
        never: Vec::new(),
    }
}

/// `n` seed faces of `person` with ids from `first`, each in its own photo (photo id = face id).
fn seeds(person: usize, first: FaceId, n: usize) -> Vec<FaceIn> {
    (0..n as i64)
        .map(|i| face(first + i, first + i, emb(person, i as u64), Grade::Seed))
        .collect()
}

fn sets(groups: &[Group]) -> BTreeSet<BTreeSet<FaceId>> {
    groups
        .iter()
        .map(|g| g.faces.iter().copied().collect())
        .collect()
}

fn set(ids: impl IntoIterator<Item = FaceId>) -> BTreeSet<FaceId> {
    ids.into_iter().collect()
}

fn group_of(groups: &[Group], id: FaceId) -> Option<&Group> {
    groups.iter().find(|g| g.faces.contains(&id))
}

/// What must hold for every result: each face at most once, never two faces of one photo in a
/// group, each pinned person in at most one group, and every pinned face in its person's group.
fn check(faces: &[FaceIn], groups: &[Group]) {
    let photo: HashMap<FaceId, PhotoId> = faces.iter().map(|f| (f.id, f.photo)).collect();
    let mut seen = HashSet::new();
    let mut persons = HashSet::new();
    for g in groups {
        assert!(!g.faces.is_empty(), "empty group");
        if let Some(p) = g.person {
            assert!(persons.insert(p), "person {p} in two groups");
        }
        let mut photos = HashSet::new();
        for id in &g.faces {
            assert!(seen.insert(*id), "face {id} in two groups");
            assert!(
                photos.insert(photo[id]),
                "two faces of photo {} in one group",
                photo[id]
            );
        }
    }
    for f in faces {
        if let Some(g) = group_of(groups, f.id) {
            for p in &f.never {
                assert_ne!(
                    g.person,
                    Some(*p),
                    "face {} joined person {p} it must never join",
                    f.id
                );
            }
        }
    }
}

fn run(faces: &[FaceIn]) -> Vec<Group> {
    let groups = cluster(faces, COS, 4);
    check(faces, &groups);
    groups
}

// ---- cluster ----

#[test]
fn two_people_make_two_groups() {
    let mut faces = seeds(1, 1, 10);
    faces.extend(seeds(2, 11, 10));
    let groups = run(&faces);
    assert_eq!(sets(&groups), [set(1..=10), set(11..=20)].into());
    assert!(groups.iter().all(|g| g.person.is_none()));
}

#[test]
fn weak_faces_join_but_never_start() {
    let mut faces: Vec<FaceIn> = (0..5)
        .map(|i| face(100 + i, 100 + i, emb(3, i as u64), Grade::Attach))
        .collect();
    assert!(run(&faces).is_empty(), "attach faces alone start nobody");

    faces.extend((0..3).map(|i| face(200 + i, 200 + i, emb(3, 50 + i as u64), Grade::Seed)));
    let groups = run(&faces);
    assert_eq!(sets(&groups), [set((100..105).chain(200..203))].into());
}

#[test]
fn a_weak_bridge_does_not_merge_two_people() {
    let mut faces = seeds(1, 1, 10);
    faces.extend(seeds(2, 11, 10));
    let b = bridge(1, 2);
    for f in &faces {
        let c = dot(&b, &f.embedding);
        assert!((0.45..0.56).contains(&c), "bridge cosine {c}");
    }
    faces.push(face(21, 21, b, Grade::Attach));
    let groups = run(&faces);
    assert_eq!(groups.len(), 2);
    let with_bridge = group_of(&groups, 21).expect("the bridge face joins a group");
    assert_eq!(with_bridge.faces.len(), 11);
    let sizes: BTreeSet<usize> = groups.iter().map(|g| g.faces.len()).collect();
    assert_eq!(sizes, [10, 11].into());
}

/// Twins: photo 1 holds two look-alike faces (cosine 0.8). Each twin's other photos are near their
/// own twin and far from the other's.
fn twins(chain: bool) -> Vec<FaceIn> {
    // Axis 0 is what the twins share, axis 1 tells them apart.
    let (c, s) = (0.9f32.sqrt(), 0.1f32.sqrt());
    let a0 = unit({
        let mut v = vec![0.0; DIM];
        v[0] = c;
        v[1] = s;
        v
    });
    let b0 = unit({
        let mut v = vec![0.0; DIM];
        v[0] = c;
        v[1] = -s;
        v
    });
    assert!((dot(&a0, &b0) - 0.8).abs() < 1e-4);
    let side = |angle: f32, seed: u64| {
        mix(
            &[(0, 0.45), (1, 0.7 * angle.cos()), (2, 0.7 * angle.sin())],
            0.557,
            seed,
        )
    };
    let mut faces = vec![face(1, 1, a0, Grade::Seed), face(2, 1, b0, Grade::Seed)];
    for i in 0..6 {
        faces.push(face(
            10 + i,
            10 + i,
            side(0.0, 1000 + i as u64),
            Grade::Seed,
        ));
        faces.push(face(
            20 + i,
            20 + i,
            side(std::f32::consts::PI, 2000 + i as u64),
            Grade::Seed,
        ));
    }
    if chain {
        // Look-alikes in their own photos, 30 degrees apart, walking from one twin to the other.
        for step in 1..=5 {
            let angle = (step as f32 * 30.0).to_radians();
            faces.push(face(
                30 + step,
                30 + step,
                side(angle, 3000 + step as u64),
                Grade::Seed,
            ));
        }
    }
    faces
}

#[test]
fn same_photo_faces_never_share_a_person() {
    let faces = twins(false);
    let groups = run(&faces);
    assert_eq!(groups.len(), 2);
    assert_eq!(
        sets(&groups),
        [
            set([1].into_iter().chain(10..16)),
            set([2].into_iter().chain(20..26))
        ]
        .into()
    );

    let faces = twins(true);
    // The chain really links the twins' sides: every step is a kept edge.
    for step in 1..5 {
        let (a, b) = (&faces[13 + step].embedding, &faces[14 + step].embedding);
        assert!(dot(a, b) > COS);
    }
    let groups = run(&faces);
    assert_eq!(groups.len(), 2);
    let (a, b) = (group_of(&groups, 1), group_of(&groups, 2));
    assert!(a.is_some() && b.is_some());
    assert_ne!(a, b, "the twins share a person through the chain");
}

#[test]
fn a_pin_holds_a_face_and_names_the_group() {
    let mut faces = seeds(1, 1, 6);
    faces[2].fixed = Some(7);
    let groups = run(&faces);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].person, Some(7));
    assert_eq!(set(groups[0].faces.iter().copied()), set(1..=6));

    // Two separate clusters, each with a face pinned to 7, are one person.
    let mut faces = seeds(1, 1, 6);
    faces.extend(seeds(2, 11, 6));
    faces[2].fixed = Some(7);
    faces[8].fixed = Some(7);
    let groups = run(&faces);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].person, Some(7));
    assert_eq!(
        set(groups[0].faces.iter().copied()),
        set((1..=6).chain(11..=16))
    );

    // Joining them would put two faces of one photo together: the pinned face stays, and the
    // other is left to the unpinned faces.
    faces[9].photo = faces[2].photo;
    let groups = run(&faces);
    let seven = groups.iter().find(|g| g.person == Some(7)).unwrap();
    assert_eq!(
        set(seven.faces.iter().copied()),
        set((1..=6).chain(11..=16).filter(|&i| i != 14))
    );
    assert_ne!(group_of(&groups, 14).and_then(|g| g.person), Some(7));
}

#[test]
fn two_pinned_people_in_one_cluster_stay_two() {
    let mut faces = seeds(1, 1, 8);
    faces[1].fixed = Some(7);
    faces[4].fixed = Some(8);
    let groups = run(&faces);
    assert_eq!(groups.len(), 2);
    let persons: BTreeSet<Option<PersonKey>> = groups.iter().map(|g| g.person).collect();
    assert_eq!(persons, [Some(7), Some(8)].into());
    assert_eq!(group_of(&groups, 2).unwrap().person, Some(7));
    assert_eq!(group_of(&groups, 5).unwrap().person, Some(8));
    let all: Vec<FaceId> = groups
        .iter()
        .flat_map(|g| g.faces.iter().copied())
        .collect();
    assert_eq!(all.len(), 8);
    assert_eq!(set(all), set(1..=8));
}

#[test]
fn never_keeps_a_face_out() {
    // Person 7 is the cluster of person 1, pinned through its first face.
    let mut faces = seeds(1, 1, 6);
    faces[0].fixed = Some(7);
    faces.extend(seeds(2, 31, 6));
    // Nearer to person 1 (about 0.6) than to person 2 (about 0.5).
    let mut out = face(
        20,
        20,
        mix(&[(1, 0.693), (2, 0.577)], 0.432, 77),
        Grade::Attach,
    );
    let to_1 = dot(&out.embedding, &faces[0].embedding);
    let to_2 = dot(&out.embedding, &faces[6].embedding);
    assert!(to_1 > to_2 && to_2 > COS, "{to_1} {to_2}");
    out.never = vec![7];
    faces.push(out);
    let groups = run(&faces);
    let seven = groups.iter().find(|g| g.person == Some(7)).unwrap();
    assert!(!seven.faces.contains(&20));
    assert!(
        group_of(&groups, 31).unwrap().faces.contains(&20),
        "it joins the other person"
    );

    // Without `never` it would have joined person 7.
    let mut faces2 = faces.clone();
    faces2.last_mut().unwrap().never.clear();
    let groups = run(&faces2);
    assert_eq!(group_of(&groups, 20).unwrap().person, Some(7));

    // A good face of person 1 that must never be 7 starts its own group.
    let mut own = face(40, 40, emb(1, 40), Grade::Seed);
    own.never = vec![7];
    faces.push(own);
    let groups = run(&faces);
    let g = group_of(&groups, 40).expect("it starts its own group");
    assert_eq!(g.person, None);
    assert_ne!(g.faces, seven.faces);

    // A face refusing 7 with a lower id than 7's pin does not take 7's look-alikes with it.
    let mut faces = seeds(1, 1, 6);
    faces[0].never = vec![7];
    faces[4].fixed = Some(7);
    let groups = run(&faces);
    let seven = groups.iter().find(|g| g.person == Some(7)).unwrap();
    assert_eq!(set(seven.faces.iter().copied()), set(2..=6));
    assert_ne!(group_of(&groups, 1).and_then(|g| g.person), Some(7));
}

#[test]
fn a_face_moved_out_does_not_take_the_persons_look_alikes() {
    for moved in [1, 15, 30] {
        let mut faces = seeds(1, 1, 30);
        for pinned in [10, 20, 25] {
            faces[pinned - 1].fixed = Some(7);
        }
        faces[moved as usize - 1].never = vec![7];
        let groups = run(&faces);
        let seven = groups.iter().find(|g| g.person == Some(7)).unwrap();
        assert_eq!(
            set(seven.faces.iter().copied()),
            set((1..=30).filter(|&i| i != moved)),
            "moved-out face {moved}"
        );
    }
}

#[test]
fn two_pinned_people_in_one_cluster_split_by_nearest_pin() {
    let mut faces = seeds(1, 1, 10);
    faces.extend(seeds(2, 11, 10));
    // Good bridge faces make one connected cluster of both people.
    faces.extend((0..4).map(|i| face(21 + i, 21 + i, bridge_n(1, 2, i as u64), Grade::Seed)));
    for (pin, person) in [(5, 7), (8, 7), (15, 8), (18, 8)] {
        faces[pin - 1].fixed = Some(person);
    }
    for low in [1, 11] {
        // With no pins it is one person, whichever face comes first.
        let mut plain = faces.clone();
        plain.iter_mut().for_each(|f| f.fixed = None);
        plain[low - 1].id = 0;
        assert_eq!(run(&plain).len(), 1, "the bridges join both people");
    }
    let groups = run(&faces);
    let seven = groups.iter().find(|g| g.person == Some(7)).unwrap();
    let eight = groups.iter().find(|g| g.person == Some(8)).unwrap();
    let (seven, eight) = (
        set(seven.faces.iter().copied()),
        set(eight.faces.iter().copied()),
    );
    assert!(seven.is_superset(&set(1..=10)), "{seven:?}");
    assert!(eight.is_superset(&set(11..=20)), "{eight:?}");
    assert!(seven.is_disjoint(&set(11..=20)) && eight.is_disjoint(&set(1..=10)));
    let all: BTreeSet<FaceId> = groups
        .iter()
        .flat_map(|g| g.faces.iter().copied())
        .collect();
    assert_eq!(all, set(1..=24), "every face is grouped");
}

#[test]
fn a_pinned_face_that_is_too_poor_to_group_still_keeps_its_person() {
    let mut faces = seeds(1, 1, 5);
    faces[0].fixed = Some(7);
    let mut poor = face(9, 9, emb(1, 9), Grade::Skip);
    poor.fixed = Some(7);
    faces.push(poor);
    faces.push(face(10, 10, emb(1, 10), Grade::Skip));
    let groups = run(&faces);
    assert_eq!(groups.len(), 1);
    assert_eq!(
        set(groups[0].faces.iter().copied()),
        set((1..=5).chain([9]))
    );
}

fn signals(eye_px: f32, yaw: f32, blur: f32, quality: Option<f32>) -> FaceSignals {
    FaceSignals {
        landmarks: [
            [10.0, 10.0],
            [10.0 + eye_px, 10.0],
            [15.0, 20.0],
            [12.0, 30.0],
            [18.0, 30.0],
        ],
        norm: 20.0,
        rel_size: 1.0,
        blur,
        roll: 0.0,
        yaw,
        pitch: 0.0,
        extras: FaceExtras {
            quality,
            ..FaceExtras::default()
        },
    }
}

#[test]
fn grades_follow_the_gates() {
    let good = signals(40.0, 0.0, 100.0, None);
    let table: &[(f32, f32, Option<FaceSignals>, Grade)] = &[
        (0.9, 120.0, Some(good), Grade::Seed),
        (
            SEED_MIN_DET,
            SEED_MIN_FACE_PX,
            Some(signals(
                40.0,
                SEED_MAX_YAW,
                SEED_MIN_BLUR,
                Some(SEED_MIN_QUALITY),
            )),
            Grade::Seed,
        ),
        (
            0.9,
            120.0,
            Some(signals(40.0, -SEED_MAX_YAW, 100.0, Some(0.9))),
            Grade::Seed,
        ),
        // Missing signals: at most attach.
        (0.99, 300.0, None, Grade::Attach),
        (0.4, 300.0, None, Grade::Skip),
        // Each seed gate alone.
        (0.69, 120.0, Some(good), Grade::Attach),
        (0.9, 79.0, Some(good), Grade::Attach),
        (
            0.9,
            120.0,
            Some(signals(40.0, 0.26, 100.0, None)),
            Grade::Attach,
        ),
        (
            0.9,
            120.0,
            Some(signals(40.0, -0.26, 100.0, None)),
            Grade::Attach,
        ),
        (
            0.9,
            120.0,
            Some(signals(40.0, 0.0, 39.0, None)),
            Grade::Attach,
        ),
        (
            0.9,
            120.0,
            Some(signals(40.0, 0.0, 100.0, Some(0.34))),
            Grade::Attach,
        ),
        // The attach gates.
        (
            ATTACH_MIN_DET,
            30.0,
            Some(signals(ATTACH_MIN_EYE_PX, 1.0, 1.0, Some(0.0))),
            Grade::Attach,
        ),
        (0.49, 120.0, Some(good), Grade::Skip),
        (
            0.9,
            120.0,
            Some(signals(9.9, 0.0, 100.0, None)),
            Grade::Skip,
        ),
        (f32::NAN, 120.0, Some(good), Grade::Skip),
    ];
    for (i, (det, side, sig, want)) in table.iter().enumerate() {
        assert_eq!(grade(*det, *side, sig.as_ref()), *want, "row {i}");
    }
}

/// Three people, a twin photo, weak faces, a bridge and two pins.
fn mixed() -> Vec<FaceIn> {
    let mut faces = seeds(1, 1, 12);
    faces.extend(seeds(2, 101, 12));
    faces.extend(seeds(3, 201, 4));
    faces.extend((0..6).map(|i| face(301 + i, 301 + i, emb(1, 60 + i as u64), Grade::Attach)));
    faces.extend((0..6).map(|i| face(401 + i, 401 + i, emb(2, 60 + i as u64), Grade::Attach)));
    faces.push(face(501, 501, bridge(1, 3), Grade::Attach));
    faces.push(face(502, 502, emb(4, 1), Grade::Skip));
    // Two faces of person 1 in one photo.
    faces.push(face(601, 600, emb(1, 99), Grade::Seed));
    faces.push(face(602, 600, emb(1, 98), Grade::Attach));
    faces[3].fixed = Some(7);
    // An attach face of person 1 that must never be 7.
    faces[29].never = vec![7];
    faces
}

#[test]
fn the_result_is_deterministic() {
    let faces = mixed();
    let base = cluster(&faces, COS, 1);
    check(&faces, &base);
    assert!(base.len() >= 3);
    assert_eq!(base, cluster(&faces, COS, 8), "threads change the result");

    let mut shuffled = faces.clone();
    let mut rng = Rng(42);
    for round in 0..5 {
        for i in (1..shuffled.len()).rev() {
            let j = (rng.next_u64() % (i as u64 + 1)) as usize;
            shuffled.swap(i, j);
        }
        let groups = cluster(&shuffled, COS, 1 + round);
        let persons: BTreeSet<(Option<PersonKey>, BTreeSet<FaceId>)> = groups
            .iter()
            .map(|g| (g.person, g.faces.iter().copied().collect()))
            .collect();
        let want: BTreeSet<(Option<PersonKey>, BTreeSet<FaceId>)> = base
            .iter()
            .map(|g| (g.person, g.faces.iter().copied().collect()))
            .collect();
        assert_eq!(persons, want, "round {round}");
    }
}

// ---- knn ----

fn random_units(n: usize, seed: u64) -> Vec<Vec<f32>> {
    let mut rng = Rng(seed);
    (0..n)
        .map(|_| unit((0..DIM).map(|_| rng.next_f32()).collect()))
        .collect()
}

#[test]
fn knn_is_exact() {
    let vs = random_units(300, 7);
    let refs: Vec<&[f32]> = vs.iter().map(|v| v.as_slice()).collect();
    let got = knn(&refs, 5, 4);
    assert_eq!(got.len(), 300);
    for (i, row) in got.iter().enumerate() {
        let mut all: Vec<(u32, f32)> = (0..300)
            .filter(|&j| j != i)
            .map(|j| (j as u32, dot(&vs[i], &vs[j])))
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        all.truncate(5);
        let ids: Vec<u32> = row.iter().map(|e| e.0).collect();
        let want: Vec<u32> = all.iter().map(|e| e.0).collect();
        assert_eq!(ids, want, "row {i}");
        for (g, w) in row.iter().zip(&all) {
            assert!((g.1 - w.1).abs() < 1e-5);
        }
    }
    // Threads do not change anything, and small or empty inputs work.
    assert_eq!(knn(&refs, 5, 1), got);
    assert_eq!(
        knn(&refs[..3], 5, 4)
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        [2, 2, 2]
    );
    assert_eq!(knn(&refs[..1], 5, 4), vec![Vec::new()]);
    assert!(knn(&[], 5, 4).is_empty());
}

/// A wedding's worth of faces. Run with
/// `cargo test -p pf-people --release --test cluster -- --ignored --nocapture`.
#[test]
#[ignore = "timing; run in release"]
fn knn_on_ten_thousand_faces() {
    let vs = random_units(10_000, 11);
    let refs: Vec<&[f32]> = vs.iter().map(|v| v.as_slice()).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    for t in [1, 4, threads] {
        let start = Instant::now();
        let out = knn(&refs, PEOPLE_KNN, t);
        println!(
            "knn 10,000 x {DIM}, k {PEOPLE_KNN}, {t} threads: {:?}",
            start.elapsed()
        );
        assert_eq!(out.len(), 10_000);
    }
    let faces: Vec<FaceIn> = (0..10_000)
        .map(|i| face(i, i, emb((i % 60) as usize, i as u64), Grade::Seed))
        .collect();
    let start = Instant::now();
    let groups = cluster(&faces, COS, threads);
    println!(
        "cluster 10,000 faces of 60 people, {threads} threads: {:?}",
        start.elapsed()
    );
    assert_eq!(groups.len(), 60);
}

// ---- pins ----

#[test]
fn pins_find_their_face_again() {
    let pin_vec = unit({
        let mut v = vec![0.0; DIM];
        v[0] = 1.0;
        v
    });
    let at = |c: f32, axis: usize| {
        let mut v = vec![0.0; DIM];
        v[0] = c;
        v[axis] = (1.0 - c * c).sqrt();
        v
    };
    let (good, poor, weak) = (at(0.9, 1), at(0.2, 2), at(0.4, 3));
    let pin = |path: &str| Pin {
        person: 7,
        is: true,
        rel_path: path.to_string(),
        embedding: pin_vec.clone(),
    };
    let faces: Vec<(FaceId, &str, &[f32])> = vec![
        (1, "a.jpg", &poor),
        (2, "a.jpg", &good),
        (3, "b.jpg", &weak),
        (4, "c.jpg", &good),
    ];
    // b.jpg is still there, so its pin does not look elsewhere; missing.jpg is gone, and c.jpg's
    // face (0.9) is not near enough to be the same picture under a new name.
    assert_eq!(
        resolve_pins(&[pin("a.jpg"), pin("b.jpg"), pin("missing.jpg")], &faces),
        [Some(2), None, None]
    );
    assert!(resolve_pins(&[], &faces).is_empty());
}

#[test]
fn a_pin_whose_photo_is_gone_finds_its_face_in_another_photo() {
    let axis = |i: usize| {
        let mut v = vec![0.0; DIM];
        v[i] = 1.0;
        v
    };
    let near = |i: usize, c: f32, j: usize| {
        let mut v = vec![0.0; DIM];
        v[i] = c;
        v[j] = (1.0 - c * c).sqrt();
        v
    };
    let pin = |path: &str, embedding: Vec<f32>| Pin {
        person: 7,
        is: true,
        rel_path: path.to_string(),
        embedding,
    };
    // "Ceremony/x.jpg" was renamed to "1 - Ceremony/x.jpg": the same pixels, the same embedding.
    let (x0, x1, y_close, y_far) = (axis(0), axis(1), near(2, 0.97, 5), near(3, 0.5, 6));
    let x0_twin = near(0, 0.995, 7);
    let faces: Vec<(FaceId, &str, &[f32])> = vec![
        (10, "1 - Ceremony/x.jpg", &x0),
        (11, "1 - Ceremony/x.jpg", &x1),
        (12, "1 - Ceremony/y.jpg", &y_close),
        (13, "1 - Ceremony/z.jpg", &y_far),
        (14, "other.jpg", &x0_twin),
    ];
    let pins = [
        pin("Ceremony/x.jpg", axis(0)),
        pin("Ceremony/x.jpg", axis(1)),
        pin("Ceremony/y.jpg", axis(2)),
        // Nothing in the event looks like it at the re-attach bar.
        pin("Ceremony/z.jpg", axis(3)),
        // A second pin for the same face: one pin per face, the closer one keeps it.
        pin("Ceremony/w.jpg", near(0, 0.98, 8)),
        // The photo is still there: it never looks elsewhere, even with no face to match.
        pin("other.jpg", axis(1)),
    ];
    assert_eq!(
        resolve_pins(&pins, &faces),
        [Some(10), Some(11), Some(12), None, Some(14), None]
    );
}

#[test]
fn a_look_alike_never_takes_a_pin_whose_photo_is_gone() {
    let axis = |i: usize| {
        let mut v = vec![0.0; DIM];
        v[i] = 1.0;
        v
    };
    let near = |c: f32, j: usize| {
        let mut v = vec![0.0; DIM];
        v[0] = c;
        v[j] = (1.0 - c * c).sqrt();
        v
    };
    let pin = Pin {
        person: 7,
        is: false,
        rel_path: "Ceremony/x.jpg".into(),
        embedding: axis(0),
    };
    // A sibling who looks alike (0.7), well over the re-attach bar for the same photo.
    let (look_alike, renamed) = (near(0.7, 1), near(0.99, 2));
    const { assert!(0.7 > pf_core::config::PIN_REATTACH_MIN) };
    let deleted: Vec<(FaceId, &str, &[f32])> = vec![(1, "Party/y.jpg", &look_alike)];
    assert_eq!(resolve_pins(std::slice::from_ref(&pin), &deleted), [None]);
    // The same picture under its new name takes the pin; the look-alike still does not.
    let moved: Vec<(FaceId, &str, &[f32])> = vec![
        (1, "Party/y.jpg", &look_alike),
        (2, "1 - Ceremony/x.jpg", &renamed),
    ];
    assert_eq!(resolve_pins(std::slice::from_ref(&pin), &moved), [Some(2)]);
}

#[test]
fn lost_pins_of_different_people_or_kinds_share_the_renamed_face() {
    let axis = |i: usize| {
        let mut v = vec![0.0; DIM];
        v[i] = 1.0;
        v
    };
    // A split wrote "is not 7" and "is 8" on one face; then its photo was renamed.
    let pin = |person: PersonKey, is: bool| Pin {
        person,
        is,
        rel_path: "Ceremony/x.jpg".into(),
        embedding: axis(0),
    };
    let face = axis(0);
    let faces: Vec<(FaceId, &str, &[f32])> = vec![(5, "1 - Ceremony/x.jpg", &face)];
    assert_eq!(
        resolve_pins(&[pin(7, false), pin(8, true), pin(9, false)], &faces),
        [Some(5), Some(5), Some(5)]
    );
    // Two lost pins of one person and kind still take one face each.
    assert_eq!(
        resolve_pins(&[pin(8, true), pin(8, true)], &faces),
        [Some(5), None]
    );
    // A face named by a pin whose photo is still there stays open to other people's lost pins.
    let kept = Pin {
        rel_path: "1 - Ceremony/x.jpg".into(),
        ..pin(7, true)
    };
    assert_eq!(
        resolve_pins(&[kept.clone(), pin(7, true), pin(8, false)], &faces),
        [Some(5), None, Some(5)]
    );
}

// ---- ids, suggestions, live attach ----

#[test]
fn ids_continue_by_overlap() {
    const A: PersonKey = 100;
    const B: PersonKey = 200;
    let old: HashMap<FaceId, PersonKey> = (1..=5)
        .map(|f| (f, A))
        .chain((6..=8).map(|f| (f, B)))
        .collect();
    let groups = vec![vec![1, 2, 3, 4, 9], vec![6, 7, 8], vec![10, 11]];
    assert_eq!(keep_ids(&old, &groups), [Some(A), Some(B), None]);

    // Both overlap A: the larger overlap keeps it, the other is new.
    let groups = vec![vec![1, 2], vec![3, 4, 5, 12]];
    assert_eq!(keep_ids(&old, &groups), [None, Some(A)]);
    // A group that overlaps A less but also B continues B.
    let groups = vec![vec![1, 2, 6], vec![3, 4, 5]];
    assert_eq!(keep_ids(&old, &groups), [Some(B), Some(A)]);
    assert!(keep_ids(&old, &[]).is_empty());
}

#[test]
fn suggestions_skip_people_seen_together_and_dismissed_pairs() {
    let at = |c: f32, axis: usize| {
        let mut v = vec![0.0; DIM];
        v[0] = c;
        v[axis] = (1.0 - c * c).sqrt();
        v
    };
    let mut first = vec![0.0; DIM];
    first[0] = 1.0;
    let centres: Vec<(PersonKey, Vec<f32>)> = vec![
        (20, at(0.40, 1)),
        (10, first),
        (30, at(0.50, 2)),
        (40, at(0.60, 3)),
        (50, at(0.45, 4)),
        (60, at(0.30, 5)),
    ];
    let together = |a: PersonKey, b: PersonKey| (a.min(b), a.max(b)) == (10, 40);
    let distinct: HashSet<(PersonKey, PersonKey)> = [(10, 30)].into();
    let got = merge_suggestions(&centres, &together, &distinct, COS);
    let pairs: Vec<(PersonKey, PersonKey)> = got.iter().map(|s| (s.0, s.1)).collect();
    assert_eq!(pairs, [(10, 50), (10, 20)]);
    assert!((got[0].2 - 0.45).abs() < 1e-5 && (got[1].2 - 0.40).abs() < 1e-5);
    // 60 (0.30) is under the bar: COS - MERGE_SUGGEST_BELOW = 0.37.
    const _: () = assert!(COS - MERGE_SUGGEST_BELOW > 0.301);

    // Without the constraints every close pair is suggested.
    let none = |_: PersonKey, _: PersonKey| false;
    let pairs: Vec<(PersonKey, PersonKey)> =
        merge_suggestions(&centres, &none, &HashSet::new(), COS)
            .iter()
            .map(|s| (s.0, s.1))
            .collect();
    assert_eq!(pairs, [(10, 40), (10, 30), (10, 50), (10, 20)]);
}

#[test]
fn attach_one_respects_the_photo() {
    let person: HashMap<FaceId, PersonKey> = [(1, 7), (2, 8), (4, 9)].into();
    let person_of = |f: FaceId| person.get(&f).copied();
    let neighbours = [(1, 0.80), (3, 0.70), (2, 0.60), (4, 0.30)];
    assert_eq!(
        attach_one(&neighbours, &person_of, &HashSet::new(), COS),
        Some(7)
    );
    // 7 is already in the photo; face 3 has no person; 8 is next.
    assert_eq!(
        attach_one(&neighbours, &person_of, &[7].into(), COS),
        Some(8)
    );
    // 9 is below the threshold.
    assert_eq!(
        attach_one(&neighbours, &person_of, &[7, 8].into(), COS),
        None
    );
    assert_eq!(attach_one(&[], &person_of, &HashSet::new(), COS), None);
    // At the threshold counts.
    assert_eq!(
        attach_one(&[(2, COS)], &person_of, &HashSet::new(), COS),
        Some(8)
    );
}
