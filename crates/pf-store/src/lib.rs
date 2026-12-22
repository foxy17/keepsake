//! SQLite schema and typed queries for photofinder.
//!
//! [`Store`] is a cheap `Clone` handle around one connection behind a mutex. Every method is
//! synchronous; async callers wrap calls in `tokio::task::spawn_blocking`.

mod analysis;
mod cleanup;
mod events;
mod guests;
mod log;
mod people;
mod photos;
mod rows;
mod settings;
mod share_folders;
mod text;
mod transfer;
mod uploads;

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Mutex, MutexGuard};
use pf_core::api::{CleanupMode, DownloadMode, EventStatus, FieldRule, LogKind, Strictness};
use pf_core::{Error, Result};
use rusqlite::Connection;

// `cleanup` and `people` are filled by later tasks; their re-exports are already in place.
#[allow(unused_imports)]
pub use analysis::*;
#[allow(unused_imports)]
pub use cleanup::*;
#[allow(unused_imports)]
pub use people::*;
pub use rows::*;
#[allow(unused_imports)]
pub use uploads::*;

/// Schema migrations; entry `i` moves `PRAGMA user_version` from `i` to `i + 1`. They run with
/// `foreign_keys` off, so a migration may rebuild a table without cascading deletes.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_init.sql"),
    include_str!("../migrations/002_autoincrement_ids.sql"),
    include_str!("../migrations/003_photo_exclusions.sql"),
    include_str!("../migrations/004_heic.sql"),
    include_str!("../migrations/005_event_theme.sql"),
    include_str!("../migrations/006_derivative_rev.sql"),
    include_str!("../migrations/007_event_settings.sql"),
    include_str!("../migrations/008_analysis.sql"),
    include_str!("../migrations/009_uploads.sql"),
    include_str!("../migrations/010_people.sql"),
    include_str!("../migrations/011_all_hidden.sql"),
    include_str!("../migrations/012_highlights.sql"),
    include_str!("../migrations/013_share_folders.sql"),
    include_str!("../migrations/014_upload_retries.sql"),
    include_str!("../migrations/015_preserve_highlight_privacy.sql"),
    include_str!("../migrations/016_family_selfie_access.sql"),
    include_str!("../migrations/017_entry_fields.sql"),
];

/// Run when a database made before migration 2 is upgraded. Ids freed before the upgrade were
/// not recorded anywhere, so start each sequence well past the highest id still present: a
/// browser that cached `/e/<slug>/api/photos/<id>/thumb` from a deleted test event must never
/// see that URL again.
const SEED_SEQUENCES_AFTER_V1: &str = "
    DELETE FROM sqlite_sequence WHERE name IN ('events', 'photos', 'guests');
    INSERT INTO sqlite_sequence (name, seq) VALUES
        ('events', (SELECT COALESCE(MAX(id), 0) FROM events) + 1000),
        ('photos', (SELECT COALESCE(MAX(id), 0) FROM photos) + 1000000),
        ('guests', (SELECT COALESCE(MAX(id), 0) FROM guests) + 100000);";

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Handle to the photofinder database.
#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    /// Opens (creating if needed) the database file: WAL, `foreign_keys=ON`, 5 s busy timeout,
    /// then applies pending migrations.
    pub fn open(path: &Path) -> Result<Store> {
        let conn = Connection::open(path).db()?;
        conn.busy_timeout(BUSY_TIMEOUT).db()?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
            .db()?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(Error::Db(format!(
                "could not enable WAL (journal_mode = {mode})"
            )));
        }
        conn.pragma_update(None, "synchronous", "NORMAL").db()?;
        Self::init(conn)
    }

    /// A private in-memory database (tests and tools).
    pub fn open_in_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory().db()?)
    }

    fn init(mut conn: Connection) -> Result<Store> {
        // Off while migrating (it cannot change inside a transaction), on for normal use.
        conn.pragma_update(None, "foreign_keys", "OFF").db()?;
        migrate(&mut conn)?;
        conn.pragma_update(None, "foreign_keys", "ON").db()?;
        text::register(&conn).db()?;
        Ok(Store {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock()
    }
}

/// How many [`MIGRATIONS`] the database has had. An error when it has more than this build knows.
pub(crate) fn schema_version(conn: &Connection) -> Result<usize> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .db()?;
    let current = usize::try_from(version).unwrap_or(0);
    if current > MIGRATIONS.len() {
        return Err(Error::Db(format!(
            "database schema version {current} is newer than this build ({})",
            MIGRATIONS.len()
        )));
    }
    Ok(current)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .db()?;
    let current = schema_version(&tx)?;
    for sql in &MIGRATIONS[current..] {
        tx.execute_batch(sql).db()?;
    }
    if current == 1 {
        tx.execute_batch(SEED_SEQUENCES_AFTER_V1).db()?;
    }
    if current < MIGRATIONS.len() {
        // The rebuilds ran without foreign keys: refuse to commit a dangling reference.
        let broken: i64 = tx
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .db()?;
        if broken > 0 {
            return Err(Error::Db(format!(
                "migration left {broken} broken foreign key reference(s)"
            )));
        }
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)
            .db()?;
    }
    tx.commit().db()
}

