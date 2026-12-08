//! Approved guest uploads as a second source: indexed and rebuilt from the data folder under
//! `UPLOAD_PREFIX`, never written to the photo folder, and `start_when_free`.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use common::*;
use pf_core::api::{IndexState, RebuildState};
use pf_core::sources::{approved_dir, pending_dir};
use pf_indexer::{IndexManager, IndexerDeps, cache_paths};

const MARKER: &[u8] = b"OLD-DERIVATIVE";

/// Every file under `dir` with its size and modified time.
fn snapshot(dir: &Path) -> BTreeMap<String, (u64, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).unwrap() {
            let entry = entry.unwrap();
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                let rel = entry
                    .path()
                    .strip_prefix(dir)
                    .unwrap()
                    .display()
                    .to_string();
                out.insert(rel, (meta.len(), meta.modified().unwrap()));
            }
        }
    }
    out
}

fn paths(e: &Env) -> Vec<String> {
    photo_paths(e).into_iter().map(|(_, p)| p).collect()
}

#[tokio::test]
async fn approved_uploads_are_indexed_under_the_prefix() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    assert_eq!(up, ".keepsake-uploads/3-asha/9-x.png");

    let s = index(&e).await;
    assert_eq!((s.total, s.done, s.errors), (2, 2, 0));
    assert_eq!(paths(&e), [up.as_str(), "a.png"]);
    for (id, rel) in photo_paths(&e) {
        let (thumb, preview) = cache_paths(&e.cache, e.event, id);
        assert!(thumb.is_file() && preview.is_file(), "derivatives of {rel}");
    }
    assert_eq!(index_len(&e), 2);

    // A rescan sees nothing new or changed.
    e.calls.store(0, Ordering::SeqCst);
    index(&e).await;
    assert_eq!(e.calls.load(Ordering::SeqCst), 0);
    assert_eq!(photo_count(&e), 2);
}

/// Guest bytes never reach libheif: an approved upload that holds a HEIC (swapped in on disk
/// after the content check) is refused before any decode.
#[tokio::test]
async fn an_upload_holding_a_heic_is_refused_before_decoding() {
    const HEIC: &[u8] = include_bytes!("../../pf-imaging/tests/fixtures/rotated.heic");
    let e = env();
    let dir = e.approved().join("3-asha");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("9-x.jpg"), HEIC).unwrap();
    let s = index(&e).await;
    assert_eq!((s.total, s.done, s.errors), (1, 1, 1));
    assert_eq!(photo_count(&e), 0);
    let errors = e.store.list_index_errors(e.event).unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].rel_path, ".keepsake-uploads/3-asha/9-x.jpg");
    assert!(
        errors[0].message.contains("not a JPEG or PNG"),
        "{}",
        errors[0].message
    );
}

#[tokio::test]
async fn the_photo_folder_is_never_written() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    png(&e.photos, "sub/b.png", RED, GREEN);
    approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    let before = snapshot(&e.photos);

    index(&e).await;
    e.mgr.rebuild(e.event).unwrap();
    let s = wait_rebuild(&e, RebuildState::Done).await;
    assert_eq!((s.total, s.done, s.skipped), (3, 3, 0));

    assert_eq!(snapshot(&e.photos), before);
}

#[tokio::test]
async fn removing_an_approved_file_drops_only_that_photo() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    let keep = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    let gone = approved_png(&e, "4-ravi/10-y.png", BLUE, BLUE);
    index(&e).await;
    let before = photo_paths(&e);
    assert_eq!(before.len(), 3);

    fs::remove_file(e.approved().join("4-ravi").join("10-y.png")).unwrap();
    index(&e).await;

    let after = photo_paths(&e);
    let expected: Vec<_> = before.into_iter().filter(|(_, p)| *p != gone).collect();
    assert_eq!(after, expected);
    assert!(after.iter().any(|(_, p)| *p == keep));
    assert_eq!(index_len(&e), 2);
}

#[tokio::test]
async fn a_missing_uploads_folder_drops_nothing() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    index(&e).await;
    let before = photo_paths(&e);

    fs::remove_dir_all(&e.uploads).unwrap();
    e.mgr.start(e.event).unwrap();
    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!(s.message, None);

    assert_eq!(photo_paths(&e), before);
    assert!(paths(&e).contains(&up));
    assert_eq!(index_len(&e), 2);
}

