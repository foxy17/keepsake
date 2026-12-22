//! Guests (one row per entered session).

use pf_core::types::{EventId, GuestId};
use pf_core::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Contact, DbResultExt, GuestRow, GuestSummary, NewGuest, Store};

const GUEST_COLS: &str = "id, event_id, name, phone, password_version, ip, country, user_agent, \
     created_at, last_seen, revoked_at, link_id, email";

fn guest_from_row(r: &Row<'_>) -> rusqlite::Result<GuestRow> {
    Ok(GuestRow {
        id: r.get(0)?,
        event_id: r.get(1)?,
        name: r.get(2)?,
        contact: Contact {
            phone: r.get(3)?,
            email: r.get(12)?,
        },
        password_version: r.get(4)?,
        ip: r.get(5)?,
        country: r.get(6)?,
        user_agent: r.get(7)?,
        created_at: r.get(8)?,
        last_seen: r.get(9)?,
        revoked_at: r.get(10)?,
        link_id: r.get(11)?,
    })
}

fn get_guest(conn: &Connection, id: GuestId) -> Result<Option<GuestRow>> {
    conn.query_row(
        &format!("SELECT {GUEST_COLS} FROM guests WHERE id = ?1"),
        [id],
        guest_from_row,
    )
    .optional()
    .db()
}

impl Store {
    /// Creates a guest; `created_at` and `last_seen` are both `g.now`.
    pub fn create_guest(&self, g: NewGuest) -> Result<GuestRow> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO guests (event_id, name, phone, email, token_hash, password_version, ip,
                                 country, user_agent, created_at, last_seen, link_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11)",
            params![
                g.event_id,
                g.name,
                g.contact.phone,
                g.contact.email,
                &g.token_hash[..],
                g.password_version,
                g.ip,
                g.country,
                g.user_agent,
                g.now,
                g.link_id
            ],
        )
        .db()?;
        get_guest(&conn, conn.last_insert_rowid())?.ok_or(Error::NotFound)
    }

    /// The guest holding this session token, revoked or not; callers check `revoked_at` and
    /// `password_version`.
    pub fn find_guest_by_token(&self, token_hash: &[u8; 32]) -> Result<Option<GuestRow>> {
        self.conn()
            .query_row(
                &format!("SELECT {GUEST_COLS} FROM guests WHERE token_hash = ?1"),
                [&token_hash[..]],
                guest_from_row,
            )
            .optional()
            .db()
    }

    pub fn get_guest(&self, id: GuestId) -> Result<Option<GuestRow>> {
        get_guest(&self.conn(), id)
    }

    /// Makes `link` the person or family link the guest came in through, replacing any other.
    /// The caller checks that the link is live and the guest's event's. `NotFound` for an
    /// unknown guest.
    pub fn set_guest_link(&self, guest: GuestId, link: i64) -> Result<GuestRow> {
        let conn = self.conn();
        conn.execute(
            "UPDATE guests SET link_id = ?2 WHERE id = ?1",
            params![guest, link],
        )
        .db()?;
        get_guest(&conn, guest)?.ok_or(Error::NotFound)
    }

    pub fn touch_guest(&self, id: GuestId, now: i64) -> Result<()> {
        self.conn()
            .execute(
                "UPDATE guests SET last_seen = ?2 WHERE id = ?1",
                params![id, now],
            )
            .db()?;
        Ok(())
    }

    /// Marks the guest revoked; the first revocation time is kept.
    pub fn revoke_guest(&self, id: GuestId, now: i64) -> Result<()> {
        self.conn()
            .execute(
                "UPDATE guests SET revoked_at = COALESCE(revoked_at, ?2) WHERE id = ?1",
                params![id, now],
            )
            .db()?;
        Ok(())
    }

    /// Guests of one event (or all events) with access-log counts, most recently seen first.
    pub fn list_guests(&self, event: Option<EventId>) -> Result<Vec<GuestSummary>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT g.id, g.event_id, g.name, g.phone, g.password_version, g.ip, g.country,
                        g.user_agent, g.created_at, g.last_seen, g.revoked_at, g.link_id, g.email,
                        COALESCE(c.searches, 0), COALESCE(c.views, 0), COALESCE(c.downloads, 0)
                 FROM guests g
                 LEFT JOIN (
                     SELECT guest_id,
                            SUM(kind = 'search') AS searches,
                            SUM(kind = 'view') AS views,
                            SUM(kind IN ('download', 'zip')) AS downloads
                     FROM access_log
                     WHERE guest_id IS NOT NULL AND (?1 IS NULL OR event_id = ?1)
                     GROUP BY guest_id
                 ) c ON c.guest_id = g.id
                 WHERE ?1 IS NULL OR g.event_id = ?1
                 ORDER BY g.last_seen DESC, g.id DESC",
            )
            .db()?;
        let rows = stmt
            .query_map([event], |r| {
                Ok(GuestSummary {
                    guest: guest_from_row(r)?,
                    searches: r.get(13)?,
                    views: r.get(14)?,
                    downloads: r.get(15)?,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }
}