/// Maps `rusqlite` errors into `pf_core::Error::Db`.
pub(crate) trait DbResultExt<T> {
    fn db(self) -> Result<T>;
}

impl<T> DbResultExt<T> for rusqlite::Result<T> {
    fn db(self) -> Result<T> {
        self.map_err(|e| Error::Db(e.to_string()))
    }
}

/// A conversion failure inside a row mapper, reported as a `rusqlite` error.
pub(crate) fn bad_column(col: usize, msg: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, msg.into())
}

pub(crate) fn status_str(s: EventStatus) -> &'static str {
    match s {
        EventStatus::Open => "open",
        EventStatus::Locked => "locked",
        EventStatus::Closed => "closed",
    }
}

pub(crate) fn parse_status(s: &str) -> Option<EventStatus> {
    Some(match s {
        "open" => EventStatus::Open,
        "locked" => EventStatus::Locked,
        "closed" => EventStatus::Closed,
        _ => return None,
    })
}

pub(crate) fn download_mode_str(m: DownloadMode) -> &'static str {
    match m {
        DownloadMode::Originals => "originals",
        DownloadMode::Previews => "previews",
        DownloadMode::None => "none",
    }
}

pub(crate) fn parse_download_mode(s: &str) -> Option<DownloadMode> {
    Some(match s {
        "originals" => DownloadMode::Originals,
        "previews" => DownloadMode::Previews,
        "none" => DownloadMode::None,
        _ => return None,
    })
}

pub(crate) fn field_rule_str(r: FieldRule) -> &'static str {
    match r {
        FieldRule::Hidden => "hidden",
        FieldRule::Optional => "optional",
        FieldRule::Required => "required",
    }
}

pub(crate) fn parse_field_rule(s: &str) -> Option<FieldRule> {
    Some(match s {
        "hidden" => FieldRule::Hidden,
        "optional" => FieldRule::Optional,
        "required" => FieldRule::Required,
        _ => return None,
    })
}

pub(crate) fn log_kind_str(k: LogKind) -> &'static str {
    match k {
        LogKind::Enter => "enter",
        LogKind::EnterFailed => "enter_failed",
        LogKind::Search => "search",
        LogKind::View => "view",
        LogKind::Download => "download",
        LogKind::Zip => "zip",
        LogKind::Upload => "upload",
    }
}

pub(crate) fn parse_log_kind(s: &str) -> Option<LogKind> {
    Some(match s {
        "enter" => LogKind::Enter,
        "enter_failed" => LogKind::EnterFailed,
        "search" => LogKind::Search,
        "view" => LogKind::View,
        "download" => LogKind::Download,
        "zip" => LogKind::Zip,
        "upload" => LogKind::Upload,
        _ => return None,
    })
}

pub(crate) fn strictness_str(s: Strictness) -> &'static str {
    match s {
        Strictness::Strict => "strict",
        Strictness::Normal => "normal",
        Strictness::Loose => "loose",
    }
}

