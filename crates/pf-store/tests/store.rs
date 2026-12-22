use std::collections::HashSet;
use std::path::Path;

use pf_core::Error;
use pf_core::api::{DownloadMode, EntryFields, EventStatus, FieldRule, LogKind, PhotoFilter};
use pf_core::types::{BBox, EventId, GuestId, PhotoId};
use pf_store::*;
use serde_json::json;

fn store() -> Store {
    Store::open_in_memory().expect("open in-memory store")
}

fn new_event(slug: &str, created_at: i64) -> NewEvent {
    NewEvent {
        slug: slug.to_string(),
        name: format!("Event {slug}"),
        photo_dir: format!("C:/photos/{slug}"),
        password_hash: "hash-1".to_string(),
        created_at,
    }
}

fn new_photo(event_id: EventId, rel_path: &str) -> NewPhoto {
    NewPhoto {
        event_id,
        rel_path: rel_path.to_string(),
        file_size: 1234,
        mtime_ms: 1_700_000_000_000,
        width: 4000,
        height: 3000,
        indexed_at: 1_700_000_100,
        converted: false,
        analysis: None,
    }
}

fn face(seed: f32) -> NewFace {
    NewFace {
        bbox: BBox {
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 120.0,
        },
        det_score: 0.9,
        embedding: (0..512).map(|i| i as f32 * 0.001 + seed).collect(),
        signals: None,
    }
}

fn add_photo(s: &Store, event_id: EventId, rel_path: &str, faces: usize) -> PhotoId {
    let faces: Vec<NewFace> = (0..faces).map(|i| face(i as f32)).collect();
    s.insert_photo(new_photo(event_id, rel_path), &faces)
        .expect("insert photo")
        .0
}

fn new_guest(event_id: EventId, name: &str, token: u8, now: i64) -> NewGuest {
    NewGuest {
        event_id,
        name: name.to_string(),
        contact: Contact {
            phone: None,
            email: Some(format!("{name}@example.com")),
        },
        token_hash: [token; 32],
        password_version: 1,
        ip: Some("203.0.113.7".to_string()),
        country: Some("IN".to_string()),
        user_agent: Some("Mozilla/5.0".to_string()),
        now,
        link_id: None,
    }
}

fn log(s: &Store, ts: i64, event_id: EventId, guest_id: Option<GuestId>, kind: LogKind) {
    s.log_access(NewLogEntry {
        ts,
        event_id,
        guest_id,
        kind,
        detail: json!({ "ts": ts }),
        ip: Some("203.0.113.7".to_string()),
        country: None,
        user_agent: Some("UA".to_string()),
    })
    .expect("log access");
}

fn count(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .expect("count rows")
}

fn raw(path: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(path).expect("open raw connection")
}

#[test]
fn open_twice_is_idempotent_and_wal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    {
        let s = Store::open(&path).unwrap();
        s.set_setting("port", "8470").unwrap();
    }
    let s = Store::open(&path).unwrap();
    assert_eq!(s.get_setting("port").unwrap().as_deref(), Some("8470"));

    let conn = raw(&path);
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal");
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 17);
}

#[test]
fn settings_round_trip() {
    let s = store();
    assert_eq!(s.get_setting("cookie_key").unwrap(), None);
    s.set_setting("cookie_key", "abc").unwrap();
    assert_eq!(s.get_setting("cookie_key").unwrap().as_deref(), Some("abc"));
    s.set_setting("cookie_key", "def").unwrap();
    assert_eq!(s.get_setting("cookie_key").unwrap().as_deref(), Some("def"));
}

#[test]
fn create_event_uses_defaults_and_lists_newest_first() {
    let s = store();
    let a = s.create_event(new_event("alpha", 100)).unwrap();
    let b = s.create_event(new_event("beta", 200)).unwrap();
    assert_eq!(a.slug, "alpha");
    assert_eq!(a.name, "Event alpha");
    assert_eq!(a.password_version, 1);
    assert_eq!(a.cover_photo_id, None);
    assert_eq!(a.status, EventStatus::Open);
    assert_eq!(a.match_threshold, pf_core::config::DEFAULT_MATCH_THRESHOLD);
    assert!(a.allow_all_photos);
    assert_eq!(a.download_mode, DownloadMode::Originals);
    assert_eq!(a.entry_fields, EntryFields::default());
    assert_eq!(a.theme, pf_core::api::Theme::Ledger);
    assert_eq!(a.created_at, 100);

    let ids: Vec<EventId> = s.list_events().unwrap().iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![b.id, a.id]);
    assert_eq!(s.get_event(a.id).unwrap(), Some(a.clone()));
    assert_eq!(s.get_event_by_slug("beta").unwrap(), Some(b));
    assert_eq!(s.get_event(9999).unwrap(), None);
    assert_eq!(s.get_event_by_slug("nope").unwrap(), None);
}

#[test]
fn duplicate_slug_is_slug_taken() {
    let s = store();
    s.create_event(new_event("party", 1)).unwrap();
    let err = s.create_event(new_event("party", 2)).unwrap_err();
    assert!(
        matches!(err, Error::Invalid(ref c) if c == "slug_taken"),
        "{err:?}"
    );
}

#[test]
fn derivative_rev_starts_at_zero_and_counts_up() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let other = s.create_event(new_event("other", 2)).unwrap();
    assert_eq!(e.derivative_rev, 0);
    assert_eq!(s.bump_derivative_rev(e.id).unwrap(), 1);
    assert_eq!(s.bump_derivative_rev(e.id).unwrap(), 2);
    assert_eq!(s.get_event(e.id).unwrap().unwrap().derivative_rev, 2);
    assert_eq!(s.get_event(other.id).unwrap().unwrap().derivative_rev, 0);
}

