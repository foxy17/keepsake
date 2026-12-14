//! Guest uploads: the `uploads` table and the owner's queue.
//!
//! A row is `pending` from the moment its file is saved until the owner decides; then it is
//! `approved` (with the stored `rel_path` of the approved file) or `rejected`, once. A guest's
//! cap counts their pending and approved uploads, never the rejected ones.

use pf_core::api::UploadStatus;
use pf_core::types::{EventId, GuestId};
use pf_core::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{DbResultExt, Store, bad_column};

/// One upload as received, before it has an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewUpload {
    pub event_id: EventId,
    pub guest_id: GuestId,
    pub guest_name: String,
    /// The sanitised name the guest's file had (`pf_server::uploads::safe_name`).
    pub file_name: String,
    /// `jpg` or `png`, from the file's content.
    pub ext: String,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadRow {
    pub id: i64,
    pub event_id: EventId,
    pub guest_id: GuestId,
    pub guest_name: String,
    pub file_name: String,
    pub ext: String,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub created_at: i64,
    pub status: UploadStatus,
    /// Set on approval: `UPLOAD_PREFIX` + the file's path below the approved folder.
    pub rel_path: Option<String>,
    pub decided_at: Option<i64>,
}

const UPLOAD_COLS: &str = "id, event_id, guest_id, guest_name, file_name, ext, file_size, width, \
     height, created_at, status, rel_path, decided_at";

fn status_str(s: UploadStatus) -> &'static str {
    match s {
        UploadStatus::Pending => "pending",
        UploadStatus::Approved => "approved",
        UploadStatus::Rejected => "rejected",
    }
}

fn parse_status(s: &str) -> Option<UploadStatus> {
    Some(match s {
        "pending" => UploadStatus::Pending,
        "approved" => UploadStatus::Approved,
        "rejected" => UploadStatus::Rejected,
        _ => return None,
    })
}

fn upload_from_row(r: &Row<'_>) -> rusqlite::Result<UploadRow> {
    let status: String = r.get(10)?;
    let status =
        parse_status(&status).ok_or_else(|| bad_column(10, format!("upload status {status:?}")))?;
    let file_size: i64 = r.get(6)?;
    Ok(UploadRow {
        id: r.get(0)?,
        event_id: r.get(1)?,
        guest_id: r.get(2)?,
        guest_name: r.get(3)?,
        file_name: r.get(4)?,
        ext: r.get(5)?,
        file_size: u64::try_from(file_size).unwrap_or(0),
        width: r.get(7)?,
        height: r.get(8)?,
        created_at: r.get(9)?,
        status,
        rel_path: r.get(11)?,
        decided_at: r.get(12)?,
    })
}

fn get_upload(conn: &Connection, event: EventId, id: i64) -> Result<Option<UploadRow>> {
    conn.query_row(
        &format!("SELECT {UPLOAD_COLS} FROM uploads WHERE id = ?1 AND event_id = ?2"),
        params![id, event],
        upload_from_row,
    )
    .optional()
    .db()
}

impl Store {
    /// Adds a pending upload and returns its row.
    pub fn insert_upload(&self, u: NewUpload) -> Result<UploadRow> {
        self.insert_upload_request(u, None, |_| Ok(()))
    }

