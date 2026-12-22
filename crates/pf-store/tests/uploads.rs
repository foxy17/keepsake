//! Guest uploads in the store: the queue, the per-guest count and one-time decisions.

use pf_core::api::UploadStatus;
use pf_core::types::{EventId, GuestId};
use pf_store::*;

fn store() -> Store {
    Store::open_in_memory().expect("open in-memory store")
}

fn event(s: &Store, slug: &str) -> EventId {
    s.create_event(NewEvent {
        slug: slug.into(),
        name: slug.into(),
        photo_dir: format!("C:/photos/{slug}"),
        password_hash: "h".into(),
        created_at: 1,
    })
    .expect("event")
    .id
}

fn guest(s: &Store, event_id: EventId, name: &str, token: u8) -> GuestId {
    s.create_guest(NewGuest {
        event_id,
        name: name.into(),
        contact: Default::default(),
        token_hash: [token; 32],
        password_version: 1,
        ip: None,
        country: None,
        user_agent: None,
        now: 1,
        link_id: None,
    })
    .expect("guest")
    .id
}

fn upload(event_id: EventId, guest_id: GuestId, file_name: &str, created_at: i64) -> NewUpload {
    NewUpload {
        event_id,
        guest_id,
        guest_name: "Asha".into(),
        file_name: file_name.into(),
        ext: "jpg".into(),
        file_size: 1234,
        width: 400,
        height: 300,
        created_at,
    }
}

#[test]
fn failed_file_publication_rolls_back_the_receipt_and_allows_retry() {
    let store = store();
    let ev = event(&store, "event");
    let g = guest(&store, ev, "Guest", 1);
    let key = "retry-after-failed-save";
    let request = || Some((key.to_string(), [1; 32]));
    let original = || upload(ev, g, "a.jpg", 1);
    let result = store.insert_upload_request(original(), request(), |_| {
        Err(std::io::Error::other("rename failed"))
    });
    assert!(result.is_err());
    assert!(store.upload_request(ev, g, key).unwrap().is_none());
    assert_eq!(store.count_guest_uploads(g).unwrap(), 0);
    let row = store
        .insert_upload_request(original(), request(), |_| Ok(()))
        .unwrap();
    assert_eq!(
        store.upload_request(ev, g, key).unwrap(),
        Some((row.id, [1; 32]))
    );
    assert_eq!(store.count_guest_uploads(g).unwrap(), 1);
}

#[test]
fn receipt_refresh_includes_the_first_photo_of_a_full_batch() {
    let s = store();
    let ev = event(&s, "event");
    let g = guest(&s, ev, "Guest", 1);
    let first = s.insert_upload(upload(ev, g, "first.jpg", 1)).unwrap();
    for i in 1..pf_core::config::UPLOAD_MAX_COUNT_LIMIT {
        s.insert_upload(upload(ev, g, "photo.jpg", i.into()))
            .unwrap();
    }
    s.decide_upload(ev, first.id, None, 999).unwrap();
    let receipts = s.guest_receipts(ev, g, true, false).unwrap();
    let oldest = receipts.last().unwrap();
    assert_eq!(oldest.id, first.id);
    assert_eq!(oldest.status, UploadStatus::Rejected);
}

#[test]
fn uploads_list_oldest_first_by_status() {
    let s = store();
    let ev = event(&s, "a");
    let other = event(&s, "b");
    let g = guest(&s, ev, "Asha", 1);
    let first = s.insert_upload(upload(ev, g, "1.jpg", 10)).unwrap();
    assert_eq!(first.status, UploadStatus::Pending);
    assert_eq!((first.rel_path.as_deref(), first.decided_at), (None, None));
    assert_eq!(first.file_name, "1.jpg");
    assert_eq!(
        (first.file_size, first.width, first.height),
        (1234, 400, 300)
    );
    let second = s.insert_upload(upload(ev, g, "2.jpg", 5)).unwrap();
    let third = s.insert_upload(upload(ev, g, "3.jpg", 20)).unwrap();
    s.insert_upload(upload(other, g, "x.jpg", 1)).unwrap();
    assert!(
        s.decide_upload(ev, second.id, Some(".keepsake-uploads/1-asha/2-2.jpg"), 30)
            .unwrap()
    );

    let ids = |status, offset, limit| -> Vec<i64> {
        s.list_uploads(ev, status, offset, limit)
            .unwrap()
            .into_iter()
            .map(|u| u.id)
            .collect()
    };
    assert_eq!(ids(UploadStatus::Pending, 0, 10), [first.id, third.id]);
    assert_eq!(ids(UploadStatus::Pending, 1, 10), [third.id]);
    assert_eq!(ids(UploadStatus::Pending, 0, 1), [first.id]);
    assert_eq!(ids(UploadStatus::Approved, 0, 10), [second.id]);
    assert!(ids(UploadStatus::Rejected, 0, 10).is_empty());
    assert_eq!(s.count_uploads(ev, UploadStatus::Pending).unwrap(), 2);
    assert_eq!(s.count_uploads(ev, UploadStatus::Approved).unwrap(), 1);
    assert_eq!(s.count_uploads(other, UploadStatus::Pending).unwrap(), 1);
    assert_eq!(s.event_counts(ev).unwrap().pending_uploads, 2);

    let got = s.get_upload(ev, second.id).unwrap().unwrap();
    assert_eq!(got.status, UploadStatus::Approved);
    assert_eq!(
        got.rel_path.as_deref(),
        Some(".keepsake-uploads/1-asha/2-2.jpg")
    );
    assert_eq!(got.decided_at, Some(30));
    assert!(
        s.get_upload(other, second.id).unwrap().is_none(),
        "another event's id"
    );
}

