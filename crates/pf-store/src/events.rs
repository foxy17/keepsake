//! Events.

use pf_core::api::Theme;
use pf_core::config::DEFAULT_MATCH_THRESHOLD;
use pf_core::types::EventId;
use pf_core::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    DbResultExt, EventCounts, EventRow, EventUpdate, NewEvent, Store, bad_column,
    download_mode_str, parse_download_mode, parse_status, status_str,
};

const EVENT_COLS: &str = "id, slug, name, photo_dir, password_hash, password_version, cover_photo_id, \
     status, match_threshold, allow_all_photos, download_mode, require_contact, created_at, theme, \
     derivative_rev";

fn event_from_row(r: &Row<'_>) -> rusqlite::Result<EventRow> {
    let status: String = r.get(7)?;
    let download_mode: String = r.get(10)?;
    Ok(EventRow {
        id: r.get(0)?,
        slug: r.get(1)?,
        name: r.get(2)?,
        photo_dir: r.get(3)?,
        password_hash: r.get(4)?,
        password_version: r.get(5)?,
        cover_photo_id: r.get(6)?,
        status: parse_status(&status)
            .ok_or_else(|| bad_column(7, format!("unknown event status {status:?}")))?,
        match_threshold: r.get::<_, f64>(8)? as f32,
        allow_all_photos: r.get(9)?,
        download_mode: parse_download_mode(&download_mode)
            .ok_or_else(|| bad_column(10, format!("unknown download mode {download_mode:?}")))?,
        require_contact: r.get(11)?,
        created_at: r.get(12)?,
        theme: match r.get::<_, String>(13)?.as_str() {
            "ledger" => Theme::Ledger,
            "nocturne" => Theme::Nocturne,
            "limon" => Theme::Limon,
            "blush" => Theme::Blush,
            other => return Err(bad_column(13, format!("unknown event theme {other:?}"))),
        },
        derivative_rev: r.get(14)?,
    })
}

fn get_event(conn: &Connection, id: EventId) -> Result<Option<EventRow>> {
    conn.query_row(
        &format!("SELECT {EVENT_COLS} FROM events WHERE id = ?1"),
        [id],
        event_from_row,
    )
    .optional()
    .db()
}