#[tokio::test]
async fn an_unreadable_uploads_folder_drops_nothing() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    index(&e).await;
    let before = photo_paths(&e);

    // A file where the approved folder should be: it exists but cannot be listed.
    fs::remove_dir_all(e.approved()).unwrap();
    fs::write(e.approved(), b"not a folder").unwrap();
    e.mgr.start(e.event).unwrap();
    let s = wait_state(&e.mgr, e.event, IndexState::Error).await;
    let msg = s.message.unwrap();
    assert!(!msg.contains("Photo folder not found"), "{msg}");
    assert!(msg.contains("guest uploads"), "{msg}");

    assert_eq!(photo_paths(&e), before);
}

#[tokio::test]
async fn an_unreadable_uploads_subfolder_is_reported_as_guest_uploads() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    let hidden = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    index(&e).await;
    let before = photo_paths(&e);

    let sub = e.approved().join("3-asha");
    if !deny_read(&sub) {
        return;
    }
    let new = approved_png(&e, "4-ravi/10-y.png", BLUE, BLUE);
    e.mgr.start(e.event).unwrap();
    let s = wait_state(&e.mgr, e.event, IndexState::Error).await;
    allow_read(&sub);
    let msg = s.message.unwrap();
    assert!(msg.contains("guest uploads"), "{msg}");
    assert!(!msg.contains("photo folder"), "{msg}");
    // The upload under the unreadable folder is kept; the new one was indexed.
    let after = paths(&e);
    assert!(after.contains(&hidden) && after.contains(&new), "{after:?}");
    assert!(before.iter().all(|b| photo_paths(&e).contains(b)));
}

#[tokio::test]
async fn an_empty_photo_folder_still_refuses_with_uploads_present() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    index(&e).await;
    let before = photo_paths(&e);

    fs::remove_file(e.photos.join("a.png")).unwrap();
    e.mgr.start(e.event).unwrap();
    let s = wait_state(&e.mgr, e.event, IndexState::Error).await;
    assert_eq!(
        s.message.as_deref(),
        Some("Photo folder is empty; index kept")
    );
    assert_eq!(photo_paths(&e), before);
    assert_eq!(index_len(&e), 2);
}

#[tokio::test]
async fn uploads_alone_are_indexed_into_an_empty_event() {
    let e = env();
    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    index(&e).await;
    assert_eq!(paths(&e), [up]);
}

#[tokio::test]
async fn a_missing_photo_folder_still_refuses_with_uploads_present() {
    let e = env();
    approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    fs::remove_dir_all(&e.photos).unwrap();
    e.mgr.start(e.event).unwrap();
    let s = wait_state(&e.mgr, e.event, IndexState::Error).await;
    let msg = s.message.unwrap();
    assert!(msg.starts_with("Photo folder not found"), "{msg}");
    assert_eq!(photo_count(&e), 0);
}

#[tokio::test]
async fn a_folder_named_like_the_prefix_cannot_clash() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    // A real folder in the photo folder named like the prefix, holding the same path as a
    // real approved upload.
    png(&e.photos, ".keepsake-uploads/3-asha/9-x.png", BLUE, BLUE);
    png(
        &e.photos,
        ".keepsake-uploads/3-asha/only-here.png",
        BLUE,
        BLUE,
    );
    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);

    index(&e).await;
    assert_eq!(paths(&e), [up.as_str(), "a.png"]);
    let photos = e.store.list_photo_files(e.event).unwrap();
    let upload = photos.iter().find(|p| p.rel_path == up).unwrap();
    let approved = fs::metadata(e.approved().join("3-asha").join("9-x.png")).unwrap();
    assert_eq!(upload.file_size, approved.len());
}

#[tokio::test]
async fn pending_uploads_inside_the_photo_folder_are_never_indexed() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    // The owner put the app's data folder inside the photo folder.
    let uploads = e.photos.join("Keepsake data").join("uploads");
    let mgr = IndexManager::new(IndexerDeps {
        uploads_dir: uploads.clone(),
        ..e.deps()
    });
    png(&pending_dir(&uploads, e.event), "1.png", BLUE, BLUE);
    png(
        &approved_dir(&uploads, e.event),
        "3-asha/9-x.png",
        GREEN,
        GREEN,
    );

    mgr.start(e.event).unwrap();
    wait_done(&mgr, e.event).await;
    assert_eq!(paths(&e), [".keepsake-uploads/3-asha/9-x.png", "a.png"]);
}