#[test]
fn rejected_uploads_do_not_count_toward_the_cap() {
    let s = store();
    let ev = event(&s, "a");
    let asha = guest(&s, ev, "Asha", 1);
    let ravi = guest(&s, ev, "Ravi", 2);
    let a = s.insert_upload(upload(ev, asha, "a.jpg", 1)).unwrap();
    let b = s.insert_upload(upload(ev, asha, "b.jpg", 2)).unwrap();
    s.insert_upload(upload(ev, asha, "c.jpg", 3)).unwrap();
    s.insert_upload(upload(ev, ravi, "d.jpg", 4)).unwrap();
    assert_eq!(s.count_guest_uploads(asha).unwrap(), 3);
    assert!(
        s.decide_upload(ev, a.id, Some(".keepsake-uploads/x/1-a.jpg"), 5)
            .unwrap()
    );
    assert_eq!(
        s.count_guest_uploads(asha).unwrap(),
        3,
        "approved still counts"
    );
    assert!(s.decide_upload(ev, b.id, None, 6).unwrap());
    assert_eq!(s.count_guest_uploads(asha).unwrap(), 2, "rejected does not");
    assert_eq!(s.count_guest_uploads(ravi).unwrap(), 1);
    assert_eq!(
        s.get_upload(ev, b.id).unwrap().unwrap().status,
        UploadStatus::Rejected
    );
}

#[test]
fn decide_is_once_only() {
    let s = store();
    let ev = event(&s, "a");
    let g = guest(&s, ev, "Asha", 1);
    let u = s.insert_upload(upload(ev, g, "a.jpg", 1)).unwrap();
    assert!(
        s.decide_upload(ev, u.id, Some(".keepsake-uploads/1-asha/1-a.jpg"), 5)
            .unwrap()
    );
    let before = s.get_upload(ev, u.id).unwrap().unwrap();
    assert!(
        !s.decide_upload(ev, u.id, None, 9).unwrap(),
        "already approved"
    );
    assert!(!s.decide_upload(ev, u.id, Some("other"), 9).unwrap());
    assert_eq!(s.get_upload(ev, u.id).unwrap().unwrap(), before);

    let r = s.insert_upload(upload(ev, g, "b.jpg", 2)).unwrap();
    assert!(s.decide_upload(ev, r.id, None, 5).unwrap());
    let before = s.get_upload(ev, r.id).unwrap().unwrap();
    assert!(
        !s.decide_upload(ev, r.id, Some("x"), 9).unwrap(),
        "already rejected"
    );
    assert_eq!(s.get_upload(ev, r.id).unwrap().unwrap(), before);

    // Another event's id, an unknown id and a deleted id are not decided either.
    let other = event(&s, "b");
    let p = s.insert_upload(upload(ev, g, "c.jpg", 3)).unwrap();
    assert!(!s.decide_upload(other, p.id, None, 9).unwrap());
    assert!(!s.decide_upload(ev, 9999, None, 9).unwrap());
    s.delete_upload(p.id).unwrap();
    assert!(s.get_upload(ev, p.id).unwrap().is_none());
    assert!(!s.decide_upload(ev, p.id, None, 9).unwrap());
}

#[test]
fn deleting_the_event_deletes_its_uploads() {
    let s = store();
    let ev = event(&s, "a");
    let keep = event(&s, "b");
    let g = guest(&s, ev, "Asha", 1);
    let k = guest(&s, keep, "Ravi", 2);
    let u = s.insert_upload(upload(ev, g, "a.jpg", 1)).unwrap();
    let kept = s.insert_upload(upload(keep, k, "b.jpg", 1)).unwrap();
    s.delete_event(ev).unwrap();
    assert!(s.get_upload(ev, u.id).unwrap().is_none());
    assert_eq!(s.count_uploads(ev, UploadStatus::Pending).unwrap(), 0);
    assert_eq!(s.count_guest_uploads(g).unwrap(), 0);
    assert!(s.get_upload(keep, kept.id).unwrap().is_some());
    // Ids are not reused.
    let next = s.insert_upload(upload(keep, k, "c.jpg", 2)).unwrap();
    assert!(next.id > u.id.max(kept.id));
}
