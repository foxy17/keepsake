//! Global key/value settings and admin sessions.

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use pf_core::{Error, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::{BUSY_TIMEOUT, DbResultExt, Store, schema_version};

const UPSERT: &str = "INSERT INTO settings (key, value) VALUES (?1, ?2)
                      ON CONFLICT(key) DO UPDATE SET value = excluded.value";
const VALID_SESSION: &str =
    "SELECT EXISTS(SELECT 1 FROM admin_sessions WHERE token_hash = ?1 AND expires_at > ?2)";

impl Store {
    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.conn()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .db()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(UPSERT, params![key, value]).db()?;
        Ok(())
    }

    /// Model preparation may outlive the session that requested it.
    pub fn save_admin_settings(
        &self,
        hash: &[u8; 32],
        now: i64,
        values: &[(&str, String)],
    ) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        if !tx
            .query_row(VALID_SESSION, params![&hash[..], now], |r| {
                r.get::<_, bool>(0)
            })
            .db()?
        {
            return Ok(false);
        }
        for (key, value) in values {
            tx.execute(UPSERT, params![key, value]).db()?;
        }
        tx.commit().db()?;
        Ok(true)
    }

    /// Stores a new admin session; also drops sessions that expired by `now`.
    pub fn create_admin_session(
        &self,
        token_hash: &[u8; 32],
        now: i64,
        expires_at: i64,
    ) -> Result<()> {
        let conn = self.conn();
        conn.execute("DELETE FROM admin_sessions WHERE expires_at <= ?1", [now])
            .db()?;
        conn.execute(
            "INSERT INTO admin_sessions (token_hash, created_at, expires_at) VALUES (?1, ?2, ?3)",
            params![&token_hash[..], now, expires_at],
        )
        .db()?;
        Ok(())
    }

    /// True while `now < expires_at`.
    pub fn admin_session_valid(&self, token_hash: &[u8; 32], now: i64) -> Result<bool> {
        self.conn()
            .query_row(VALID_SESSION, params![&token_hash[..], now], |r| r.get(0))
            .db()
    }

    pub fn delete_admin_session(&self, token_hash: &[u8; 32]) -> Result<()> {
        self.conn()
            .execute(
                "DELETE FROM admin_sessions WHERE token_hash = ?1",
                [&token_hash[..]],
            )
            .db()?;
        Ok(())
    }

    /// Commit the password and session revocation together. Recovery keeps no sessions.
    pub fn replace_admin_password(
        &self,
        key: &str,
        hash: &str,
        keep: Option<&[u8; 32]>,
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        tx.execute(UPSERT, params![key, hash]).db()?;
        tx.execute(
            "DELETE FROM admin_sessions WHERE token_hash IS NOT ?1",
            [keep.map(|k| &k[..])],
        )
        .db()?;
        tx.commit().db()?;
        Ok(())
    }

    /// [`Self::replace_admin_password`] ending every session, in a database that a server may
    /// have open. Never creates or migrates the file: that is the server's job, and the two
    /// tables written here have not changed since the first schema. A newer schema is refused.
    pub fn reset_admin_password(database: &Path, key: &str, hash: &str) -> Result<()> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(database, flags).db()?;
        conn.busy_timeout(BUSY_TIMEOUT).db()?;
        if schema_version(&conn)? == 0 {
            return Err(Error::Db("this is not a Keepsake database".into()));
        }
        let store = Store {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.replace_admin_password(key, hash, None)
    }
}
