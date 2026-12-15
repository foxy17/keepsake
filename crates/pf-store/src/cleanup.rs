//! Guest lists with their cleanup columns (bursts, best frames, hidden shots) and the owner's
//! un-hidden photos (`photo_unhide`, migration 010).
//!
//! A photo is hidden from guests when the regroup marked it `auto_hidden` and the owner has not
//! shown it again. Showing again is stored by path, so it survives re-analysis and re-indexing
//! (a changed file gets a new id at the same path). Neither changes which photos a guest may
//! open: these are list queries only.

use std::collections::HashSet;

use pf_core::Result;
use pf_core::api::{HighlightPage, HighlightPhoto, HighlightSearch, Highlights};
use pf_core::types::{EventId, PhotoId};
use rusqlite::{Row, params};

use crate::photos::{PHOTO_COLS, photo_from_row};
use crate::{DbResultExt, PhotoRow, Store};

/// One photo of a guest list with its cleanup columns.
#[derive(Clone, Debug, PartialEq)]
pub struct ListRow {
    pub photo: PhotoRow,
    /// The smallest photo id of this photo's burst; `None` when it is in none.
    pub burst_id: Option<PhotoId>,
    /// The burst's best frame.
    pub burst_best: bool,
    pub score: Option<f32>,
    /// `auto_hidden` and not shown again by the owner.
    pub hidden: bool,
}

/// [`PHOTO_COLS`] (columns 0..=11) followed by `burst_best`, `photo_score` and the hidden flag.
fn list_cols() -> String {
    format!(
        "{PHOTO_COLS}, burst_best, photo_score, auto_hidden AND NOT EXISTS (SELECT 1 FROM \
         photo_unhide u WHERE u.event_id = photos.event_id AND u.rel_path = photos.rel_path)"
    )
}

/// The photo is shared with guests (no exclusion row matches its event and path).
pub(crate) const SHARED: &str = "NOT EXISTS (SELECT 1 FROM photo_exclusions x \
     WHERE x.event_id = photos.event_id AND x.rel_path = photos.rel_path)";

fn list_row(r: &Row<'_>) -> rusqlite::Result<ListRow> {
    let photo = photo_from_row(r)?;
    Ok(ListRow {
        burst_id: photo.burst_id,
        burst_best: r.get(12)?,
        score: r.get::<_, Option<f64>>(13)?.map(|v| v as f32),
        hidden: r.get(14)?,
        photo,
    })
}

