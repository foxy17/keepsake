//! Create a Docker-ready database without changing the PC library.

use std::path::Path;

use pf_core::{Error, Result};
use rusqlite::{Connection, OpenFlags};

use crate::{DbResultExt, EventRow, Store};

impl Store {
    /// Snapshot into a fresh private staging folder. Return the original source paths alongside
    /// the copy, whose event paths now refer to the Docker photo mount.
    pub fn vps_snapshot(source: &Path, target: &Path) -> Result<(Store, Vec<EventRow>)> {
        let source = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY).db()?;
        let path = target
            .to_str()
            .ok_or_else(|| Error::Invalid("Use a UTF-8 destination path".into()))?;
        // SQLite includes committed WAL pages and leaves the source schema untouched.
        source.execute("VACUUM INTO ?1", [path]).db()?;
        let snapshot = Store::init(Connection::open(target).db()?)?;
        let events = snapshot.list_events()?;
        // Repack after deleting private rows so their contents cannot survive in free pages.
        snapshot
            .conn()
            .execute_batch(
                "PRAGMA journal_mode = DELETE;
             BEGIN;
             DELETE FROM settings;
             DELETE FROM admin_sessions;
             DELETE FROM access_log;
             DELETE FROM guests;
             DELETE FROM uploads;
             DELETE FROM index_errors;
             UPDATE events SET photo_dir = '/photos/' || id;
             COMMIT;
             VACUUM;",
            )
            .db()?;
        Ok((snapshot, events))
    }
}