#[test]
fn password_change_bumps_version() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();

    let renamed = s
        .update_event(
            e.id,
            EventUpdate {
                name: Some("Renamed".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(renamed.name, "Renamed");
    assert_eq!(renamed.password_version, 1);
    assert_eq!(renamed.password_hash, "hash-1");

    let changed = s
        .update_event(
            e.id,
            EventUpdate {
                password_hash: Some("hash-2".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(changed.password_hash, "hash-2");
    assert_eq!(changed.password_version, 2);
    assert_eq!(changed.name, "Renamed");
}

#[test]
fn update_event_sets_every_field() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let asks_phone = EntryFields {
        phone: FieldRule::Required,
        email: FieldRule::Optional,
    };
    let u = s
        .update_event(
            e.id,
            EventUpdate {
                name: None,
                photo_dir: Some("D:/new".into()),
                password_hash: None,
                cover_photo_id: None,
                status: Some(EventStatus::Locked),
                match_threshold: Some(0.33),
                allow_all_photos: Some(false),
                download_mode: Some(DownloadMode::Previews),
                entry_fields: Some(asks_phone),
                theme: Some(pf_core::api::Theme::Nocturne),
                features: None,
            },
        )
        .unwrap();
    assert_eq!(u.photo_dir, "D:/new");
    assert_eq!(u.status, EventStatus::Locked);
    assert_eq!(u.match_threshold, 0.33);
    assert!(!u.allow_all_photos);
    assert_eq!(u.download_mode, DownloadMode::Previews);
    assert_eq!(u.entry_fields, asks_phone);
    assert_eq!(u.theme, pf_core::api::Theme::Nocturne);
    assert_eq!(s.get_event(e.id).unwrap(), Some(u));

    let u = s
        .update_event(
            e.id,
            EventUpdate {
                status: Some(EventStatus::Closed),
                download_mode: Some(DownloadMode::None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(u.status, EventStatus::Closed);
    assert_eq!(u.download_mode, DownloadMode::None);

    let err = s.update_event(9999, EventUpdate::default()).unwrap_err();
    assert!(matches!(err, Error::NotFound), "{err:?}");
}

#[test]
fn cover_can_be_set_and_cleared() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let p = add_photo(&s, e.id, "a.jpg", 0);
    let set = s
        .update_event(
            e.id,
            EventUpdate {
                cover_photo_id: Some(Some(p)),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(set.cover_photo_id, Some(p));
    let kept = s
        .update_event(
            e.id,
            EventUpdate {
                name: Some("x".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(kept.cover_photo_id, Some(p));
    let cleared = s
        .update_event(
            e.id,
            EventUpdate {
                cover_photo_id: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.cover_photo_id, None);
}

#[test]
fn insert_photo_round_trips_embeddings() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let faces = vec![face(0.0), face(1.0)];
    let (pid, face_ids) = s.insert_photo(new_photo(e.id, "a.jpg"), &faces).unwrap();
    assert_eq!(face_ids.len(), 2);

    let photo = s.get_photo(e.id, pid).unwrap().unwrap();
    assert_eq!(photo.face_count, 2);
    assert_eq!(photo.rel_path, "a.jpg");
    assert_eq!(photo.file_size, 1234);
    assert_eq!((photo.width, photo.height), (4000, 3000));
    assert_eq!(photo.event_id, e.id);

    let loaded = s.load_faces(e.id).unwrap();
    assert_eq!(loaded.len(), 2);
    for (row, (fid, src)) in loaded.iter().zip(face_ids.iter().zip(&faces)) {
        assert_eq!(row.face_id, *fid);
        assert_eq!(row.photo_id, pid);
        let got: Vec<u32> = row.embedding.iter().map(|f| f.to_bits()).collect();
        let want: Vec<u32> = src.embedding.iter().map(|f| f.to_bits()).collect();
        assert_eq!(got, want);
    }

    let files = s.list_photo_files(e.id).unwrap();
    assert_eq!(
        files,
        vec![PhotoFile {
            id: pid,
            rel_path: "a.jpg".into(),
            file_size: 1234,
            mtime_ms: 1_700_000_000_000,
            converted: false,
        }]
    );
    let counts = s.event_counts(e.id).unwrap();
    assert_eq!((counts.photos, counts.faces, counts.guests), (1, 2, 0));
}

#[test]
fn insert_photo_clears_previous_error() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let err = IndexErrorRow {
        rel_path: "a.jpg".into(),
        file_size: 10,
        mtime_ms: 20,
        message: "decode failed".into(),
        ts: 30,
    };
    s.record_index_error(e.id, err.clone()).unwrap();
    s.record_index_error(
        e.id,
        IndexErrorRow {
            message: "still broken".into(),
            ts: 31,
            ..err.clone()
        },
    )
    .unwrap();
    let listed = s.list_index_errors(e.id).unwrap();
    assert_eq!(listed.len(), 1, "upsert by (event, rel_path)");
    assert_eq!(listed[0].message, "still broken");
    assert_eq!(listed[0].ts, 31);

    add_photo(&s, e.id, "a.jpg", 1);
    assert!(s.list_index_errors(e.id).unwrap().is_empty());
}

#[test]
fn insert_photo_replaces_same_path() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    add_photo(&s, e.id, "a.jpg", 2);
    let p2 = add_photo(&s, e.id, "a.jpg", 1);
    assert_eq!(s.list_photo_ids(e.id).unwrap(), vec![p2]);
    assert_eq!(s.load_faces(e.id).unwrap().len(), 1);
}

#[test]
fn insert_photo_replace_keeps_cover() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let other = s.create_event(new_event("other", 2)).unwrap();
    let old = add_photo(&s, e.id, "a.jpg", 1);
    let other_cover = add_photo(&s, other.id, "a.jpg", 1);
    for (ev, cover) in [(e.id, old), (other.id, other_cover)] {
        s.update_event(
            ev,
            EventUpdate {
                cover_photo_id: Some(Some(cover)),
                ..Default::default()
            },
        )
        .unwrap();
    }

    let new = add_photo(&s, e.id, "a.jpg", 2);
    assert_ne!(new, old);
    assert_eq!(
        s.get_event(e.id).unwrap().unwrap().cover_photo_id,
        Some(new)
    );
    assert_eq!(
        s.get_event(other.id).unwrap().unwrap().cover_photo_id,
        Some(other_cover),
        "other events' covers are untouched"
    );

    // A brand-new path does not touch any cover.
    add_photo(&s, e.id, "b.jpg", 0);
    assert_eq!(
        s.get_event(e.id).unwrap().unwrap().cover_photo_id,
        Some(new)
    );
}

#[test]
fn list_photos_orders_by_rel_path_and_pages() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let b = add_photo(&s, e.id, "b.jpg", 0);
    let a = add_photo(&s, e.id, "a.jpg", 0);
    let c = add_photo(&s, e.id, "sub/c.jpg", 0);

    let all: Vec<String> = s
        .list_photos(e.id, 0, 100)
        .unwrap()
        .into_iter()
        .map(|p| p.rel_path)
        .collect();
    assert_eq!(all, vec!["a.jpg", "b.jpg", "sub/c.jpg"]);

    let page = s.list_photos(e.id, 1, 1).unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].rel_path, "b.jpg");

    assert_eq!(s.list_photo_ids(e.id).unwrap(), vec![a, b, c]);
}

#[test]
fn get_photos_by_ids_keeps_order_drops_foreign() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let other = s.create_event(new_event("other", 2)).unwrap();
    let p1 = add_photo(&s, e.id, "1.jpg", 0);
    let p2 = add_photo(&s, e.id, "2.jpg", 0);
    let foreign = add_photo(&s, other.id, "x.jpg", 0);

    let got: Vec<PhotoId> = s
        .get_photos_by_ids(e.id, &[p2, foreign, p1, 999])
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(got, vec![p2, p1]);
    assert_eq!(s.get_photo(e.id, foreign).unwrap(), None);
}

#[test]
fn delete_photos_cascades_faces() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let p1 = add_photo(&s, e.id, "1.jpg", 2);
    let p2 = add_photo(&s, e.id, "2.jpg", 1);
    s.update_event(
        e.id,
        EventUpdate {
            cover_photo_id: Some(Some(p1)),
            ..Default::default()
        },
    )
    .unwrap();

    s.delete_photos(&[p1, p2]).unwrap();
    assert!(s.load_faces(e.id).unwrap().is_empty());
    assert!(s.list_photo_ids(e.id).unwrap().is_empty());
    assert_eq!(s.get_event(e.id).unwrap().unwrap().cover_photo_id, None);
    s.delete_photos(&[]).unwrap();
}

#[test]
fn delete_event_leaves_no_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    let s = Store::open(&path).unwrap();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let keep = s.create_event(new_event("keep", 2)).unwrap();
    let a = add_photo(&s, e.id, "a.jpg", 2);
    ex(&s, e.id, &[a]);
    s.record_index_error(
        e.id,
        IndexErrorRow {
            rel_path: "bad.jpg".into(),
            file_size: 1,
            mtime_ms: 2,
            message: "boom".into(),
            ts: 3,
        },
    )
    .unwrap();
    let g = s.create_guest(new_guest(e.id, "ann", 1, 10)).unwrap();
    log(&s, 11, e.id, Some(g.id), LogKind::Enter);

    s.delete_event(e.id).unwrap();
    assert_eq!(s.get_event(e.id).unwrap(), None);
    assert!(s.get_event(keep.id).unwrap().is_some());

    let conn = raw(&path);
    for table in [
        "photos",
        "faces",
        "guests",
        "access_log",
        "index_errors",
        "photo_exclusions",
    ] {
        assert_eq!(count(&conn, table), 0, "{table}");
    }
    assert_eq!(count(&conn, "events"), 1);
}

#[test]
fn guest_token_lookup_and_revoke() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let g = s.create_guest(new_guest(e.id, "ann", 7, 100)).unwrap();
    assert_eq!(g.name, "ann");
    assert_eq!(g.contact.email.as_deref(), Some("ann@example.com"));
    assert_eq!(g.password_version, 1);
    assert_eq!((g.created_at, g.last_seen, g.revoked_at), (100, 100, None));
    assert_eq!(g.ip.as_deref(), Some("203.0.113.7"));
    assert_eq!(g.country.as_deref(), Some("IN"));
    assert_eq!(g.user_agent.as_deref(), Some("Mozilla/5.0"));

    assert_eq!(s.find_guest_by_token(&[7; 32]).unwrap(), Some(g.clone()));
    assert_eq!(s.find_guest_by_token(&[8; 32]).unwrap(), None);
    assert_eq!(s.get_guest(g.id).unwrap(), Some(g.clone()));
    assert_eq!(s.get_guest(9999).unwrap(), None);

    s.touch_guest(g.id, 150).unwrap();
    assert_eq!(s.get_guest(g.id).unwrap().unwrap().last_seen, 150);

    s.revoke_guest(g.id, 200).unwrap();
    let revoked = s.find_guest_by_token(&[7; 32]).unwrap().unwrap();
    assert_eq!(revoked.revoked_at, Some(200));
}

#[test]
fn guest_summary_counts_by_kind() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let other = s.create_event(new_event("other", 2)).unwrap();
    let ann = s.create_guest(new_guest(e.id, "ann", 1, 10)).unwrap();
    let bob = s.create_guest(new_guest(e.id, "bob", 2, 10)).unwrap();
    let cat = s.create_guest(new_guest(other.id, "cat", 3, 10)).unwrap();
    s.touch_guest(bob.id, 50).unwrap();
    s.touch_guest(cat.id, 40).unwrap();

    let kinds = [
        LogKind::Enter,
        LogKind::Search,
        LogKind::Search,
        LogKind::View,
        LogKind::View,
        LogKind::View,
        LogKind::Download,
        LogKind::Zip,
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        log(&s, 20 + i as i64, e.id, Some(ann.id), kind);
    }
    log(&s, 30, e.id, Some(bob.id), LogKind::View);
    log(&s, 31, e.id, None, LogKind::EnterFailed);

    let all = s.list_guests(None).unwrap();
    let order: Vec<GuestId> = all.iter().map(|g| g.guest.id).collect();
    assert_eq!(order, vec![bob.id, cat.id, ann.id], "last_seen DESC");

    let for_event = s.list_guests(Some(e.id)).unwrap();
    assert_eq!(for_event.len(), 2);
    let a = for_event.iter().find(|g| g.guest.id == ann.id).unwrap();
    assert_eq!((a.searches, a.views, a.downloads), (2, 3, 2));
    let b = for_event.iter().find(|g| g.guest.id == bob.id).unwrap();
    assert_eq!((b.searches, b.views, b.downloads), (0, 1, 0));
    let c = &s.list_guests(Some(other.id)).unwrap()[0];
    assert_eq!((c.searches, c.views, c.downloads), (0, 0, 0));
    assert_eq!(s.event_counts(e.id).unwrap().guests, 2);
}