    pub fn upload_request(
        &self,
        event: EventId,
        guest: GuestId,
        key: &str,
    ) -> Result<Option<(i64, [u8; 32])>> {
        self.conn()
            .query_row(
                "SELECT id, content_hash FROM uploads
            WHERE event_id=?1 AND guest_id=?2 AND request_id=?3",
                params![event, guest, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .db()
    }

    pub fn insert_upload_request(
        &self,
        u: NewUpload,
        request: Option<(String, [u8; 32])>,
        publish: impl FnOnce(&UploadRow) -> std::io::Result<()>,
    ) -> Result<UploadRow> {
        let (key, digest) = request.unzip();
        let mut db = self.conn();
        let conn = db.transaction().db()?;
        let size = i64::try_from(u.file_size).map_err(|_| Error::Invalid("too_large".into()))?;
        conn.execute(
            "INSERT INTO uploads (event_id, guest_id, guest_name, file_name, ext, file_size,
                                  width, height, created_at, request_id, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                u.event_id,
                u.guest_id,
                u.guest_name,
                u.file_name,
                u.ext,
                size,
                u.width,
                u.height,
                u.created_at,
                key,
                digest
            ],
        )
        .db()?;
        let row =
            get_upload(&conn, u.event_id, conn.last_insert_rowid())?.ok_or(Error::NotFound)?;
        // A retry must never see a receipt before both files are in place.
        publish(&row)?;
        conn.commit().db()?;
        Ok(row)
    }

    /// Removes the row whatever its status (an upload whose file could not be saved).
    pub fn delete_upload(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM uploads WHERE id = ?1", [id])
            .db()?;
        Ok(())
    }

    /// Upload `id` of `event`; `None` for an unknown id or another event's.
    pub fn get_upload(&self, event: EventId, id: i64) -> Result<Option<UploadRow>> {
        get_upload(&self.conn(), event, id)
    }

    /// The event's uploads with `status`, oldest first.
    pub fn list_uploads(
        &self,
        event: EventId,
        status: UploadStatus,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<UploadRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {UPLOAD_COLS} FROM uploads WHERE event_id = ?1 AND status = ?2
                 ORDER BY id LIMIT ?3 OFFSET ?4"
            ))
            .db()?;
        let rows = stmt
            .query_map(
                params![event, status_str(status), limit, offset],
                upload_from_row,
            )
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    pub fn count_uploads(&self, event: EventId, status: UploadStatus) -> Result<u32> {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM uploads WHERE event_id = ?1 AND status = ?2",
                params![event, status_str(status)],
                |r| r.get(0),
            )
            .db()
    }

    pub fn guest_receipts(
        &self,
        event: EventId,
        guest: GuestId,
        browsing: bool,
        hide_weak: bool,
    ) -> Result<Vec<pf_core::api::GuestUpload>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT u.id, u.file_name, u.status, u.request_id,
             ?3 AND u.status='approved' AND photos.id IS NOT NULL AND {} AND NOT {}
             AND (NOT ?4 OR NOT photos.auto_hidden OR EXISTS (
                SELECT 1 FROM photo_unhide h WHERE h.event_id=u.event_id AND h.rel_path=u.rel_path
             ))
             FROM uploads u LEFT JOIN photos ON photos.event_id=u.event_id AND photos.rel_path=u.rel_path
             WHERE u.event_id=?1 AND u.guest_id=?2 ORDER BY u.id DESC LIMIT ?5",
             crate::cleanup::SHARED,crate::photos::ALL_HIDDEN
        )).db()?;
        stmt.query_map(
            params![
                event,
                guest,
                browsing,
                hide_weak,
                pf_core::config::UPLOAD_MAX_COUNT_LIMIT
            ],
            |r| {
                let status: String = r.get(2)?;
                Ok(pf_core::api::GuestUpload {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    status: parse_status(&status).ok_or_else(|| bad_column(2, status))?,
                    request_id: r.get(3)?,
                    visible: r.get(4)?,
                })
            },
        )
        .db()?
        .collect::<rusqlite::Result<_>>()
        .db()
    }

    /// The guest's pending and approved uploads.
    pub fn count_guest_uploads(&self, guest: GuestId) -> Result<u32> {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM uploads
                 WHERE guest_id = ?1 AND status IN ('pending', 'approved')",
                [guest],
                |r| r.get(0),
            )
            .db()
    }

    /// Pending to approved (with its `rel_path`) or rejected. `false` when it was not pending.
    pub fn decide_upload(
        &self,
        event: EventId,
        id: i64,
        approved_rel_path: Option<&str>,
        now: i64,
    ) -> Result<bool> {
        let status = if approved_rel_path.is_some() {
            UploadStatus::Approved
        } else {
            UploadStatus::Rejected
        };
        let changed = self
            .conn()
            .execute(
                "UPDATE uploads SET status = ?3, rel_path = ?4, decided_at = ?5
                 WHERE id = ?1 AND event_id = ?2 AND status = 'pending'",
                params![id, event, status_str(status), approved_rel_path, now],
            )
            .db()?;
        Ok(changed == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_strings_match_serde_names() {
        for s in [
            UploadStatus::Pending,
            UploadStatus::Approved,
            UploadStatus::Rejected,
        ] {
            assert_eq!(serde_json::to_value(s).unwrap(), status_str(s));
            assert_eq!(parse_status(status_str(s)), Some(s));
        }
    }
}
