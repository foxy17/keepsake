//! Photos, faces and per-file index errors.

use pf_core::Result;
use pf_core::types::{EventId, FaceId, PhotoId};
use rusqlite::{OptionalExtension, Row, params};

use crate::{
    DbResultExt, FaceRow, IndexErrorRow, NewFace, NewPhoto, PhotoFile, PhotoRow, Store, bad_column,
};

const PHOTO_COLS: &str = "id, event_id, rel_path, file_size, width, height, face_count";

fn photo_from_row(r: &Row<'_>) -> rusqlite::Result<PhotoRow> {
    Ok(PhotoRow {
        id: r.get(0)?,
        event_id: r.get(1)?,
        rel_path: r.get(2)?,
        file_size: r.get::<_, i64>(3)? as u64,
        width: r.get(4)?,
        height: r.get(5)?,
        face_count: r.get(6)?,
    })
}

/// Embeddings are stored as raw little-endian `f32` bytes.
fn encode_embedding(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn decode_embedding(col: usize, b: &[u8]) -> rusqlite::Result<Vec<f32>> {
    let (chunks, rest) = b.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(bad_column(
            col,
            format!("embedding blob length {} is not a multiple of 4", b.len()),
        ));
    }
    Ok(chunks.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

impl Store {
    /// Every indexed file of the event, for change detection by the scanner.
    pub fn list_photo_files(&self, event: EventId) -> Result<Vec<PhotoFile>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT id, rel_path, file_size, mtime_ms FROM photos
                 WHERE event_id = ?1 ORDER BY rel_path",
            )
            .db()?;
        let rows = stmt
            .query_map([event], |r| {
                Ok(PhotoFile {
                    id: r.get(0)?,
                    rel_path: r.get(1)?,
                    file_size: r.get::<_, i64>(2)? as u64,
                    mtime_ms: r.get(3)?,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// Inserts a photo and its faces in one transaction and clears any recorded index error for
    /// the same path. An existing photo at the same `(event, rel_path)` is replaced (its faces go
    /// with it), so re-indexing a changed file needs no separate delete. The replacement gets a
    /// new id; an event cover that pointed at the old id is moved to the new one.
    pub fn insert_photo(&self, p: NewPhoto, faces: &[NewFace]) -> Result<(PhotoId, Vec<FaceId>)> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let replaced: Option<PhotoId> = tx
            .query_row(
                "SELECT id FROM photos WHERE event_id = ?1 AND rel_path = ?2",
                params![p.event_id, p.rel_path],
                |r| r.get(0),
            )
            .optional()
            .db()?;
        if let Some(old) = replaced {
            tx.execute("DELETE FROM photos WHERE id = ?1", [old]).db()?;
        }
        tx.execute(
            "INSERT INTO photos
                 (event_id, rel_path, file_size, mtime_ms, width, height, face_count, indexed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                p.event_id,
                p.rel_path,
                p.file_size as i64,
                p.mtime_ms,
                p.width,
                p.height,
                faces.len() as i64,
                p.indexed_at
            ],
        )
        .db()?;
        let photo_id = tx.last_insert_rowid();
        if let Some(old) = replaced {
            tx.execute(
                "UPDATE events SET cover_photo_id = ?1 WHERE cover_photo_id = ?2",
                [photo_id, old],
            )
            .db()?;
        }
        let mut face_ids = Vec::with_capacity(faces.len());
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO faces (photo_id, event_id, x, y, w, h, det_score, embedding)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .db()?;
            for f in faces {
                stmt.execute(params![
                    photo_id,
                    p.event_id,
                    f64::from(f.bbox.x),
                    f64::from(f.bbox.y),
                    f64::from(f.bbox.w),
                    f64::from(f.bbox.h),
                    f64::from(f.det_score),
                    encode_embedding(&f.embedding)
                ])
                .db()?;
                face_ids.push(tx.last_insert_rowid());
            }
        }
        tx.execute(
            "DELETE FROM index_errors WHERE event_id = ?1 AND rel_path = ?2",
            params![p.event_id, p.rel_path],
        )
        .db()?;
        tx.commit().db()?;
        Ok((photo_id, face_ids))
    }

    /// Deletes photos (faces cascade). An event whose cover was deleted loses its cover.
    pub fn delete_photos(&self, ids: &[PhotoId]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        {
            let mut del = tx.prepare("DELETE FROM photos WHERE id = ?1").db()?;
            let mut uncover = tx
                .prepare("UPDATE events SET cover_photo_id = NULL WHERE cover_photo_id = ?1")
                .db()?;
            for id in ids {
                del.execute([id]).db()?;
                uncover.execute([id]).db()?;
            }
        }
        tx.commit().db()
    }

    /// A photo of this event; photos of other events are `None`.
    pub fn get_photo(&self, event: EventId, id: PhotoId) -> Result<Option<PhotoRow>> {
        self.conn()
            .query_row(
                &format!("SELECT {PHOTO_COLS} FROM photos WHERE event_id = ?1 AND id = ?2"),
                [event, id],
                photo_from_row,
            )
            .optional()
            .db()
    }

    /// One page of the event's photos, ordered by `rel_path`.
    ///
    /// `limit` is a plain SQL `LIMIT`: `0` returns no rows. (Unlike `query_log`, where `0` means
    /// "no limit".) Callers clamp a requested limit to `1..=PAGE_MAX` before calling.
    pub fn list_photos(&self, event: EventId, offset: u32, limit: u32) -> Result<Vec<PhotoRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {PHOTO_COLS} FROM photos WHERE event_id = ?1
                 ORDER BY rel_path LIMIT ?2 OFFSET ?3"
            ))
            .db()?;
        let rows = stmt
            .query_map(params![event, limit, offset], photo_from_row)
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// All photo ids of the event, ordered by `rel_path` (same order as `list_photos`).
    pub fn list_photo_ids(&self, event: EventId) -> Result<Vec<PhotoId>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT id FROM photos WHERE event_id = ?1 ORDER BY rel_path")
            .db()?;
        let rows = stmt.query_map([event], |r| r.get(0)).db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// Photos in the order of `ids`; ids that are unknown or belong to another event are dropped.
    pub fn get_photos_by_ids(&self, event: EventId, ids: &[PhotoId]) -> Result<Vec<PhotoRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT {PHOTO_COLS} FROM photos WHERE event_id = ?1 AND id = ?2"
            ))
            .db()?;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            if let Some(row) = stmt
                .query_row([event, id], photo_from_row)
                .optional()
                .db()?
            {
                out.push(row);
            }
        }
        Ok(out)
    }

    /// Every face embedding of the event, for building the in-memory search index.
    pub fn load_faces(&self, event: EventId) -> Result<Vec<FaceRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT id, photo_id, embedding FROM faces WHERE event_id = ?1 ORDER BY id")
            .db()?;
        let rows = stmt
            .query_map([event], |r| {
                Ok(FaceRow {
                    face_id: r.get(0)?,
                    photo_id: r.get(1)?,
                    embedding: decode_embedding(
                        2,
                        r.get_ref(2)?.as_blob().map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                2,
                                rusqlite::types::Type::Blob,
                                Box::new(e),
                            )
                        })?,
                    )?,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// Records (or replaces) the error for `(event, rel_path)`.
    pub fn record_index_error(&self, event: EventId, e: IndexErrorRow) -> Result<()> {
        self.conn()
            .execute(
                "INSERT INTO index_errors (event_id, rel_path, file_size, mtime_ms, message, ts)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(event_id, rel_path) DO UPDATE SET
                     file_size = excluded.file_size, mtime_ms = excluded.mtime_ms,
                     message = excluded.message, ts = excluded.ts",
                params![
                    event,
                    e.rel_path,
                    e.file_size as i64,
                    e.mtime_ms,
                    e.message,
                    e.ts
                ],
            )
            .db()?;
        Ok(())
    }

    /// Deletes the event's recorded errors for these paths (e.g. files that are gone or have
    /// changed and will be retried). Unknown paths are ignored.
    pub fn delete_index_errors(&self, event: EventId, rel_paths: &[String]) -> Result<()> {
        if rel_paths.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        {
            let mut del = tx
                .prepare("DELETE FROM index_errors WHERE event_id = ?1 AND rel_path = ?2")
                .db()?;
            for rel in rel_paths {
                del.execute(params![event, rel]).db()?;
            }
        }
        tx.commit().db()
    }

    /// The event's index errors, ordered by `rel_path`.
    pub fn list_index_errors(&self, event: EventId) -> Result<Vec<IndexErrorRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT rel_path, file_size, mtime_ms, message, ts FROM index_errors
                 WHERE event_id = ?1 ORDER BY rel_path",
            )
            .db()?;
        let rows = stmt
            .query_map([event], |r| {
                Ok(IndexErrorRow {
                    rel_path: r.get(0)?,
                    file_size: r.get::<_, i64>(1)? as u64,
                    mtime_ms: r.get(2)?,
                    message: r.get(3)?,
                    ts: r.get(4)?,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }
}
