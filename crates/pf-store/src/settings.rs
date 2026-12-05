//! Global key/value settings and admin sessions.

use pf_core::Result;
use rusqlite::{OptionalExtension, params};

use crate::{DbResultExt, Store};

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
        self.conn()
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .db()?;
        Ok(())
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
        let found = self
            .conn()
            .query_row(
                "SELECT 1 FROM admin_sessions WHERE token_hash = ?1 AND expires_at > ?2",
                params![&token_hash[..], now],
                |_| Ok(()),
            )
            .optional()
            .db()?;
        Ok(found.is_some())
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

    /// Deletes every admin session except `keep` (all of them when `keep` is `None`).
    pub fn delete_admin_sessions_except(&self, keep: Option<&[u8; 32]>) -> Result<()> {
        let conn = self.conn();
        match keep {
            Some(k) => conn.execute(
                "DELETE FROM admin_sessions WHERE token_hash <> ?1",
                [&k[..]],
            ),
            None => conn.execute("DELETE FROM admin_sessions", []),
        }
        .db()?;
        Ok(())
    }
}
