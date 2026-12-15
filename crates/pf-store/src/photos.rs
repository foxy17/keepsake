//! Photos, faces and per-file index errors.

use std::collections::{BTreeMap, HashSet};

use pf_core::Result;
use pf_core::api::PhotoFilter;
use pf_core::config::ANALYSIS_VERSION;
use pf_core::types::{EventId, FaceId, PhotoId};
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::{
    DbResultExt, ExclusionChange, FaceRow, FolderCount, IndexErrorRow, NewFace, NewPhoto,
    PhotoFile, PhotoRow, Store, bad_column,
};

/// True for a row of `photos` that the owner chose not to share.
const IS_EXCLUDED: &str = "EXISTS (SELECT 1 FROM photo_exclusions x \
     WHERE x.event_id = photos.event_id AND x.rel_path = photos.rel_path)";

pub(crate) const ALL_HIDDEN: &str = "EXISTS (SELECT 1 FROM photo_all_hidden x \
     WHERE x.event_id = photos.event_id AND x.rel_path = photos.rel_path)";

/// The `photos` columns read by [`photo_from_row`].
pub(crate) const PHOTO_COLS: &str = "id, event_id, rel_path, file_size, width, height, face_count, \
     converted, burst_id, auto_hidden, EXISTS (SELECT 1 FROM photo_exclusions x \
     WHERE x.event_id = photos.event_id AND x.rel_path = photos.rel_path), \
     EXISTS (SELECT 1 FROM photo_all_hidden x WHERE x.event_id = photos.event_id AND x.rel_path = photos.rel_path)";

/// Condition on `rel_path`: it lies under the folder bound to `?2`, at any depth. A prefix
/// comparison, never `LIKE`, so `%` and `_` in a folder name are literal and `fam` does not
/// match `family/`.
const UNDER_FOLDER: &str = "substr(rel_path, 1, length(?2) + 1) = ?2 || '/'";

/// Condition on a row of `photos` for the filter.
fn filter_sql(filter: PhotoFilter) -> String {
    match filter {
        PhotoFilter::All => "1".into(),
        PhotoFilter::Shared => format!("NOT {IS_EXCLUDED}"),
        PhotoFilter::Excluded => IS_EXCLUDED.into(),
        PhotoFilter::AllHidden => ALL_HIDDEN.into(),
        PhotoFilter::InBurst => "burst_id IS NOT NULL".into(),
        PhotoFilter::Hidden => "auto_hidden = 1".into(),
    }
}

pub(crate) fn photo_from_row(r: &Row<'_>) -> rusqlite::Result<PhotoRow> {
    Ok(PhotoRow {
        id: r.get(0)?,
        event_id: r.get(1)?,
        rel_path: r.get(2)?,
        file_size: r.get::<_, i64>(3)? as u64,
        width: r.get(4)?,
        height: r.get(5)?,
        face_count: r.get(6)?,
        converted: r.get(7)?,
        burst_id: r.get(8)?,
        auto_hidden: r.get(9)?,
        excluded: r.get(10)?,
        all_hidden: r.get(11)?,
    })
}

/// Ends an exclusion change: clears the event's cover if it is now an excluded photo, bumps
/// `exclusion_rev` when anything changed, and commits.
fn finish_exclusion(tx: Transaction<'_>, event: EventId, changed: u32) -> Result<ExclusionChange> {
    let cleared = tx
        .execute(
            &format!(
                "UPDATE events SET cover_photo_id = NULL
                 WHERE id = ?1 AND cover_photo_id IN
                     (SELECT id FROM photos WHERE event_id = ?1 AND ({IS_EXCLUDED} OR {ALL_HIDDEN}))"
            ),
            [event],
        )
        .db()?;
    if changed > 0 {
        tx.execute(
            "UPDATE events SET exclusion_rev = exclusion_rev + 1 WHERE id = ?1",
            [event],
        )
        .db()?;
    }
    tx.commit().db()?;
    Ok(ExclusionChange {
        changed,
        cover_cleared: cleared > 0,
    })
}