impl Store {
    pub fn search_highlights(
        &self,
        event: EventId,
        q: &HighlightSearch,
        people: bool,
    ) -> Result<HighlightPage> {
        let conn = self.conn();
        let selected = q
            .selected
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| pf_core::Error::Invalid(e.to_string()))?;
        // Camera timestamps store wall time. File timestamps are absolute instants.
        let where_sql = format!(
            "FROM photos WHERE event_id = ?1 AND {SHARED} AND NOT {}
             AND (?2 = '' OR instr(lower(rel_path),lower(?2)) > 0 OR (?3 AND id IN (
                 SELECT f.photo_id FROM faces f JOIN persons p ON p.id=f.person_id
                 WHERE p.event_id=?1 AND f.event_id=?1 AND p.hidden=0 AND instr(lower(p.name),lower(?2))>0
             )))
             AND (?4 IS NULL OR id IN (SELECT value FROM json_each(?4)))
             AND CASE WHEN taken_exif THEN
                 (?5 IS NULL OR taken_at >= ?5) AND (?6 IS NULL OR taken_at < ?6)
             ELSE
                 (?7 IS NULL OR COALESCE(taken_at,NULLIF(mtime_ms,0)/1000) >= ?7)
                 AND (?8 IS NULL OR COALESCE(taken_at,NULLIF(mtime_ms,0)/1000) < ?8)
             END", crate::photos::ALL_HIDDEN);
        let args = params![
            event,
            q.search.trim(),
            people,
            selected,
            q.camera_from,
            q.camera_until,
            q.file_from,
            q.file_until
        ];
        let total = conn
            .query_row(&format!("SELECT COUNT(*) {where_sql}"), args, |r| r.get(0))
            .db()?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT id,rel_path,COALESCE(taken_at,NULLIF(mtime_ms,0)/1000),taken_exif
             {where_sql} ORDER BY rel_path LIMIT ?9 OFFSET ?10"
            ))
            .db()?;
        let mut page = args.to_vec();
        page.extend(params![q.limit, q.offset]);
        let items = stmt
            .query_map(page.as_slice(), |r| {
                Ok(HighlightPhoto {
                    id: r.get(0)?,
                    rel_path: r.get(1)?,
                    taken_at: r.get(2)?,
                    taken_exif: r.get(3)?,
                })
            })
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()?;
        Ok(HighlightPage { items, total })
    }

    pub fn highlights(&self, event: EventId) -> Result<Highlights> {
        let conn = self.conn();
        let enabled = conn
            .query_row(
                "SELECT highlights_enabled FROM events WHERE id=?1",
                [event],
                |r| r.get(0),
            )
            .db()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT id FROM photos WHERE event_id=?1 AND highlighted=1 AND {SHARED} AND NOT {} ORDER BY rel_path",
            crate::photos::ALL_HIDDEN
        )).db()?;
        let ids = stmt
            .query_map([event], |r| r.get(0))
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()?;
        Ok(Highlights { enabled, ids })
    }

    pub fn has_highlights(&self, event: EventId) -> Result<bool> {
        self.conn()
            .query_row(
                &format!(
                    "SELECT highlights_enabled AND EXISTS (
                SELECT 1 FROM photos WHERE event_id=?1 AND highlighted=1 AND {SHARED} AND NOT {}
            ) FROM events WHERE id=?1",
                    crate::photos::ALL_HIDDEN
                ),
                [event],
                |r| r.get(0),
            )
            .db()
    }

    pub fn is_shared_highlight(&self, event: EventId, photo: PhotoId) -> Result<bool> {
        self.conn().query_row(&format!(
            "SELECT EXISTS (SELECT 1 FROM photos WHERE event_id=?1 AND id=?2 AND highlighted=1
             AND {SHARED} AND NOT {} AND EXISTS (SELECT 1 FROM events WHERE id=?1 AND highlights_enabled))",
            crate::photos::ALL_HIDDEN
        ), params![event, photo], |r| r.get(0)).db()
    }

    pub fn save_highlights(&self, event: EventId, picks: &Highlights) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        if picks.enabled {
            if picks.ids.is_empty() {
                return Ok(false);
            }
            tx.execute(
                "UPDATE photos SET highlighted=0 WHERE event_id=?1 AND highlighted=1",
                [event],
            )
            .db()?;
            let mut mark = tx.prepare(&format!(
                "UPDATE photos SET highlighted=1 WHERE event_id=?1 AND id=?2 AND {SHARED} AND NOT {}",
                crate::photos::ALL_HIDDEN
            )).db()?;
            for id in &picks.ids {
                if mark.execute(params![event, id]).db()? != 1 {
                    return Ok(false);
                }
            }
        }
        tx.execute(
            "UPDATE events SET highlights_enabled=?2, exclusion_rev=exclusion_rev+1 WHERE id=?1",
            params![event, picks.enabled],
        )
        .db()?;
        tx.commit().db()?;
        Ok(true)
    }

    pub fn folder_photos(&self, event: EventId, folder: i64) -> Result<Vec<ListRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {} FROM photos WHERE event_id=?1 AND id IN
             (SELECT photo_id FROM share_folder_photos WHERE folder_id=?2)
             AND {SHARED} ORDER BY rel_path",
                list_cols()
            ))
            .db()?;
        stmt.query_map(params![event, folder], list_row)
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
    }

    pub fn highlighted_photos(&self, event: EventId) -> Result<Vec<ListRow>> {
        self.highlights_in(event, None)
    }

    pub fn folder_highlights(&self, event: EventId, folder: i64) -> Result<Vec<ListRow>> {
        self.highlights_in(event, Some(folder))
    }

    fn highlights_in(&self, event: EventId, folder: Option<i64>) -> Result<Vec<ListRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {} FROM photos WHERE event_id=?1 AND highlighted=1 AND {SHARED} AND NOT {}
              AND EXISTS (SELECT 1 FROM events WHERE id=?1 AND highlights_enabled)
              AND (?2 IS NULL OR id IN (SELECT photo_id FROM share_folder_photos WHERE folder_id=?2))
              ORDER BY rel_path",
                list_cols(),
                crate::photos::ALL_HIDDEN
            ))
            .db()?;
        stmt.query_map(params![event, folder], list_row)
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
    }

    /// The event's browsable photos with their cleanup columns, by `rel_path`.
    pub fn list_shared_cleanup(&self, event: EventId) -> Result<Vec<ListRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {} FROM photos WHERE event_id = ?1 AND {SHARED} AND NOT {} ORDER BY rel_path",
                list_cols(), crate::photos::ALL_HIDDEN
            ))
            .db()?;
        let rows = stmt.query_map([event], list_row).db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// The same for the listed ids, in the order given; ids that are not shared are left out
    /// (as are unknown ids and photos of another event).
    pub fn shared_cleanup_by_ids(&self, event: EventId, ids: &[PhotoId]) -> Result<Vec<ListRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT {} FROM photos WHERE event_id = ?1 AND id = ?2 AND {SHARED}",
                list_cols()
            ))
            .db()?;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let mut rows = stmt.query(params![event, id]).db()?;
            if let Some(r) = rows.next().db()? {
                out.push(list_row(r).db()?);
            }
        }
        Ok(out)
    }

    /// Shows hidden photos again (`unhidden: true`) or undoes that, by the photos' paths. Ids
    /// that are not photos of this event are ignored. Returns how many photos changed and bumps
    /// `exclusion_rev` once when any did, so open guest pages reload their lists.
    pub fn set_unhidden(&self, event: EventId, ids: &[PhotoId], unhidden: bool) -> Result<u32> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let mut changed = 0;
        {
            let mut stmt = tx
                .prepare(if unhidden {
                    "INSERT OR IGNORE INTO photo_unhide (event_id, rel_path)
                     SELECT event_id, rel_path FROM photos WHERE event_id = ?1 AND id = ?2"
                } else {
                    "DELETE FROM photo_unhide WHERE event_id = ?1 AND rel_path =
                         (SELECT rel_path FROM photos WHERE event_id = ?1 AND id = ?2)"
                })
                .db()?;
            for &id in ids {
                changed += stmt.execute(params![event, id]).db()? as u32;
            }
        }
        if changed > 0 {
            tx.execute(
                "UPDATE events SET exclusion_rev = exclusion_rev + 1 WHERE id = ?1",
                [event],
            )
            .db()?;
        }
        tx.commit().db()?;
        Ok(changed)
    }

    /// The paths of the event's photos the owner showed again (also paths not indexed now).
    pub fn unhidden_paths(&self, event: EventId) -> Result<HashSet<String>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT rel_path FROM photo_unhide WHERE event_id = ?1")
            .db()?;
        let rows = stmt.query_map([event], |r| r.get(0)).db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }
}
