//! The regroup job and live attach, end to end through `IndexManager` with the fake analyzer.
//!
//! Each colour is one person (`FakeAnalyzer` gives it a one-hot embedding). A 150x90 photo's
//! left face (100x90) is good enough to start a person; its right face (50x90) may only join
//! one. Every person appears as a left face in at least three photos, so it forms a group.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use common::*;
use pf_core::api::{
    EventFeaturesPatch, FamilyPatch, FamilyStatus, IndexState, PersonPatch, RebuildState, SplitTo,
};
use pf_core::fake::FakeAnalyzer;
use pf_core::testing::write_color_png;
use pf_core::types::{AnalyzeOpts, AnalyzedFace, FaceId};
use pf_core::{FaceAnalyzer, Result};
use pf_imaging::RgbImage;
use pf_store::{EventUpdate, NewFace, NewPhoto};

const YELLOW: [u8; 3] = [255, 255, 0];
const MAGENTA: [u8; 3] = [255, 0, 255];
const CYAN: [u8; 3] = [0, 255, 255];

/// `FakeAnalyzer`, except that a photo whose left face is BLUE waits while `hold` is set.
struct BlueWaits {
    hold: Arc<AtomicBool>,
}

impl FaceAnalyzer for BlueWaits {
    fn analyze(&self, img: &RgbImage, opts: &AnalyzeOpts) -> Result<Vec<AnalyzedFace>> {
        if img.get_pixel(0, 0).0 == BLUE {
            while self.hold.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        FakeAnalyzer.analyze(img, opts)
    }
}

/// `<rel>.png` with `left` alone (the right third is black: no face there).
fn solo(e: &Env, rel: &str, left: [u8; 3]) {
    png(&e.photos, &format!("{rel}.png"), left, BLACK);
}

/// `<rel>.png` with `left` and `right`.
fn pair(e: &Env, rel: &str, left: [u8; 3], right: [u8; 3]) {
    png(&e.photos, &format!("{rel}.png"), left, right);
}

/// Waits until no regroup of the event is running or asked for.
async fn regrouped(e: &Env) {
    wait_until("the regroup to end", || !e.mgr.regrouping(e.event)).await;
}

/// Indexes, then waits for the regroup the run asked for.
async fn index_and_group(e: &Env) {
    index(e).await;
    regrouped(e).await;
}

async fn regroup(e: &Env) {
    e.mgr.regroup(e.event);
    regrouped(e).await;
}

/// The face ids of the photo at `<rel>.png`, left face first.
fn faces(e: &Env, rel: &str) -> Vec<FaceId> {
    let photo = photo_id(e, &format!("{rel}.png"));
    let mut faces = e.store.stored_faces(photo).unwrap();
    faces.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    faces.into_iter().map(|f| f.0).collect()
}

fn left(e: &Env, rel: &str) -> FaceId {
    faces(e, rel)[0]
}

/// Person id -> its face ids.
fn people(e: &Env) -> HashMap<i64, BTreeSet<FaceId>> {
    e.store
        .list_people(e.event, 0.33)
        .unwrap()
        .into_iter()
        .map(|p| {
            let faces = e
                .store
                .person_faces(e.event, p.id, 0, 10_000)
                .unwrap()
                .0
                .into_iter()
                .map(|f| f.face_id)
                .collect();
            (p.id, faces)
        })
        .collect()
}

fn person_of(e: &Env, face: FaceId) -> Option<i64> {
    people(e)
        .into_iter()
        .find(|(_, faces)| faces.contains(&face))
        .map(|(p, _)| p)
}

fn name_of(e: &Env, person: i64) -> Option<String> {
    e.store
        .list_people(e.event, 0.33)
        .unwrap()
        .into_iter()
        .find(|p| p.id == person)
        .unwrap_or_else(|| panic!("person {person} is gone"))
        .name
}

fn set_people_enabled(e: &Env, on: bool) {
    e.store
        .update_event(
            e.event,
            EventUpdate {
                features: Some(EventFeaturesPatch {
                    people_enabled: Some(on),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
}

fn rename(e: &Env, person: i64, name: &str) {
    e.store
        .patch_person(
            e.event,
            person,
            &PersonPatch {
                name: Some(Some(name.into())),
                ..Default::default()
            },
        )
        .unwrap();
}

/// r1..r3 RED, g1..g3 GREEN, and rg with RED on the left and GREEN on the right.
fn red_and_green(e: &Env) {
    for i in 1..=3 {
        solo(e, &format!("r{i}"), RED);
        solo(e, &format!("g{i}"), GREEN);
    }
    pair(e, "rg", RED, GREEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn indexing_ends_with_people() {
    let e = env();
    red_and_green(&e);
    index_and_group(&e).await;

    let red = person_of(&e, left(&e, "r1")).expect("RED has a person");
    let green = person_of(&e, left(&e, "g1")).expect("GREEN has a person");
    assert_ne!(red, green);
    for i in 1..=3 {
        assert_eq!(person_of(&e, left(&e, &format!("r{i}"))), Some(red));
        assert_eq!(person_of(&e, left(&e, &format!("g{i}"))), Some(green));
    }
    let rg = faces(&e, "rg");
    assert_eq!(person_of(&e, rg[0]), Some(red));
    assert_eq!(
        person_of(&e, rg[1]),
        Some(green),
        "the small GREEN face joined"
    );
    assert_eq!(people(&e).len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn new_photos_attach_while_indexing() {
    let e = env_probed(2, |p| {
        Some(Arc::new(BlueWaits {
            hold: Arc::clone(&p.hold),
        }))
    });
    red_and_green(&e);
    index_and_group(&e).await;
    let red = person_of(&e, left(&e, "r1")).unwrap();

    // The BLUE photo holds the run open while the new RED photo is indexed.
    e.hold.store(true, Ordering::SeqCst);
    solo(&e, "blue", BLUE);
    solo(&e, "r4", RED);
    e.mgr.start(e.event).unwrap();
    wait_until("r4 to be indexed", || {
        photo_paths(&e).iter().any(|(_, p)| p == "r4.png")
    })
    .await;
    wait_until("r4's face to get a person", || {
        person_of(&e, left(&e, "r4")).is_some()
    })
    .await;
    assert_eq!(person_of(&e, left(&e, "r4")), Some(red));
    assert_eq!(e.mgr.status(e.event).state, IndexState::Running);
    assert!(!photo_paths(&e).iter().any(|(_, p)| p == "blue.png"));

    e.hold.store(false, Ordering::SeqCst);
    wait_done(&e.mgr, e.event).await;
    regrouped(&e).await;
    assert_eq!(person_of(&e, left(&e, "r4")), Some(red));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn people_off_means_no_people() {
    let e = env();
    set_people_enabled(&e, false);
    red_and_green(&e);
    index_and_group(&e).await;
    assert!(people(&e).is_empty());
    regroup(&e).await;
    assert!(people(&e).is_empty());

    // Indexing more while it is off attaches nothing either.
    solo(&e, "r4", RED);
    index_and_group(&e).await;
    assert!(people(&e).is_empty());
    assert_eq!(e.store.count_ungrouped_faces(e.event).unwrap(), 9);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrections_survive_a_regroup() {
    let e = env();
    for i in 1..=4 {
        solo(&e, &format!("r{i}"), RED);
    }
    for i in 1..=3 {
        // A look-alike the clustering keeps apart from RED.
        solo(&e, &format!("y{i}"), YELLOW);
        solo(&e, &format!("g{i}"), GREEN);
    }
    index_and_group(&e).await;
    let red = person_of(&e, left(&e, "r1")).unwrap();
    let yellow = person_of(&e, left(&e, "y1")).unwrap();
    let green = person_of(&e, left(&e, "g1")).unwrap();
    assert_eq!(BTreeSet::from([red, yellow, green]).len(), 3);

    rename(&e, red, "Ana");
    e.store.merge_people(e.event, red, &[yellow]).unwrap();
    let moved = left(&e, "r4");
    let new = e
        .store
        .split_faces(e.event, &[moved], SplitTo::New, None, 5)
        .unwrap()
        .unwrap();
    let before = people(&e);

    regroup(&e).await;
    let after = people(&e);
    assert_eq!(after, before);
    let want: BTreeSet<FaceId> = ["r1", "r2", "r3", "y1", "y2", "y3"]
        .iter()
        .map(|r| left(&e, r))
        .collect();
    assert_eq!(after[&red], want);
    assert_eq!(after[&new], BTreeSet::from([moved]));
    assert_eq!(name_of(&e, red).as_deref(), Some("Ana"));
    assert!(!after.contains_key(&yellow));

    // A second regroup changes nothing either.
    regroup(&e).await;
    assert_eq!(people(&e), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrections_follow_a_reindexed_photo() {
    let e = env();
    red_and_green(&e);
    index_and_group(&e).await;
    let red = person_of(&e, left(&e, "r1")).unwrap();
    rename(&e, red, "Ana");
    let old_photo = photo_id(&e, "r1.png");
    let old_face = left(&e, "r1");

    // Same person, new size: a changed file, indexed again under new ids.
    write_color_png(e.photos.join("r1.png"), 180, 100, RED, BLACK);
    index_and_group(&e).await;
    assert_ne!(photo_id(&e, "r1.png"), old_photo);
    let new_face = left(&e, "r1");
    assert_ne!(new_face, old_face);
    assert_eq!(person_of(&e, new_face), Some(red));
    assert_eq!(name_of(&e, red).as_deref(), Some("Ana"));

    // Every RED photo leaves: the named person stays, with no face.
    for rel in ["r1", "r2", "r3", "rg"] {
        fs::remove_file(e.photos.join(format!("{rel}.png"))).unwrap();
    }
    index_and_group(&e).await;
    let summary = e
        .store
        .list_people(e.event, 0.33)
        .unwrap()
        .into_iter()
        .find(|p| p.id == red)
        .expect("the named person is kept");
    assert_eq!(summary.face_count, 0);
    assert_eq!(summary.name.as_deref(), Some("Ana"));
    assert!(summary.pinned);

    // One comes back: its face finds the person again.
    solo(&e, "r2", RED);
    index_and_group(&e).await;
    assert_eq!(person_of(&e, left(&e, "r2")), Some(red));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn person_ids_are_stable_across_regroups() {
    let e = env();
    red_and_green(&e);
    index_and_group(&e).await;
    let first = people(&e);
    assert_eq!(first.len(), 2);

    regroup(&e).await;
    assert_eq!(people(&e), first);
    regroup(&e).await;
    assert_eq!(people(&e), first);

    for i in 0..5 {
        solo(&e, &format!("more-r{i}"), RED);
        solo(&e, &format!("more-g{i}"), GREEN);
    }
    index_and_group(&e).await;
    let after = people(&e);
    assert_eq!(after.len(), 2);
    for (id, faces) in &first {
        assert!(
            after[id].is_superset(faces),
            "person {id} lost faces or its id"
        );
        assert_eq!(after[id].len(), faces.len() + 5);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_split_face_does_not_drift_back() {
    let e = env();
    for i in 1..=4 {
        solo(&e, &format!("r{i}"), RED);
    }
    index_and_group(&e).await;
    let red = person_of(&e, left(&e, "r1")).unwrap();
    let moved = left(&e, "r4");
    e.store
        .split_faces(e.event, &[moved], SplitTo::Nobody, None, 5)
        .unwrap();
    for _ in 0..3 {
        regroup(&e).await;
        assert_ne!(person_of(&e, moved), Some(red));
        assert_eq!(people(&e)[&red].len(), 3);
    }
}

/// The people (by their left face's photo) of each family with `status`, sorted.
fn families(e: &Env, status: FamilyStatus) -> Vec<BTreeSet<i64>> {
    let mut out: Vec<BTreeSet<i64>> = e
        .store
        .list_families(e.event)
        .unwrap()
        .into_iter()
        .filter(|f| f.status == status)
        .map(|f| f.person_ids.into_iter().collect())
        .collect();
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn families_are_suggested_after_a_run() {
    let e = env();
    for i in 0..3 {
        for (name, colour) in [("r", RED), ("g", GREEN), ("b", BLUE), ("y", YELLOW)] {
            solo(&e, &format!("{name}{i}"), colour);
        }
    }
    // The couple: in the most photos, never with the families.
    for i in 0..6 {
        solo(&e, &format!("m{i}"), MAGENTA);
        solo(&e, &format!("c{i}"), CYAN);
    }
    for i in 0..2 {
        pair(&e, &format!("rg{i}"), RED, GREEN);
        pair(&e, &format!("by{i}"), BLUE, YELLOW);
    }
    index_and_group(&e).await;
    let p = |rel: &str| person_of(&e, left(&e, rel)).unwrap();
    let (r, g, b, y) = (p("r0"), p("g0"), p("b0"), p("y0"));
    let mut want = vec![BTreeSet::from([r, g]), BTreeSet::from([b, y])];
    want.sort();
    assert_eq!(families(&e, FamilyStatus::Suggested), want);

    let rg = e
        .store
        .list_families(e.event)
        .unwrap()
        .into_iter()
        .find(|f| f.person_ids.contains(&r))
        .unwrap();
    e.store
        .patch_family(
            e.event,
            rg.id,
            &FamilyPatch {
                status: Some(FamilyStatus::Dismissed),
                name: None,
            },
        )
        .unwrap();
    regroup(&e).await;
    assert_eq!(
        families(&e, FamilyStatus::Suggested),
        [BTreeSet::from([b, y])]
    );
    assert_eq!(
        families(&e, FamilyStatus::Dismissed),
        [BTreeSet::from([r, g])]
    );
}

#[tokio::test]
async fn regroup_runs_one_at_a_time_and_once_more_when_asked_again() {
    // One runtime thread: nothing below runs until the test awaits, so every call after the
    // first lands while the first run is under way.
    let e = env();
    red_and_green(&e);
    index_and_group(&e).await;
    let before = e.mgr.regroup_runs();

    e.mgr.regroup(e.event);
    assert!(e.mgr.regrouping(e.event));
    for _ in 0..3 {
        e.mgr.regroup(e.event);
    }
    regrouped(&e).await;
    assert_eq!(e.mgr.regroup_runs() - before, 2);

    // Once it ended, a call starts one run.
    e.mgr.regroup(e.event);
    regrouped(&e).await;
    assert_eq!(e.mgr.regroup_runs() - before, 3);

    // `forget` waits for a running regroup and drops the one asked for.
    e.mgr.regroup(e.event);
    e.mgr.regroup(e.event);
    e.mgr.forget(e.event).await;
    assert!(!e.mgr.regrouping(e.event));
    assert_eq!(e.mgr.regroup_runs() - before, 4);
}

/// Stores `<rel>.png` as a photo indexed before the analysis stage: no analysis, faces with no
/// signals (so none of them may start a person).
fn seed_unanalysed(e: &Env, rel: &str) {
    let path = e.photos.join(format!("{rel}.png"));
    let img = pf_imaging::load_oriented(&path).unwrap();
    let meta = fs::metadata(&path).unwrap();
    let mtime_ms = meta
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let faces: Vec<NewFace> = FakeAnalyzer
        .analyze(&img, &AnalyzeOpts::INDEX)
        .unwrap()
        .into_iter()
        .map(|f| NewFace {
            bbox: f.bbox,
            det_score: f.det_score,
            embedding: f.embedding,
            signals: None,
        })
        .collect();
    e.store
        .insert_photo(
            NewPhoto {
                event_id: e.event,
                rel_path: format!("{rel}.png"),
                file_size: meta.len(),
                mtime_ms: i64::try_from(mtime_ms).unwrap(),
                width: img.width(),
                height: img.height(),
                indexed_at: 1,
                converted: false,
                analysis: None,
            },
            &faces,
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backfill_that_analysed_photos_regroups() {
    let e = env();
    for i in 1..=3 {
        solo(&e, &format!("r{i}"), RED);
        seed_unanalysed(&e, &format!("r{i}"));
    }
    regroup(&e).await;
    assert!(people(&e).is_empty(), "faces without signals start nobody");

    e.mgr.analyse(e.event).unwrap();
    wait_analysis(&e, RebuildState::Done).await;
    regrouped(&e).await;
    let red = person_of(&e, left(&e, "r1")).expect("RED has a person after the backfill");
    assert_eq!(people(&e)[&red].len(), 3);
}