pub(crate) fn parse_strictness(s: &str) -> Option<Strictness> {
    Some(match s {
        "strict" => Strictness::Strict,
        "normal" => Strictness::Normal,
        "loose" => Strictness::Loose,
        _ => return None,
    })
}

pub(crate) fn cleanup_str(m: CleanupMode) -> &'static str {
    match m {
        CleanupMode::Off => "off",
        CleanupMode::Collapse => "collapse",
        CleanupMode::CollapseHide => "collapse_hide",
    }
}

pub(crate) fn parse_cleanup(s: &str) -> Option<CleanupMode> {
    Some(match s {
        "off" => CleanupMode::Off,
        "collapse" => CleanupMode::Collapse,
        "collapse_hide" => CleanupMode::CollapseHide,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_strings_match_serde_names() {
        for s in [EventStatus::Open, EventStatus::Locked, EventStatus::Closed] {
            assert_eq!(serde_json::to_value(s).unwrap(), status_str(s));
            assert_eq!(parse_status(status_str(s)), Some(s));
        }
        for m in [
            DownloadMode::Originals,
            DownloadMode::Previews,
            DownloadMode::None,
        ] {
            assert_eq!(serde_json::to_value(m).unwrap(), download_mode_str(m));
            assert_eq!(parse_download_mode(download_mode_str(m)), Some(m));
        }
        for k in [
            LogKind::Enter,
            LogKind::EnterFailed,
            LogKind::Search,
            LogKind::View,
            LogKind::Download,
            LogKind::Zip,
            LogKind::Upload,
        ] {
            assert_eq!(serde_json::to_value(k).unwrap(), log_kind_str(k));
            assert_eq!(parse_log_kind(log_kind_str(k)), Some(k));
        }
        for s in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
            assert_eq!(serde_json::to_value(s).unwrap(), strictness_str(s));
            assert_eq!(parse_strictness(strictness_str(s)), Some(s));
        }
        for m in [
            CleanupMode::Off,
            CleanupMode::Collapse,
            CleanupMode::CollapseHide,
        ] {
            assert_eq!(serde_json::to_value(m).unwrap(), cleanup_str(m));
            assert_eq!(parse_cleanup(cleanup_str(m)), Some(m));
        }
    }

    #[test]
    fn upgrade_preserves_private_picks_until_the_host_republishes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upgrade.db");
        {
            let conn = Connection::open(&path).unwrap();
            for migration in &MIGRATIONS[..13] {
                conn.execute_batch(migration).unwrap();
            }
            conn.execute_batch("INSERT INTO events (id,slug,name,photo_dir,password_hash,created_at,allow_all_photos,highlights_enabled)
                VALUES (1,'private','Private','album','pw',1,0,1),(2,'public','Public','other','pw',1,1,1);
                INSERT INTO photos (id,event_id,rel_path,file_size,mtime_ms,width,height,face_count,indexed_at,highlighted)
                VALUES (10,1,'private.jpg',10,1,10,10,0,1,1),(20,2,'public.jpg',10,1,10,10,0,1,1);
                PRAGMA user_version=13;").unwrap();
        }
        for _ in 0..2 {
            let store = Store::open(&path).unwrap();
            let picks = store.highlights(1).unwrap();
            assert!(!picks.enabled);
            assert_eq!(picks.ids, [10]);
            assert!(!store.has_highlights(1).unwrap());
            assert!(store.highlighted_photos(1).unwrap().is_empty());
            assert!(!store.is_shared_highlight(1, 10).unwrap());
            assert!(store.is_shared_highlight(2, 20).unwrap());
        }
        {
            let store = Store::open(&path).unwrap();
            let mut picks = store.highlights(1).unwrap();
            picks.enabled = true;
            assert!(store.save_highlights(1, &picks).unwrap());
        }
        let store = Store::open(&path).unwrap();
        assert!(store.is_shared_highlight(1, 10).unwrap());
        assert!(!store.get_event(1).unwrap().unwrap().allow_all_photos);
    }

    #[test]
    fn migrations_are_versioned() {
        let s = Store::open_in_memory().unwrap();
        let v: i64 = s
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, MIGRATIONS.len() as i64);
        let fk: i64 = s
            .conn()
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    /// A data folder from before migration 2: its rows survive (no cascade fires while the
    /// tables are rebuilt), and ids freed before the upgrade are not handed out again.
    #[test]
    fn upgrade_keeps_rows_and_does_not_reuse_freed_ids() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(
            "INSERT INTO events (id, slug, name, photo_dir, password_hash, created_at)
                 VALUES (1, 'keep', 'Keep', 'C:/k', 'h', 1), (2, 'test', 'Test', 'C:/t', 'h', 2);
             INSERT INTO photos (id, event_id, rel_path, file_size, mtime_ms, width, height,
                                 face_count, indexed_at)
                 VALUES (1, 1, 'a.jpg', 1, 1, 10, 10, 1, 1), (2, 2, 'b.jpg', 1, 1, 10, 10, 0, 1),
                        (3, 2, 'c.jpg', 1, 1, 10, 10, 0, 1);
             INSERT INTO faces (photo_id, event_id, x, y, w, h, det_score, embedding)
                 VALUES (1, 1, 0, 0, 1, 1, 0.9, x'00');
             INSERT INTO guests (id, event_id, name, token_hash, password_version, created_at,
                                 last_seen)
                 VALUES (1, 1, 'Asha', x'01', 1, 1, 1), (2, 2, 'Test', x'02', 1, 1, 1);
             INSERT INTO access_log (ts, event_id, kind) VALUES (1, 1, 'enter');
             UPDATE events SET cover_photo_id = 1 WHERE id = 1;
             DELETE FROM events WHERE id = 2;",
        )
        .unwrap();
        assert_eq!(count(&conn, "photos"), 1);

        let s = Store::init(conn).unwrap();
        assert_eq!(
            s.get_event(1).unwrap().unwrap().theme,
            pf_core::api::Theme::Ledger
        );
        let conn = s.conn();
        let v: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, MIGRATIONS.len() as i64);
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1, "foreign keys are back on");
        for (table, n) in [
            ("events", 1),
            ("photos", 1),
            ("faces", 1),
            ("guests", 1),
            ("access_log", 1),
        ] {
            assert_eq!(count(&conn, table), n, "{table}");
        }
        let cover: Option<i64> = conn
            .query_row("SELECT cover_photo_id FROM events WHERE id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cover, Some(1));

        conn.execute(
            "INSERT INTO events (slug, name, photo_dir, password_hash, created_at)
             VALUES ('test', 'Test', 'C:/t', 'h', 3)",
            [],
        )
        .unwrap();
        let event = conn.last_insert_rowid();
        assert!(event > 2, "event id {event} was used before the upgrade");
        conn.execute(
            "INSERT INTO photos (event_id, rel_path, file_size, mtime_ms, width, height,
                                 face_count, indexed_at)
             VALUES (?1, 'b.jpg', 1, 1, 10, 10, 0, 1)",
            [event],
        )
        .unwrap();
        let photo = conn.last_insert_rowid();
        assert!(photo > 3, "photo id {photo} was used before the upgrade");
        conn.execute(
            "INSERT INTO guests (event_id, name, token_hash, password_version, created_at,
                                 last_seen)
             VALUES (?1, 'Test', x'03', 1, 1, 1)",
            [event],
        )
        .unwrap();
        let guest = conn.last_insert_rowid();
        assert!(guest > 2, "guest id {guest} was used before the upgrade");

        // Cascades still work after the rebuild.
        conn.execute("DELETE FROM events WHERE id = 1", []).unwrap();
        assert_eq!(count(&conn, "faces"), 0);
        assert_eq!(count(&conn, "access_log"), 0);
    }

    /// Migration 17: the old contact box becomes two fields, and folder visitors who were never
    /// asked for a name lose their session but not their history.
    #[test]
    fn v16_database_gains_entry_fields() {
        use pf_core::api::{EntryFields, FieldRule};
        let conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..16] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 16).unwrap();
        conn.execute_batch(
            "INSERT INTO events (id, slug, name, photo_dir, password_hash, require_contact, created_at)
                 VALUES (1, 'asks', 'Asks', 'C:/a', 'h', 1, 1), (2, 'open', 'Open', 'C:/o', 'h', 0, 1);
             INSERT INTO guests (id, event_id, name, contact, token_hash, password_version,
                                 created_at, last_seen)
                 VALUES (1, 1, 'Asha', 'a@b.in', zeroblob(32), 1, 1, 1),
                        (2, 1, 'Ravi', '98765 43210', x'02', 1, 1, 1),
                        (3, 1, 'Folder: Friends', NULL, x'03', 1, 1, 1),
                        (4, 1, 'Folder: my nickname', NULL, x'04', 1, 1, 1);
             INSERT INTO access_log (ts, event_id, guest_id, kind, detail)
                 VALUES (1, 1, 3, 'enter', '{\"folder_id\":9}'), (1, 1, 4, 'enter', '{}');",
        )
        .unwrap();
        let s = Store::init(conn).unwrap();
        let fields = |id| s.get_event(id).unwrap().unwrap().entry_fields;
        let asks = |phone| EntryFields {
            phone,
            email: FieldRule::Optional,
        };
        assert_eq!(fields(1), asks(FieldRule::Required));
        assert_eq!(fields(2), asks(FieldRule::Optional));
        let contact = |id| s.get_guest(id).unwrap().unwrap().contact;
        assert_eq!(contact(1).email.as_deref(), Some("a@b.in"));
        assert_eq!(contact(1).phone, None);
        assert_eq!(contact(2).phone.as_deref(), Some("98765 43210"));
        assert_eq!(contact(2).email, None);
        assert!(s.find_guest_by_token(&[0; 32]).unwrap().is_some());
        let token = |id: i64| -> Vec<u8> {
            s.conn()
                .query_row("SELECT token_hash FROM guests WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .unwrap()
        };
        assert_eq!(token(3).len(), 32, "the anonymous folder session ended");
        assert_eq!(token(4), [4], "a guest who typed such a name stays in");
        assert_eq!(count(&s.conn(), "access_log"), 2);
    }

    /// A data folder from before migration 3 gains the exclusion table; its rows and id
    /// sequences are untouched (the v1 reseed does not run again).
    #[test]
    fn v2_database_gains_exclusions() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch(MIGRATIONS[1]).unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
        conn.execute_batch(
            "INSERT INTO events (id, slug, name, photo_dir, password_hash, created_at)
                 VALUES (1, 'keep', 'Keep', 'C:/k', 'h', 1);
             INSERT INTO photos (id, event_id, rel_path, file_size, mtime_ms, width, height,
                                 face_count, indexed_at)
                 VALUES (7, 1, 'a.jpg', 1, 1, 10, 10, 0, 1);",
        )
        .unwrap();

        let s = Store::init(conn).unwrap();
        {
            let conn = s.conn();
            let v: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(v, MIGRATIONS.len() as i64);
            assert_eq!(count(&conn, "events"), 1);
            assert_eq!(count(&conn, "photos"), 1);
            assert_eq!(count(&conn, "photo_exclusions"), 0);
        }
        assert_eq!(s.exclusion_rev(1).unwrap(), 0);
        assert_eq!(s.get_photo(1, 7).unwrap().map(|p| p.excluded), Some(false));
        let (next, _) = s
            .insert_photo(
                NewPhoto {
                    event_id: 1,
                    rel_path: "b.jpg".into(),
                    file_size: 1,
                    mtime_ms: 1,
                    width: 10,
                    height: 10,
                    indexed_at: 1,
                    converted: false,
                    analysis: None,
                },
                &[],
            )
            .unwrap();
        assert_eq!(next, 8, "no sequence reseed on the v2 -> v3 path");
    }

    #[test]
    fn fresh_databases_start_ids_at_one() {
        let s = Store::open_in_memory().unwrap();
        let ev = s
            .create_event(NewEvent {
                slug: "a".into(),
                name: "A".into(),
                photo_dir: "C:/a".into(),
                password_hash: "h".into(),
                created_at: 1,
            })
            .unwrap();
        assert_eq!(ev.id, 1);
    }
}