#[test]
fn log_filters_by_event_and_guest_newest_first() {
    let s = store();
    let e1 = s.create_event(new_event("one", 1)).unwrap();
    let e2 = s.create_event(new_event("two", 2)).unwrap();
    let mut guest = new_guest(e1.id, "ann", 1, 10);
    guest.user_agent = Some("UA".into());
    let ann = s.create_guest(guest).unwrap();
    let bob = s.create_guest(new_guest(e2.id, "bob", 2, 10)).unwrap();

    log(&s, 100, e1.id, Some(ann.id), LogKind::Enter);
    log(&s, 300, e1.id, Some(ann.id), LogKind::View);
    log(&s, 300, e1.id, None, LogKind::EnterFailed); // same ts, higher id
    log(&s, 200, e2.id, Some(bob.id), LogKind::Search);

    let all = s.query_log(&LogFilter::default()).unwrap();
    let ts: Vec<i64> = all.iter().map(|r| r.ts).collect();
    assert_eq!(ts, vec![300, 300, 200, 100]);
    assert_eq!(all[0].kind, LogKind::EnterFailed);
    assert_eq!(all[0].guest_id, None);
    assert_eq!(all[0].guest_name, None);
    assert_eq!(all[1].kind, LogKind::View);
    assert_eq!(all[1].guest_name.as_deref(), Some("ann"));
    assert_eq!(all[1].contact.email.as_deref(), Some("ann@example.com"));
    assert_eq!(all[1].event_name, "Event one");
    assert_eq!(all[1].detail, json!({ "ts": 300 }));
    assert_eq!(all[1].ip.as_deref(), Some("203.0.113.7"));
    assert_eq!(all[1].user_agent.as_deref(), Some("UA"));
    assert_eq!(all[1].country, None);

    let only_e1 = s
        .query_log(&LogFilter {
            event_id: Some(e1.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(only_e1.len(), 3);
    assert!(only_e1.iter().all(|r| r.event_id == e1.id));

    let only_bob = s
        .query_log(&LogFilter {
            guest_id: Some(bob.id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(only_bob.len(), 1);
    assert_eq!(only_bob[0].kind, LogKind::Search);
    assert_eq!(only_bob[0].event_name, "Event two");

    let page = s
        .query_log(&LogFilter {
            offset: 1,
            limit: 2,
            ..Default::default()
        })
        .unwrap();
    let ts: Vec<i64> = page.iter().map(|r| r.ts).collect();
    assert_eq!(ts, vec![300, 200]);
}

#[test]
fn log_people_groups_guests_by_who_they_say_they_are() {
    let s = store();
    let e1 = s.create_event(new_event("one", 1)).unwrap();
    let e2 = s.create_event(new_event("two", 2)).unwrap();
    let mut token = 0;
    let mut enter = |event: EventId, name: &str, phone: Option<&str>, email: Option<&str>, ts| {
        token += 1;
        let guest = s
            .create_guest(NewGuest {
                contact: Contact {
                    phone: phone.map(Into::into),
                    email: email.map(Into::into),
                },
                ..new_guest(event, name, token, ts)
            })
            .unwrap();
        log(&s, ts, event, Some(guest.id), LogKind::Enter);
        guest.id
    };
    let phone = enter(
        e1.id,
        "José García",
        Some("+91 98765-43210"),
        Some("J@x.in"),
        10,
    );
    let laptop = enter(
        e1.id,
        " JOSÉ  garcía",
        Some("919876543210"),
        Some("j@x.in"),
        20,
    );
    let namesake = enter(e1.id, "José García", None, None, 30);
    let other_event = enter(
        e2.id,
        "José García",
        Some("+91 98765-43210"),
        Some("j@x.in"),
        40,
    );
    log(&s, 50, e1.id, Some(phone), LogKind::View);
    for (ts, name) in [(5, "100% me"), (6, "Mallory")] {
        s.log_access(NewLogEntry {
            ts,
            event_id: e1.id,
            guest_id: None,
            kind: LogKind::EnterFailed,
            detail: json!({ "name": name }),
            ip: None,
            country: None,
            user_agent: None,
        })
        .unwrap();
    }
    let people = |f: LogFilter| -> Vec<(Option<GuestId>, u32)> {
        let rows = s.query_log_people(&f).unwrap();
        rows.iter().map(|p| (p.guest_id, p.entries)).collect()
    };
    let search = |text: &str| LogFilter {
        search: Some(text.into()),
        ..Default::default()
    };
    let all = [
        (Some(phone), 3),
        (Some(other_event), 1),
        (Some(namesake), 1),
        (None, 2),
    ];
    assert_eq!(people(LogFilter::default()), all);
    assert_eq!(people(search("  ")), all, "a blank search is no search");
    assert_eq!(people(search("JOSÉ g")).len(), 3);
    assert_eq!(people(search("98765 43")).len(), 2);
    assert_eq!(people(search("J@X.IN")).len(), 2);
    assert_eq!(people(search("mallory")), [(None, 1)]);
    assert_eq!(people(search("%")), [(None, 1)], "no wildcards");
    assert!(people(search("Table 5")).is_empty());
    let shown = LogFilter {
        hide_failed: true,
        event_id: Some(e1.id),
        ..Default::default()
    };
    assert_eq!(people(shown), [(Some(phone), 3), (Some(namesake), 1)]);
    let viewers = LogFilter {
        kind: Some(LogKind::View),
        ..Default::default()
    };
    assert_eq!(people(viewers), [(Some(phone), 1)]);
    let second = LogFilter {
        offset: 1,
        limit: 1,
        ..Default::default()
    };
    assert_eq!(people(second), [(Some(other_event), 1)]);

    // Any guest of the person expands to all of their entries.
    for id in [phone, laptop] {
        let rows = s
            .query_log(&LogFilter {
                person: Some(id),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(rows.iter().map(|r| r.ts).collect::<Vec<_>>(), [50, 20, 10]);
    }
    let rows = s
        .query_log(&LogFilter {
            person: Some(namesake),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(rows.len(), 1, "no contact details is not the same person");
}

#[test]
fn admin_session_expiry() {
    let s = store();
    let k1 = [1u8; 32];
    let k2 = [2u8; 32];
    let k3 = [3u8; 32];
    s.create_admin_session(&k1, 100, 200).unwrap();
    assert!(s.admin_session_valid(&k1, 150).unwrap());
    assert!(!s.admin_session_valid(&k1, 200).unwrap());
    assert!(!s.admin_session_valid(&k1, 250).unwrap());
    assert!(!s.admin_session_valid(&k2, 150).unwrap());

    s.create_admin_session(&k2, 100, 1000).unwrap();
    s.create_admin_session(&k3, 100, 1000).unwrap();
    s.delete_admin_session(&k3).unwrap();
    assert!(!s.admin_session_valid(&k3, 150).unwrap());

    s.create_admin_session(&k3, 100, 1000).unwrap();
    s.replace_admin_password("admin_password_hash", "changed", Some(&k2))
        .unwrap();
    assert!(s.admin_session_valid(&k2, 150).unwrap());
    assert!(!s.admin_session_valid(&k3, 150).unwrap());

    s.replace_admin_password("admin_password_hash", "reset", None)
        .unwrap();
    assert!(!s.admin_session_valid(&k2, 150).unwrap());
}

#[test]
fn delete_index_errors_by_path() {
    let s = store();
    let e = s.create_event(new_event("party", 1)).unwrap();
    let other = s.create_event(new_event("other", 2)).unwrap();
    let err = |rel: &str| IndexErrorRow {
        rel_path: rel.into(),
        file_size: 10,
        mtime_ms: 20,
        message: "decode failed".into(),
        ts: 30,
    };
    for rel in ["a.jpg", "b.jpg", "c.jpg"] {
        s.record_index_error(e.id, err(rel)).unwrap();
    }
    s.record_index_error(other.id, err("a.jpg")).unwrap();

    s.delete_index_errors(e.id, &[]).unwrap();
    assert_eq!(s.list_index_errors(e.id).unwrap().len(), 3);

    s.delete_index_errors(
        e.id,
        &[
            "a.jpg".to_string(),
            "c.jpg".to_string(),
            "zzz.jpg".to_string(),
        ],
    )
    .unwrap();
    let left: Vec<String> = s
        .list_index_errors(e.id)
        .unwrap()
        .into_iter()
        .map(|r| r.rel_path)
        .collect();
    assert_eq!(left, ["b.jpg"]);
    assert_eq!(
        s.list_index_errors(other.id).unwrap().len(),
        1,
        "other events untouched"
    );
}

// Guest image URLs embed the photo id and are cached as immutable, so ids must never repeat.

#[test]
fn replaced_last_photo_gets_a_fresh_id() {
    let s = store();
    let ev = s.create_event(new_event("ids", 1)).unwrap();
    let a = add_photo(&s, ev.id, "a.jpg", 1);
    let b = add_photo(&s, ev.id, "b.jpg", 1);
    // Re-indexing the newest photo replaces its row.
    let b2 = add_photo(&s, ev.id, "b.jpg", 1);
    assert!(b2 > b, "replaced photo reused id {b}");
    // Deleting the newest photo and adding another never hands its id out again.
    s.delete_photos(&[b2]).unwrap();
    let c = add_photo(&s, ev.id, "c.jpg", 1);
    assert!(c > b2, "new photo {c} reused a deleted id ({b2})");
    assert!(a < b);
}

#[test]
fn recreated_event_gets_fresh_event_photo_and_guest_ids() {
    let s = store();
    let first = s.create_event(new_event("engagement", 1)).unwrap();
    let p1 = add_photo(&s, first.id, "a.jpg", 1);
    let p2 = add_photo(&s, first.id, "b.jpg", 0);
    let g1 = s.create_guest(new_guest(first.id, "Asha", 1, 10)).unwrap();
    s.delete_event(first.id).unwrap();

    let again = s.create_event(new_event("engagement", 2)).unwrap();
    assert!(again.id > first.id, "event id {} reused", first.id);
    let q1 = add_photo(&s, again.id, "a.jpg", 1);
    assert!(q1 > p1.max(p2), "photo id {q1} reused");
    let g2 = s.create_guest(new_guest(again.id, "Asha", 2, 20)).unwrap();
    assert!(g2.id > g1.id, "guest id {} reused", g1.id);
}

fn ex(s: &Store, ev: EventId, ids: &[PhotoId]) -> ExclusionChange {
    s.set_photos_excluded(ev, ids, true, 1).unwrap()
}

#[test]
fn excluded_photo_leaves_every_shared_query() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    let ids: Vec<_> = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]
        .iter()
        .map(|p| add_photo(&s, ev, p, 1))
        .collect();
    assert_eq!(
        ex(&s, ev, &[ids[1]]),
        ExclusionChange {
            changed: 1,
            cover_cleared: false
        }
    );
    assert_eq!(s.get_shared_photo(ev, ids[1]).unwrap(), None);
    assert!(s.get_photo(ev, ids[1]).unwrap().unwrap().excluded); // the owner still sees it
    let (p1, p2) = (
        s.list_shared_photos(ev, 0, 2).unwrap(),
        s.list_shared_photos(ev, 2, 2).unwrap(),
    );
    let paged: Vec<_> = p1.iter().chain(&p2).map(|p| p.id).collect();
    assert_eq!(paged, [ids[0], ids[2], ids[3], ids[4]]); // no gap, no repeat
    assert_eq!(s.list_shared_photo_ids(ev).unwrap(), paged);
    assert_eq!(s.count_shared_photos(ev).unwrap(), 4);
    assert_eq!(
        s.get_shared_photos_by_ids(ev, &[ids[4], ids[1], ids[0]])
            .unwrap()
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [ids[4], ids[0]]
    );
    assert_eq!(
        s.list_excluded_photo_ids(ev).unwrap(),
        HashSet::from([ids[1]])
    );
    let c = s.event_counts(ev).unwrap();
    assert_eq!((c.photos, c.excluded), (5, 1));
    // Re-sharing restores it; repeating a change is a no-op.
    assert_eq!(
        s.set_photos_excluded(ev, &[ids[1]], false, 2)
            .unwrap()
            .changed,
        1
    );
    assert_eq!(
        s.set_photos_excluded(ev, &[ids[1]], false, 2)
            .unwrap()
            .changed,
        0
    );
    assert_eq!(s.count_shared_photos(ev).unwrap(), 5);
}

#[test]
fn exclusion_survives_replace_and_delete_readd() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    let old = add_photo(&s, ev, "sub/a.jpg", 1);
    ex(&s, ev, &[old]);
    let replaced = add_photo(&s, ev, "sub/a.jpg", 2); // changed file: same path, new id
    assert_ne!(replaced, old);
    assert_eq!(s.get_shared_photo(ev, replaced).unwrap(), None);
    s.delete_photos(&[replaced]).unwrap(); // file removed ...
    let back = add_photo(&s, ev, "sub/a.jpg", 1); // ... and put back
    assert_eq!(s.get_shared_photo(ev, back).unwrap(), None);
    assert_eq!(s.event_counts(ev).unwrap().excluded, 1);
}

#[test]
fn cover_and_exclusion_never_overlap() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    let (a, b) = (add_photo(&s, ev, "a.jpg", 0), add_photo(&s, ev, "b.jpg", 0));
    s.update_event(
        ev,
        EventUpdate {
            cover_photo_id: Some(Some(a)),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        ex(&s, ev, &[a, b]),
        ExclusionChange {
            changed: 2,
            cover_cleared: true
        }
    );
    assert_eq!(s.get_event(ev).unwrap().unwrap().cover_photo_id, None);
    let err = s
        .update_event(
            ev,
            EventUpdate {
                cover_photo_id: Some(Some(b)),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, pf_core::Error::Invalid(ref c) if c == "cover_excluded"));
    assert_eq!(s.get_event(ev).unwrap().unwrap().cover_photo_id, None);
}

#[test]
fn folder_exclusion_matches_only_that_folder() {
    let s = store();
    let ev = s.create_event(new_event("a", 1)).unwrap().id;
    for p in [
        "fam/a.jpg",
        "fam/day 2/b.jpg",
        "family/c.jpg",
        "fam%/d.jpg",
        "fa_/e.jpg",
        "fam",
        "x.jpg",
    ] {
        add_photo(&s, ev, p, 0);
    }
    assert_eq!(
        s.set_folder_excluded(ev, "fa_", true, 1).unwrap().changed,
        1
    ); // `_` is not a wildcard
    assert_eq!(
        s.set_folder_excluded(ev, "fam%", true, 1).unwrap().changed,
        1
    ); // nor is `%`
    assert_eq!(
        s.set_folder_excluded(ev, "fam", true, 1).unwrap().changed,
        2
    ); // not `family/`, not the file `fam`
    let shared: Vec<_> = s
        .list_shared_photos(ev, 0, 50)
        .unwrap()
        .into_iter()
        .map(|p| p.rel_path)
        .collect();
    assert_eq!(shared, ["fam", "family/c.jpg", "x.jpg"]);
    assert_eq!(
        s.set_folder_excluded(ev, "fam", false, 2).unwrap().changed,
        2
    );
    assert_eq!(s.count_shared_photos(ev).unwrap(), 5);
}

#[test]
fn folders_filters_and_rev() {
    let s = store();
    let (ev, other) = (
        s.create_event(new_event("a", 1)).unwrap().id,
        s.create_event(new_event("b", 2)).unwrap().id,
    );
    let ids: Vec<_> = ["a/1.jpg", "a/b/2.jpg", "a/b/3.jpg", "z.jpg"]
        .iter()
        .map(|p| add_photo(&s, ev, p, 0))
        .collect();
    let foreign = add_photo(&s, other, "a/1.jpg", 0);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 0);
    assert_eq!(
        s.set_photos_excluded(ev, &[foreign, 999], true, 1)
            .unwrap()
            .changed,
        0
    ); // not this event's photos
    assert_eq!(s.exclusion_rev(ev).unwrap(), 0); // nothing changed, no bump
    ex(&s, ev, &[ids[1]]);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 1);
    assert_eq!(
        s.get_shared_photo(other, foreign).unwrap().map(|p| p.id),
        Some(foreign)
    ); // same path, other event
    assert_eq!(
        s.list_photo_folders(ev).unwrap(),
        [
            FolderCount {
                path: "a".into(),
                photos: 3,
                excluded: 1
            },
            FolderCount {
                path: "a/b".into(),
                photos: 2,
                excluded: 1
            },
        ]
    );
    let paths = |f, folder| {
        s.list_photos_filtered(ev, f, folder, 0, 50)
            .unwrap()
            .into_iter()
            .map(|p| p.rel_path)
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(PhotoFilter::Excluded, None), ["a/b/2.jpg"]);
    assert_eq!(
        paths(PhotoFilter::Shared, Some("a")),
        ["a/1.jpg", "a/b/3.jpg"]
    );
    assert_eq!(
        paths(PhotoFilter::All, Some("a/b")),
        ["a/b/2.jpg", "a/b/3.jpg"]
    );
    assert_eq!(
        s.count_photos_filtered(ev, PhotoFilter::Shared, None)
            .unwrap(),
        3
    );
}

#[test]
fn exclusions_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    let (ev, id) = {
        let s = Store::open(&path).unwrap();
        let ev = s.create_event(new_event("a", 1)).unwrap().id;
        let id = add_photo(&s, ev, "a.jpg", 1);
        ex(&s, ev, &[id]);
        (ev, id)
    };
    let s = Store::open(&path).unwrap();
    assert_eq!(s.get_shared_photo(ev, id).unwrap(), None);
    assert_eq!(s.exclusion_rev(ev).unwrap(), 1);
}

// HEIC photos are served from a JPEG copy; `converted` tells the guest routes so.

fn add_converted(s: &Store, event_id: EventId, rel_path: &str, converted: bool) -> PhotoId {
    s.insert_photo(
        NewPhoto {
            converted,
            ..new_photo(event_id, rel_path)
        },
        &[],
    )
    .expect("insert photo")
    .0
}

#[test]
fn converted_flag_round_trips() {
    let s = store();
    let ev = s.create_event(new_event("heic", 1)).unwrap().id;
    let heic = add_converted(&s, ev, "IMG_1.HEIC", true);
    let jpg = add_converted(&s, ev, "IMG_2.jpg", false);

    for (id, want) in [(heic, true), (jpg, false)] {
        assert_eq!(s.get_photo(ev, id).unwrap().unwrap().converted, want);
        assert_eq!(s.get_shared_photo(ev, id).unwrap().unwrap().converted, want);
    }
    let flags: Vec<(PhotoId, bool)> = s
        .get_shared_photos_by_ids(ev, &[heic, jpg])
        .unwrap()
        .into_iter()
        .map(|p| (p.id, p.converted))
        .collect();
    assert_eq!(flags, [(heic, true), (jpg, false)]);
    let files: Vec<(String, bool)> = s
        .list_photo_files(ev)
        .unwrap()
        .into_iter()
        .map(|f| (f.rel_path, f.converted))
        .collect();
    assert_eq!(
        files,
        [
            ("IMG_1.HEIC".to_string(), true),
            ("IMG_2.jpg".to_string(), false)
        ]
    );
}

#[test]
fn replacing_a_photo_takes_the_new_flag() {
    let s = store();
    let ev = s.create_event(new_event("heic", 1)).unwrap().id;
    add_converted(&s, ev, "x.jpg", true);
    let id = add_converted(&s, ev, "x.jpg", false);
    assert!(!s.get_photo(ev, id).unwrap().unwrap().converted);
    let id = add_converted(&s, ev, "x.jpg", true);
    assert!(s.get_photo(ev, id).unwrap().unwrap().converted);
    assert_eq!(s.list_photo_files(ev).unwrap().len(), 1);
}

/// A v3 data folder: its photos are not converted, and every recorded index error is cleared
/// so files that failed before HEIC support (e.g. a HEIC named `.jpg`) are retried once.
#[test]
fn migration_4_adds_converted_and_clears_index_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    {
        let conn = raw(&path);
        for sql in [
            include_str!("../migrations/001_init.sql"),
            include_str!("../migrations/002_autoincrement_ids.sql"),
            include_str!("../migrations/003_photo_exclusions.sql"),
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 3).unwrap();
        conn.execute_batch(
            "INSERT INTO events (id, slug, name, photo_dir, password_hash, created_at)
                 VALUES (1, 'old', 'Old', 'C:/o', 'h', 1);
             INSERT INTO photos (id, event_id, rel_path, file_size, mtime_ms, width, height,
                                 face_count, indexed_at)
                 VALUES (5, 1, 'a.jpg', 1, 1, 10, 10, 0, 1);
             INSERT INTO index_errors (event_id, rel_path, file_size, mtime_ms, message, ts)
                 VALUES (1, 'IMG_1.jpg', 1, 1, 'cannot decode', 1);",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    let version: i64 = raw(&path)
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 17);
    assert!(!s.get_photo(1, 5).unwrap().unwrap().converted);
    assert_eq!(s.list_photo_files(1).unwrap().len(), 1);
    assert!(s.list_index_errors(1).unwrap().is_empty());

    // The clear runs once: errors recorded after the upgrade survive a reopen.
    s.record_index_error(
        1,
        IndexErrorRow {
            rel_path: "b.jpg".into(),
            file_size: 1,
            mtime_ms: 1,
            message: "bad".into(),
            ts: 2,
        },
    )
    .unwrap();
    drop(s);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.list_index_errors(1).unwrap().len(), 1);
}

// ---------------------------------------------------------------- settings, analysis columns

#[test]
fn a_new_event_has_default_features() {
    let s = store();
    let ev = s.create_event(new_event("feat", 1)).unwrap();
    assert_eq!(ev.features, pf_core::api::EventFeatures::default());
    assert_eq!(
        s.get_event(ev.id).unwrap().unwrap().features,
        pf_core::api::EventFeatures::default()
    );
}

#[test]
fn features_round_trip() {
    use pf_core::api::{CleanupMode, EventFeatures, EventFeaturesPatch, Strictness};
    let s = store();
    let ev = s.create_event(new_event("feat", 1)).unwrap();
    let want = EventFeatures {
        expires_at: Some(1_800_000_000),
        downloads_until: Some(1_790_000_000),
        people_enabled: false,
        people_strictness: Strictness::Strict,
        bg_face_ratio: 0.5,
        guest_family: false,
        person_links: false,
        cleanup: CleanupMode::CollapseHide,
        cleanup_strictness: Strictness::Loose,
        uploads_enabled: true,
        upload_max_count: 7,
        upload_max_mb: 90,
        uploads_until: Some(1_795_000_000),
    };
    let patch = EventFeaturesPatch {
        expires_at: Some(want.expires_at),
        downloads_until: Some(want.downloads_until),
        people_enabled: Some(want.people_enabled),
        people_strictness: Some(want.people_strictness),
        bg_face_ratio: Some(want.bg_face_ratio),
        guest_family: Some(want.guest_family),
        person_links: Some(want.person_links),
        cleanup: Some(want.cleanup),
        cleanup_strictness: Some(want.cleanup_strictness),
        uploads_enabled: Some(want.uploads_enabled),
        upload_max_count: Some(want.upload_max_count),
        upload_max_mb: Some(want.upload_max_mb),
        uploads_until: Some(want.uploads_until),
    };
    let updated = s
        .update_event(
            ev.id,
            EventUpdate {
                features: Some(patch),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.features, want);
    assert_eq!(s.get_event(ev.id).unwrap().unwrap().features, want);

    // Absent keeps a value; `Some(None)` clears a time.
    let cleared = s
        .update_event(
            ev.id,
            EventUpdate {
                features: Some(EventFeaturesPatch {
                    expires_at: Some(None),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let want = EventFeatures {
        expires_at: None,
        ..want
    };
    assert_eq!(cleared.features, want);
    assert_eq!(s.get_event(ev.id).unwrap().unwrap().features, want);
}

#[test]
fn old_rows_read_back_with_null_signals() {
    let s = store();
    let ev = s.create_event(new_event("old", 1)).unwrap();
    let id = add_photo(&s, ev.id, "a.jpg", 2);
    let row = s.get_photo(ev.id, id).unwrap().unwrap();
    assert_eq!(row.burst_id, None);
    assert!(!row.auto_hidden);
    let counts = s.event_counts(ev.id).unwrap();
    assert_eq!(counts.unanalysed, 1);
    assert_eq!(counts.pending_uploads, 0);
}

#[test]
fn highlight_search_handles_camera_and_file_times_before_paging() {
    use pf_core::api::HighlightSearch;
    let s = store();
    let ev = s.create_event(new_event("gallery", 1)).unwrap();
    let other = s.create_event(new_event("other", 1)).unwrap();
    s.insert_photo(new_photo(other.id, "day/c.jpg"), &[])
        .unwrap();
    let add = |name: &str, mtime_ms, analysis| {
        s.insert_photo(
            NewPhoto {
                mtime_ms,
                analysis,
                ..new_photo(ev.id, name)
            },
            &[],
        )
        .unwrap()
        .0
    };
    let a = add("day/a.jpg", 1, Some(photo_signals(1)));
    let b = add("day/b.jpg", 1_700_003_600_000, None);
    add("day/c.jpg", 1_700_003_660_000, None);
    add("day/no-date.jpg", 0, None);
    let hidden = add("day/hidden.jpg", 1_700_003_600_000, None);
    s.set_all_hidden(ev.id, &[hidden], true).unwrap();
    let excluded = add("day/excluded.jpg", 1_700_003_600_000, None);
    s.set_photos_excluded(ev.id, &[excluded], true, 2).unwrap();
    let mut q = HighlightSearch {
        limit: 1,
        search: "DAY/".into(),
        camera_from: Some(1_700_000_000),
        camera_until: Some(1_700_000_060),
        file_from: Some(1_700_003_600),
        file_until: Some(1_700_003_660),
        ..Default::default()
    };
    let first = s.search_highlights(ev.id, &q, true).unwrap();
    assert_eq!(first.total, 2);
    assert_eq!(first.items[0].id, a);
    assert!(first.items[0].taken_exif);
    q.offset = 1;
    let second = s.search_highlights(ev.id, &q, true).unwrap();
    assert_eq!(second.items[0].id, b);
    assert_eq!(second.items[0].taken_at, Some(1_700_003_600));
    assert!(!second.items[0].taken_exif);
    q.offset = 0;
    q.selected = Some(vec![b, hidden, excluded]);
    assert_eq!(s.search_highlights(ev.id, &q, true).unwrap().total, 1);
    q.search = "a.jpg".into();
    assert_eq!(s.search_highlights(ev.id, &q, true).unwrap().total, 0);
}

fn photo_signals(dhash: u64) -> pf_core::types::PhotoSignals {
    pf_core::types::PhotoSignals {
        taken_at: 1_700_000_000,
        taken_exif: true,
        dhash,
        graded: true,
    }
}

#[test]
fn signals_are_stored_with_the_photo() {
    use pf_core::types::{FaceExtras, FaceSignals};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    let s = Store::open(&path).unwrap();
    let ev = s.create_event(new_event("sig", 1)).unwrap();
    let signals = FaceSignals {
        landmarks: [[1.0, 2.0], [3.0, 4.0], [5.0, 6.0], [7.0, 8.0], [9.0, 10.0]],
        norm: 21.5,
        rel_size: 1.0,
        blur: 88.0,
        roll: 0.1,
        yaw: 0.2,
        pitch: 0.5,
        extras: FaceExtras {
            eye_ratio: Some(0.25),
            quality: None,
            smile: Some(0.75),
        },
    };
    let (id, faces) = s
        .insert_photo(
            NewPhoto {
                analysis: Some(photo_signals(0xdead_beef)),
                ..new_photo(ev.id, "a.jpg")
            },
            &[NewFace {
                signals: Some(signals),
                ..face(0.0)
            }],
        )
        .unwrap();
    assert_eq!(s.event_counts(ev.id).unwrap().unanalysed, 0);

    let conn = raw(&path);
    let (ver, taken_at, exif, graded): (i64, i64, bool, bool) = conn
        .query_row(
            "SELECT analysis_ver, taken_at, taken_exif, graded FROM photos WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(ver, i64::from(pf_core::config::ANALYSIS_VERSION));
    assert_eq!((taken_at, exif, graded), (1_700_000_000, true, true));
    let lm: Vec<u8> = conn
        .query_row("SELECT lm FROM faces WHERE id = ?1", [faces[0]], |r| {
            r.get(0)
        })
        .unwrap();
    let (norm, blur, pitch): (f64, f64, f64) = conn
        .query_row(
            "SELECT emb_norm, blur, pitch FROM faces WHERE id = ?1",
            [faces[0]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    let (eye, quality, smile): (Option<f64>, Option<f64>, Option<f64>) = conn
        .query_row(
            "SELECT eye_ratio, quality, smile FROM faces WHERE id = ?1",
            [faces[0]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(lm.len(), 40);
    assert_eq!(f32::from_le_bytes(lm[36..40].try_into().unwrap()), 10.0);
    assert_eq!((norm, blur, pitch), (21.5, 88.0, 0.5));
    assert_eq!((eye, quality, smile), (Some(0.25), None, Some(0.75)));
}

#[test]
fn dhash_keeps_all_64_bits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    let s = Store::open(&path).unwrap();
    let ev = s.create_event(new_event("hash", 1)).unwrap();
    let conn = raw(&path);
    for (i, hash) in [u64::MAX, 1 << 63].into_iter().enumerate() {
        let (id, _) = s
            .insert_photo(
                NewPhoto {
                    analysis: Some(photo_signals(hash)),
                    ..new_photo(ev.id, &format!("{i}.jpg"))
                },
                &[],
            )
            .unwrap();
        let stored: i64 = conn
            .query_row("SELECT dhash FROM photos WHERE id = ?1", [id], |r| r.get(0))
            .unwrap();
        assert_eq!(stored as u64, hash);
    }
}

#[test]
fn burst_and_hidden_filters_select_by_column() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    let s = Store::open(&path).unwrap();
    let ev = s.create_event(new_event("burst", 1)).unwrap();
    let a = add_photo(&s, ev.id, "a.jpg", 0);
    let b = add_photo(&s, ev.id, "b.jpg", 0);
    add_photo(&s, ev.id, "c.jpg", 0);
    raw(&path)
        .execute_batch(&format!(
            "UPDATE photos SET burst_id = {a} WHERE id IN ({a}, {b});
             UPDATE photos SET auto_hidden = 1 WHERE id = {b};"
        ))
        .unwrap();
    let ids = |f| -> Vec<PhotoId> {
        s.list_photos_filtered(ev.id, f, None, 0, 10)
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect()
    };
    assert_eq!(ids(PhotoFilter::InBurst), vec![a, b]);
    assert_eq!(ids(PhotoFilter::Hidden), vec![b]);
    assert_eq!(
        s.count_photos_filtered(ev.id, PhotoFilter::InBurst, None)
            .unwrap(),
        2
    );
    let row = s.get_photo(ev.id, b).unwrap().unwrap();
    assert_eq!((row.burst_id, row.auto_hidden), (Some(a), true));
}

// ---------------------------------------------------------------- people (migration 010)

#[test]
fn migration_010_keeps_existing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pf.db");
    {
        let conn = raw(&path);
        for sql in [
            include_str!("../migrations/001_init.sql"),
            include_str!("../migrations/002_autoincrement_ids.sql"),
            include_str!("../migrations/003_photo_exclusions.sql"),
            include_str!("../migrations/004_heic.sql"),
            include_str!("../migrations/005_event_theme.sql"),
            include_str!("../migrations/006_derivative_rev.sql"),
            include_str!("../migrations/007_event_settings.sql"),
            include_str!("../migrations/008_analysis.sql"),
            include_str!("../migrations/009_uploads.sql"),
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 9).unwrap();
        conn.execute_batch(
            "INSERT INTO events (id, slug, name, photo_dir, password_hash, created_at)
                 VALUES (1, 'old', 'Old', 'C:/o', 'h', 1);
             INSERT INTO photos (id, event_id, rel_path, file_size, mtime_ms, width, height,
                                 face_count, indexed_at)
                 VALUES (5, 1, 'a.jpg', 1, 1, 10, 10, 1, 1);
             INSERT INTO faces (id, photo_id, event_id, x, y, w, h, det_score, embedding)
                 VALUES (8, 5, 1, 0, 0, 1, 1, 0.9, x'00');
             INSERT INTO guests (id, event_id, name, token_hash, password_version, created_at,
                                 last_seen)
                 VALUES (3, 1, 'Asha', x'01', 1, 1, 1);",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    let conn = raw(&path);
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 17);
    for (table, n) in [("events", 1), ("photos", 1), ("faces", 1), ("guests", 1)] {
        assert_eq!(count(&conn, table), n, "{table}");
    }
    let person: Option<i64> = conn
        .query_row("SELECT person_id FROM faces WHERE id = 8", [], |r| r.get(0))
        .unwrap();
    assert_eq!(person, None);
    for table in [
        "persons",
        "person_pins",
        "person_distinct",
        "merge_suggestions",
        "families",
        "family_members",
        "share_links",
        "guest_not_me",
        "photo_unhide",
    ] {
        assert_eq!(count(&conn, table), 0, "{table}");
    }
    let guest = s.get_guest(3).unwrap().unwrap();
    assert_eq!((guest.name.as_str(), guest.link_id), ("Asha", None));
    let ev = s.get_event(1).unwrap().unwrap();
    assert_eq!((ev.slug.as_str(), ev.people_rev), ("old", 0));
    assert_eq!(s.get_photo(1, 5).unwrap().unwrap().face_count, 1);
}

#[test]
fn a_guest_remembers_the_link_it_came_in_through() {
    let s = store();
    let ev = s.create_event(new_event("link", 1)).unwrap();
    let plain = s.create_guest(new_guest(ev.id, "Asha", 1, 10)).unwrap();
    assert_eq!(plain.link_id, None);
    // The link id is not checked against `share_links`: a link that is gone grants nothing,
    // and the guest row keeps the number only for counting visits.
    let linked = s
        .create_guest(NewGuest {
            link_id: Some(42),
            ..new_guest(ev.id, "Ravi", 2, 11)
        })
        .unwrap();
    assert_eq!(linked.link_id, Some(42));
    assert_eq!(s.get_guest(linked.id).unwrap().unwrap().link_id, Some(42));
    assert_eq!(
        s.find_guest_by_token(&[2; 32]).unwrap().unwrap().link_id,
        Some(42)
    );
    let listed = s.list_guests(Some(ev.id)).unwrap();
    assert!(listed.iter().any(|g| g.guest.link_id == Some(42)));
    assert_eq!(ev.people_rev, 0);
}

#[test]
fn changing_cleanup_bumps_the_list_revision() {
    use pf_core::api::{CleanupMode, EventFeaturesPatch, Strictness};
    let s = store();
    let ev = s.create_event(new_event("rev", 1)).unwrap();
    let patch = |f: EventFeaturesPatch| {
        s.update_event(
            ev.id,
            EventUpdate {
                features: Some(f),
                ..Default::default()
            },
        )
        .unwrap();
        s.exclusion_rev(ev.id).unwrap()
    };
    assert_eq!(s.exclusion_rev(ev.id).unwrap(), 0);
    let rev = patch(EventFeaturesPatch {
        cleanup: Some(CleanupMode::CollapseHide),
        ..Default::default()
    });
    assert_eq!(rev, 1, "cleanup changed");
    let rev = patch(EventFeaturesPatch {
        cleanup_strictness: Some(Strictness::Loose),
        ..Default::default()
    });
    assert_eq!(rev, 2, "cleanup strictness changed");
    let rev = patch(EventFeaturesPatch {
        cleanup: Some(CleanupMode::CollapseHide),
        cleanup_strictness: Some(Strictness::Loose),
        ..Default::default()
    });
    assert_eq!(rev, 2, "the same values again");
    let rev = patch(EventFeaturesPatch {
        cleanup: Some(CleanupMode::Off),
        cleanup_strictness: Some(Strictness::Strict),
        ..Default::default()
    });
    assert_eq!(rev, 3, "both at once count once");
    let rev = patch(EventFeaturesPatch {
        uploads_enabled: Some(true),
        people_strictness: Some(Strictness::Loose),
        ..Default::default()
    });
    assert_eq!(rev, 3, "other features");
    s.update_event(
        ev.id,
        EventUpdate {
            name: Some("Renamed".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(s.exclusion_rev(ev.id).unwrap(), 3, "not a feature");
}

#[test]
fn reset_admin_password_leaves_the_schema_alone() {
    const KEY: &str = "admin_password_hash";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photofinder.db");
    assert!(Store::reset_admin_password(&path, KEY, "h").is_err());
    assert!(!path.exists());

    // An older Keepsake's database: written, not migrated.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(include_str!("../migrations/001_init.sql"))
        .unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    Store::reset_admin_password(&path, KEY, "old schema").unwrap();
    let version = |c: &rusqlite::Connection| -> i64 {
        c.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(version(&conn), 1);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.get_setting(KEY).unwrap().as_deref(), Some("old schema"));

    // The server's own connection sees the change at once.
    let session = [1u8; 32];
    s.create_admin_session(&session, 100, 1000).unwrap();
    Store::reset_admin_password(&path, KEY, "current").unwrap();
    assert_eq!(s.get_setting(KEY).unwrap().as_deref(), Some("current"));
    assert!(!s.admin_session_valid(&session, 150).unwrap());

    // A newer Keepsake may store passwords differently.
    conn.pragma_update(None, "user_version", 1000).unwrap();
    let error = Store::reset_admin_password(&path, KEY, "h").unwrap_err();
    assert!(error.to_string().contains("newer"), "{error}");
    assert_eq!(s.get_setting(KEY).unwrap().as_deref(), Some("current"));
}