impl Store {
    /// Creates an event with default settings. A duplicate slug is `Error::Invalid("slug_taken")`.
    pub fn create_event(&self, e: NewEvent) -> Result<EventRow> {
        let conn = self.conn();
        let inserted = conn.execute(
            "INSERT INTO events (slug, name, photo_dir, password_hash, match_threshold, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                e.slug,
                e.name,
                e.photo_dir,
                e.password_hash,
                f64::from(DEFAULT_MATCH_THRESHOLD),
                e.created_at
            ],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(f, _))
                if f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
            {
                return Err(Error::Invalid("slug_taken".into()));
            }
            Err(err) => return Err(Error::Db(err.to_string())),
        }
        let id = conn.last_insert_rowid();
        get_event(&conn, id)?.ok_or(Error::NotFound)
    }

    /// All events, newest first.
    pub fn list_events(&self) -> Result<Vec<EventRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {EVENT_COLS} FROM events ORDER BY created_at DESC, id DESC"
            ))
            .db()?;
        let rows = stmt.query_map([], event_from_row).db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    pub fn get_event(&self, id: EventId) -> Result<Option<EventRow>> {
        get_event(&self.conn(), id)
    }

    pub fn get_event_by_slug(&self, slug: &str) -> Result<Option<EventRow>> {
        self.conn()
            .query_row(
                &format!("SELECT {EVENT_COLS} FROM events WHERE slug = ?1"),
                [slug],
                event_from_row,
            )
            .optional()
            .db()
    }

    /// Applies the `Some` fields of `u`. A new password hash bumps `password_version`, which
    /// invalidates guest sessions created under the old password. Unknown id is `NotFound`.
    pub fn update_event(&self, id: EventId, u: EventUpdate) -> Result<EventRow> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let mut ev = get_event(&tx, id)?.ok_or(Error::NotFound)?;
        if let Some(Some(cover)) = u.cover_photo_id {
            let excluded: bool = tx
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM photos p JOIN photo_exclusions x
                         ON x.event_id = p.event_id AND x.rel_path = p.rel_path
                     WHERE p.id = ?1)",
                    [cover],
                    |r| r.get(0),
                )
                .db()?;
            if excluded {
                return Err(Error::Invalid("cover_excluded".into()));
            }
        }
        if let Some(v) = u.name {
            ev.name = v;
        }
        if let Some(v) = u.photo_dir {
            ev.photo_dir = v;
        }
        if let Some(v) = u.password_hash {
            ev.password_hash = v;
            ev.password_version += 1;
        }
        if let Some(v) = u.cover_photo_id {
            ev.cover_photo_id = v;
        }
        if let Some(v) = u.status {
            ev.status = v;
        }
        if let Some(v) = u.match_threshold {
            ev.match_threshold = v;
        }
        if let Some(v) = u.allow_all_photos {
            ev.allow_all_photos = v;
        }
        if let Some(v) = u.download_mode {
            ev.download_mode = v;
        }
        if let Some(v) = u.require_contact {
            ev.require_contact = v;
        }
        if let Some(theme) = u.theme {
            ev.theme = theme;
        }
        tx.execute(
            "UPDATE events SET name = ?2, photo_dir = ?3, password_hash = ?4, password_version = ?5,
                 cover_photo_id = ?6, status = ?7, match_threshold = ?8, allow_all_photos = ?9,
                 download_mode = ?10, require_contact = ?11, theme = ?12
             WHERE id = ?1",
            params![
                id,
                ev.name,
                ev.photo_dir,
                ev.password_hash,
                ev.password_version,
                ev.cover_photo_id,
                status_str(ev.status),
                f64::from(ev.match_threshold),
                ev.allow_all_photos,
                download_mode_str(ev.download_mode),
                ev.require_contact,
                match ev.theme {
                    Theme::Ledger => "ledger",
                    Theme::Nocturne => "nocturne",
                    Theme::Limon => "limon",
                    Theme::Blush => "blush",
                }
            ],
        )
        .db()?;
        tx.commit().db()?;
        Ok(ev)
    }

    /// Deletes the event and, by cascade, its photos, faces, index errors, guests and access log.
    /// Deleting an unknown id is a no-op.
    pub fn delete_event(&self, id: EventId) -> Result<()> {
        self.conn()
            .execute("DELETE FROM events WHERE id = ?1", [id])
            .db()?;
        Ok(())
    }

    /// `photos` counts every indexed photo; `excluded` those of them the owner chose not to
    /// share (exclusion rows of paths that are not indexed right now do not count).
    pub fn event_counts(&self, id: EventId) -> Result<EventCounts> {
        self.conn()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM photos WHERE event_id = ?1),
                        (SELECT COUNT(*) FROM faces WHERE event_id = ?1),
                        (SELECT COUNT(*) FROM guests WHERE event_id = ?1),
                        (SELECT COUNT(*) FROM photos p JOIN photo_exclusions x
                             ON x.event_id = p.event_id AND x.rel_path = p.rel_path
                         WHERE p.event_id = ?1)",
                [id],
                |r| {
                    Ok(EventCounts {
                        photos: r.get(0)?,
                        faces: r.get(1)?,
                        guests: r.get(2)?,
                        excluded: r.get(3)?,
                    })
                },
            )
            .db()
    }

    /// Adds one to the event's derivative revision and returns the new value.
    /// `Error::NotFound` for an unknown event.
    pub fn bump_derivative_rev(&self, id: EventId) -> Result<u32> {
        self.conn()
            .query_row(
                "UPDATE events SET derivative_rev = derivative_rev + 1 WHERE id = ?1
                 RETURNING derivative_rev",
                [id],
                |r| r.get(0),
            )
            .optional()
            .db()?
            .ok_or(Error::NotFound)
    }

    /// Goes up by one whenever the event's set of excluded photos changes; `0` for an unknown
    /// event. Guests' open pages poll it to drop photos the owner stopped sharing.
    pub fn exclusion_rev(&self, id: EventId) -> Result<i64> {
        let rev: Option<i64> = self
            .conn()
            .query_row(
                "SELECT exclusion_rev FROM events WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .db()?;
        Ok(rev.unwrap_or(0))
    }
}