#[tokio::test]
async fn a_lost_uploads_folder_mid_run_is_not_a_lost_photo_folder() {
    let e = holding_env(1);
    png(&e.photos, "a.png", RED, RED);
    approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    approved_png(&e, "3-asha/10-y.png", BLUE, BLUE);
    e.hold.store(true, Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    // Folder photos are queued first: `a.png` is being analysed.
    wait_until("the first photo", || e.calls.load(Ordering::SeqCst) >= 1).await;
    fs::remove_dir_all(&e.uploads).unwrap();
    e.hold.store(false, Ordering::SeqCst);

    let s = wait_state(&e.mgr, e.event, IndexState::Error).await;
    let msg = s.message.unwrap();
    assert!(!msg.contains("Photo folder not found"), "{msg}");
    assert!(msg.contains("2 photos could not be indexed"), "{msg}");
    assert_eq!(paths(&e), ["a.png"]);
    assert_eq!(error_count(&e), 0);
}

#[tokio::test]
async fn rebuild_reads_uploads_from_the_data_folder() {
    let e = env();
    png(&e.photos, "a.png", RED, RED);
    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    index(&e).await;
    let id = photo_id(&e, &up);
    let (thumb, preview) = cache_paths(&e.cache, e.event, id);
    fs::write(&thumb, MARKER).unwrap();
    fs::write(&preview, MARKER).unwrap();

    e.mgr.rebuild(e.event).unwrap();
    let s = wait_rebuild(&e, RebuildState::Done).await;
    assert_eq!((s.total, s.done, s.skipped), (2, 2, 0));
    assert_ne!(fs::read(&thumb).unwrap(), MARKER);
    assert_ne!(fs::read(&preview).unwrap(), MARKER);
    assert_eq!(photo_id(&e, &up), id);
}

#[tokio::test]
async fn start_when_free_asks_a_running_job_for_another_pass() {
    let e = holding_env(1);
    png(&e.photos, "a.png", RED, RED);
    e.hold.store(true, Ordering::SeqCst);
    e.mgr.start(e.event).unwrap();
    // The pass has scanned and is analysing its only file.
    wait_until("the first photo", || e.calls.load(Ordering::SeqCst) >= 1).await;

    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    e.mgr.start_when_free(e.event);
    assert!(!e.mgr.waiting(e.event));
    e.hold.store(false, Ordering::SeqCst);

    let s = wait_done(&e.mgr, e.event).await;
    assert_eq!(s.message, None);
    assert_eq!(paths(&e), [up.as_str(), "a.png"]);
    assert_eq!(e.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn start_when_free_starts_an_idle_event() {
    let e = env();
    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    e.mgr.start_when_free(e.event);
    assert!(!e.mgr.waiting(e.event));
    wait_done(&e.mgr, e.event).await;
    assert_eq!(paths(&e), [up]);
}

#[tokio::test]
async fn start_when_free_without_models_drops_the_request() {
    let e = env_with(None, 2, false);
    approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    e.mgr.start_when_free(e.event);
    assert!(!e.mgr.waiting(e.event));
    assert_eq!(e.mgr.status(e.event).state, IndexState::Idle);
}

#[tokio::test]
async fn start_when_free_waits_for_other_jobs() {
    let e = env();
    for i in 0..6 {
        png(&e.photos, &format!("p{i}.png"), RED, GREEN);
    }
    index(&e).await;

    // A selfie in progress holds the rebuild before its first photo.
    let guard = e.gate.selfie_guard();
    e.mgr.rebuild(e.event).unwrap();
    let up = approved_png(&e, "3-asha/9-x.png", GREEN, GREEN);
    e.mgr.start_when_free(e.event);
    e.mgr.start_when_free(e.event);
    assert!(e.mgr.waiting(e.event));
    assert_eq!(e.mgr.rebuild_status(e.event).state, RebuildState::Running);
    assert!(!paths(&e).contains(&up));

    drop(guard);
    wait_rebuild(&e, RebuildState::Done).await;
    wait_until("the upload to be indexed", || paths(&e).contains(&up)).await;
    wait_done(&e.mgr, e.event).await;
    wait_until("the waiter to end", || !e.mgr.waiting(e.event)).await;
    assert_eq!(photo_count(&e), 7);

    // `forget` during the wait ends the waiter: nothing starts afterwards.
    let guard = e.gate.selfie_guard();
    e.mgr.rebuild(e.event).unwrap();
    let late = approved_png(&e, "3-asha/11-z.png", BLUE, BLUE);
    e.mgr.start_when_free(e.event);
    assert!(e.mgr.waiting(e.event));
    e.mgr.forget(e.event).await;
    assert!(!e.mgr.waiting(e.event));
    drop(guard);
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(e.mgr.status(e.event).state, IndexState::Idle);
    assert!(!paths(&e).contains(&late));
}