/// Embeddings (and landmarks) are stored as raw little-endian `f32` bytes.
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
                "SELECT id, rel_path, file_size, mtime_ms, converted FROM photos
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
                    converted: r.get(4)?,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// Inserts a photo and its faces in one transaction and clears any recorded index error for
    /// the same path. An existing photo at the same `(event, rel_path)` is replaced (its faces go
    /// with it), so re-indexing a changed file needs no separate delete. The replacement gets a
    /// new id; an event cover that pointed at the old id is moved to the new one.
    ///
    /// The analysis signals are written with it: a photo with `analysis` gets
    /// `analysis_ver = ANALYSIS_VERSION`, one without stays "not analysed", and a face without
    /// `signals` has NULL signal columns. `dhash` is stored as `i64`, bit for bit.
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
        let a = p.analysis.as_ref();
        tx.execute(
            "INSERT INTO photos
                 (event_id, rel_path, file_size, mtime_ms, width, height, face_count, indexed_at,
                  converted, taken_at, taken_exif, dhash, analysis_ver, graded)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                p.event_id,
                p.rel_path,
                p.file_size as i64,
                p.mtime_ms,
                p.width,
                p.height,
                faces.len() as i64,
                p.indexed_at,
                p.converted,
                a.map(|a| a.taken_at),
                a.is_some_and(|a| a.taken_exif),
                a.map(|a| a.dhash as i64),
                if a.is_some() { ANALYSIS_VERSION } else { 0 },
                a.is_some_and(|a| a.graded)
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
                    "INSERT INTO faces (photo_id, event_id, x, y, w, h, det_score, embedding,
                         lm, emb_norm, rel_size, blur, roll, yaw, pitch, eye_ratio, quality, smile)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                         ?16, ?17, ?18)",
                )
                .db()?;
            for f in faces {
                let s = f.signals.as_ref();
                let num = |v: Option<f32>| v.map(f64::from);
                stmt.execute(params![
                    photo_id,
                    p.event_id,
                    f64::from(f.bbox.x),
                    f64::from(f.bbox.y),
                    f64::from(f.bbox.w),
                    f64::from(f.bbox.h),
                    f64::from(f.det_score),
                    encode_embedding(&f.embedding),
                    s.map(|s| encode_embedding(s.landmarks.as_flattened())),
                    num(s.map(|s| s.norm)),
                    num(s.map(|s| s.rel_size)),
                    num(s.map(|s| s.blur)),
                    num(s.map(|s| s.roll)),
                    num(s.map(|s| s.yaw)),
                    num(s.map(|s| s.pitch)),
                    num(s.and_then(|s| s.extras.eye_ratio)),
                    num(s.and_then(|s| s.extras.quality)),
                    num(s.and_then(|s| s.extras.smile))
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

    /// Like [`Store::get_photo`], but an excluded photo is `None`, as if it did not exist.
    pub fn get_shared_photo(&self, event: EventId, id: PhotoId) -> Result<Option<PhotoRow>> {
        self.conn()
            .query_row(
                &format!(
                    "SELECT {PHOTO_COLS} FROM photos
                     WHERE event_id = ?1 AND id = ?2 AND NOT {IS_EXCLUDED}"
                ),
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
        self.list_photos_filtered(event, PhotoFilter::All, None, offset, limit)
    }

    /// One page of the event's shared photos, ordered by `rel_path`; `limit` as in
    /// [`Store::list_photos`].
    pub fn list_shared_photos(
        &self,
        event: EventId,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<PhotoRow>> {
        self.list_photos_filtered(event, PhotoFilter::Shared, None, offset, limit)
    }

    /// One page of the event's photos that pass `filter` and lie under `folder` at any depth
    /// (`None`: anywhere), ordered by `rel_path`; `limit` as in [`Store::list_photos`].
    pub fn list_photos_filtered(
        &self,
        event: EventId,
        filter: PhotoFilter,
        folder: Option<&str>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<PhotoRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {PHOTO_COLS} FROM photos
                 WHERE event_id = ?1 AND {} AND (?2 IS NULL OR {UNDER_FOLDER})
                 ORDER BY rel_path LIMIT ?3 OFFSET ?4",
                filter_sql(filter)
            ))
            .db()?;
        let rows = stmt
            .query_map(params![event, folder, limit, offset], photo_from_row)
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// How many of the event's photos pass `filter` and lie under `folder` (`None`: anywhere).
    pub fn count_photos_filtered(
        &self,
        event: EventId,
        filter: PhotoFilter,
        folder: Option<&str>,
    ) -> Result<u32> {
        self.conn()
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM photos
                     WHERE event_id = ?1 AND {} AND (?2 IS NULL OR {UNDER_FOLDER})",
                    filter_sql(filter)
                ),
                params![event, folder],
                |r| r.get(0),
            )
            .db()
    }

    /// How many of the event's photos are shared.
    pub fn count_shared_photos(&self, event: EventId) -> Result<u32> {
        self.count_photos_filtered(event, PhotoFilter::Shared, None)
    }

    /// All photo ids of the event, ordered by `rel_path` (same order as `list_photos`).
    pub fn list_photo_ids(&self, event: EventId) -> Result<Vec<PhotoId>> {
        self.photo_ids(event, PhotoFilter::All)
    }

    /// The event's shared photo ids, ordered by `rel_path` (same order as `list_shared_photos`).
    pub fn list_shared_photo_ids(&self, event: EventId) -> Result<Vec<PhotoId>> {
        self.photo_ids(event, PhotoFilter::Shared)
    }

    /// Ids of the event's indexed photos that are excluded.
    pub fn list_excluded_photo_ids(&self, event: EventId) -> Result<HashSet<PhotoId>> {
        Ok(self
            .photo_ids(event, PhotoFilter::Excluded)?
            .into_iter()
            .collect())
    }

    fn photo_ids(&self, event: EventId, filter: PhotoFilter) -> Result<Vec<PhotoId>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT id FROM photos WHERE event_id = ?1 AND {} ORDER BY rel_path",
                filter_sql(filter)
            ))
            .db()?;
        let rows = stmt.query_map([event], |r| r.get(0)).db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// Photos in the order of `ids`; ids that are unknown or belong to another event are dropped.
    pub fn get_photos_by_ids(&self, event: EventId, ids: &[PhotoId]) -> Result<Vec<PhotoRow>> {
        self.photos_by_ids(event, ids, PhotoFilter::All, None, |_| false)
    }

    /// Like [`Store::get_photos_by_ids`], but excluded photos are dropped too.
    pub fn get_shared_photos_by_ids(
        &self,
        event: EventId,
        ids: &[PhotoId],
    ) -> Result<Vec<PhotoRow>> {
        self.photos_by_ids(event, ids, PhotoFilter::Shared, None, |_| false)
    }

    pub fn shared_folder_photos(
        &self,
        event: EventId,
        folder: i64,
        ids: &[PhotoId],
        matches: impl Fn(PhotoId) -> bool,
    ) -> Result<Vec<PhotoRow>> {
        self.photos_by_ids(event, ids, PhotoFilter::Shared, Some(folder), matches)
    }

    fn photos_by_ids(
        &self,
        event: EventId,
        ids: &[PhotoId],
        filter: PhotoFilter,
        folder: Option<i64>,
        matches: impl Fn(PhotoId) -> bool,
    ) -> Result<Vec<PhotoRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT {PHOTO_COLS} FROM photos WHERE event_id = ?1 AND id = ?2 AND
                 (?3 IS NULL OR (EXISTS (SELECT 1 FROM share_folders WHERE id=?3 AND event_id=?1)
                  AND (?4 OR EXISTS (SELECT 1 FROM share_folder_photos WHERE folder_id=?3 AND photo_id=photos.id)
                    OR (highlighted=1 AND NOT {ALL_HIDDEN} AND EXISTS (SELECT 1 FROM events WHERE id=?1 AND highlights_enabled))))) AND {}",
                filter_sql(filter)
            ))
            .db()?;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            if let Some(row) = stmt
                .query_row(params![event, id, folder, matches(id)], photo_from_row)
                .optional()
                .db()?
            {
                out.push(row);
            }
        }
        Ok(out)
    }

    /// Every folder that holds at least one of the event's photos at any depth, ascending by
    /// path, with recursive counts. Photos in the root folder add no entry.
    pub fn list_photo_folders(&self, event: EventId) -> Result<Vec<FolderCount>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT rel_path, {IS_EXCLUDED} FROM photos WHERE event_id = ?1"
            ))
            .db()?;
        let rows = stmt
            .query_map([event], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
            })
            .db()?;
        let mut folders: BTreeMap<String, (u32, u32)> = BTreeMap::new();
        for row in rows {
            let (rel_path, excluded) = row.db()?;
            for (end, _) in rel_path.match_indices('/') {
                let (photos, excl) = folders.entry(rel_path[..end].to_string()).or_default();
                *photos += 1;
                *excl += u32::from(excluded);
            }
        }
        Ok(folders
            .into_iter()
            .map(|(path, (photos, excluded))| FolderCount {
                path,
                photos,
                excluded,
            })
            .collect())
    }

    /// Excludes (`excluded = true`) or re-shares the given photos of `event` in one transaction.
    /// Ids that are not photos of `event` are ignored. Excluding the cover clears it. `changed`
    /// counts exclusion rows actually added or removed; when it is non-zero the event's
    /// `exclusion_rev` goes up by one.
    pub fn set_photos_excluded(
        &self,
        event: EventId,
        ids: &[PhotoId],
        excluded: bool,
        now: i64,
    ) -> Result<ExclusionChange> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let mut changed = 0;
        {
            let mut add = tx
                .prepare(
                    "INSERT OR IGNORE INTO photo_exclusions (event_id, rel_path, excluded_at)
                     SELECT event_id, rel_path, ?3 FROM photos WHERE event_id = ?1 AND id = ?2",
                )
                .db()?;
            let mut remove = tx
                .prepare(
                    "DELETE FROM photo_exclusions WHERE event_id = ?1 AND rel_path =
                         (SELECT rel_path FROM photos WHERE event_id = ?1 AND id = ?2)",
                )
                .db()?;
            for &id in ids {
                let n = if excluded {
                    add.execute(params![event, id, now])
                } else {
                    remove.execute(params![event, id])
                };
                changed += n.db()? as u32;
            }
        }
        finish_exclusion(tx, event, changed)
    }

    /// Hide from browsing without removing selfie or link access.
    pub fn set_all_hidden(
        &self,
        event: EventId,
        ids: &[PhotoId],
        hidden: bool,
    ) -> Result<ExclusionChange> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let mut changed = 0;
        {
            let mut stmt = tx
                .prepare(if hidden {
                    "INSERT OR IGNORE INTO photo_all_hidden (event_id, rel_path)
                 SELECT event_id, rel_path FROM photos WHERE event_id = ?1 AND id = ?2"
                } else {
                    "DELETE FROM photo_all_hidden WHERE event_id = ?1 AND rel_path =
                    (SELECT rel_path FROM photos WHERE event_id = ?1 AND id = ?2)"
                })
                .db()?;
            for &id in ids {
                changed += stmt.execute([event, id]).db()? as u32;
            }
        }
        finish_exclusion(tx, event, changed)
    }

    /// Excludes every photo currently under `folder` (at any depth), or re-shares everything
    /// under it, including exclusion rows of photos that are not indexed right now. A one-time
    /// action, not a rule: photos added to the folder later are shared. `folder` is a
    /// forward-slash path without leading or trailing `/`. Otherwise as
    /// [`Store::set_photos_excluded`].
    pub fn set_folder_excluded(
        &self,
        event: EventId,
        folder: &str,
        excluded: bool,
        now: i64,
    ) -> Result<ExclusionChange> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let changed = if excluded {
            tx.execute(
                &format!(
                    "INSERT OR IGNORE INTO photo_exclusions (event_id, rel_path, excluded_at)
                     SELECT event_id, rel_path, ?3 FROM photos
                     WHERE event_id = ?1 AND {UNDER_FOLDER}"
                ),
                params![event, folder, now],
            )
        } else {
            tx.execute(
                &format!("DELETE FROM photo_exclusions WHERE event_id = ?1 AND {UNDER_FOLDER}"),
                params![event, folder],
            )
        }
        .db()? as u32;
        finish_exclusion(tx, event, changed)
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
