//! SQLite schema and typed queries for photofinder.
//!
//! [`Store`] is a cheap `Clone` handle around one connection behind a mutex. Every method is
//! synchronous; async callers wrap calls in `tokio::task::spawn_blocking`.

mod events;
mod guests;
mod log;
mod photos;
mod rows;
mod settings;

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Mutex, MutexGuard};
use pf_core::api::{DownloadMode, EventStatus, LogKind};
use pf_core::{Error, Result};
use rusqlite::Connection;

pub use rows::*;

/// Schema migrations; entry `i` moves `PRAGMA user_version` from `i` to `i + 1`.
const MIGRATIONS: &[&str] = &[include_str!("../migrations/001_init.sql")];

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
        conn.pragma_update(None, "foreign_keys", "ON").db()?;
        migrate(&mut conn)?;
        Ok(Store {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock()
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .db()?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0)).db()?;
    let current = usize::try_from(version).unwrap_or(0);
    if current > MIGRATIONS.len() {
        return Err(Error::Db(format!(
            "database schema version {current} is newer than this build ({})",
            MIGRATIONS.len()
        )));
    }
    for sql in &MIGRATIONS[current..] {
        tx.execute_batch(sql).db()?;
    }
    if current < MIGRATIONS.len() {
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

pub(crate) fn log_kind_str(k: LogKind) -> &'static str {
    match k {
        LogKind::Enter => "enter",
        LogKind::EnterFailed => "enter_failed",
        LogKind::Search => "search",
        LogKind::View => "view",
        LogKind::Download => "download",
        LogKind::Zip => "zip",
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
        ] {
            assert_eq!(serde_json::to_value(k).unwrap(), log_kind_str(k));
            assert_eq!(parse_log_kind(log_kind_str(k)), Some(k));
        }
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
}
