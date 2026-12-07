//! Analysis signals of photos and faces: what burst grouping reads back, and the bursts, scores
//! and hidden flags it writes.
//!
//! `insert_photo` writes a photo's and its faces' signals; a face "has signals" when its `lm`
//! column is set (the analysis stage writes all of a face's signal columns together).

use pf_core::Result;
use pf_core::types::{BBox, EventId, FaceExtras, FaceId, FaceSignals, PhotoId};
use rusqlite::{OptionalExtension, Row, params};

use crate::{DbResultExt, Store, bad_column};

/// One analysed face, as burst grouping needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct CleanupFace {
    pub face_id: FaceId,
    /// Pixels of the photo as indexed.
    pub bbox: BBox,
    pub embedding: Vec<f32>,
    pub signals: FaceSignals,
}

/// One photo of an event, as burst grouping needs it. A photo that was never analysed has no
/// `taken_at`, no `dhash` and no faces.
#[derive(Clone, Debug, PartialEq)]
pub struct CleanupInput {
    pub id: PhotoId,
    pub rel_path: String,
    pub width: u32,
    pub height: u32,
    pub taken_at: Option<i64>,
    pub taken_exif: bool,
    pub dhash: Option<u64>,
    /// The faces that have signals.
    pub faces: Vec<CleanupFace>,
}

/// The cleanup columns of one photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CleanupUpdate {
    pub id: PhotoId,
    pub burst_id: Option<PhotoId>,
    pub burst_best: bool,
    pub score: Option<f32>,
    pub auto_hidden: bool,
}

/// The analysis and cleanup columns of one photo, as stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnalysisState {
    /// `ANALYSIS_VERSION` when it was analysed; 0 when it never was.
    pub analysis_ver: u32,
    /// The extra models were loaded when it was analysed.
    pub graded: bool,
    pub burst_id: Option<PhotoId>,
    pub burst_best: bool,
    pub score: Option<f32>,
    pub auto_hidden: bool,
}

/// Raw little-endian `f32`s, as embeddings and landmarks are stored.
fn floats(r: &Row<'_>, col: usize) -> rusqlite::Result<Vec<f32>> {
    let blob = r.get_ref(col)?.as_blob().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Blob, Box::new(e))
    })?;
    let (chunks, rest) = blob.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(bad_column(
            col,
            format!("blob length {} is not a multiple of 4", blob.len()),
        ));
    }
    Ok(chunks.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

fn real(r: &Row<'_>, col: usize) -> rusqlite::Result<Option<f32>> {
    Ok(r.get::<_, Option<f64>>(col)?.map(|v| v as f32))
}

/// A signal column that should be set on an analysed face. SQLite stores a NaN as NULL, so a
/// NULL here reads back as NaN, which every threshold treats as "not met".
fn signal(r: &Row<'_>, col: usize) -> rusqlite::Result<f32> {
    Ok(real(r, col)?.unwrap_or(f32::NAN))
}

/// `(photo id, face)` from a row of the `faces` query in [`Store::cleanup_inputs`].
fn face_from_row(r: &Row<'_>) -> rusqlite::Result<(PhotoId, CleanupFace)> {
    let lm = floats(r, 7)?;
    let landmarks: [f32; 10] = lm
        .as_slice()
        .try_into()
        .map_err(|_| bad_column(7, format!("{} landmark values, expected 10", lm.len())))?;
    let landmarks = [0, 1, 2, 3, 4].map(|i| [landmarks[2 * i], landmarks[2 * i + 1]]);
    let face = CleanupFace {
        face_id: r.get(0)?,
        bbox: BBox {
            x: r.get::<_, f64>(2)? as f32,
            y: r.get::<_, f64>(3)? as f32,
            w: r.get::<_, f64>(4)? as f32,
            h: r.get::<_, f64>(5)? as f32,
        },
        embedding: floats(r, 6)?,
        signals: FaceSignals {
            landmarks,
            norm: signal(r, 8)?,
            rel_size: signal(r, 9)?,
            blur: signal(r, 10)?,
            roll: signal(r, 11)?,
            yaw: signal(r, 12)?,
            pitch: signal(r, 13)?,
            extras: FaceExtras {
                eye_ratio: real(r, 14)?,
                quality: real(r, 15)?,
                smile: real(r, 16)?,
            },
        },
    };
    Ok((r.get(1)?, face))
}

impl Store {
    /// Every photo of the event in id order, with its analysed faces in face id order.
    pub fn cleanup_inputs(&self, event: EventId) -> Result<Vec<CleanupInput>> {
        let conn = self.conn();
        let mut photos: Vec<CleanupInput> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, rel_path, width, height, taken_at, taken_exif, dhash FROM photos
                     WHERE event_id = ?1 ORDER BY id",
                )
                .db()?;
            let rows = stmt
                .query_map([event], |r| {
                    Ok(CleanupInput {
                        id: r.get(0)?,
                        rel_path: r.get(1)?,
                        width: r.get(2)?,
                        height: r.get(3)?,
                        taken_at: r.get(4)?,
                        taken_exif: r.get(5)?,
                        dhash: r.get::<_, Option<i64>>(6)?.map(|h| h as u64),
                        faces: Vec::new(),
                    })
                })
                .db()?;
            rows.collect::<rusqlite::Result<_>>().db()?
        };
        let mut stmt = conn
            .prepare(
                "SELECT id, photo_id, x, y, w, h, embedding, lm, emb_norm, rel_size, blur, roll,
                     yaw, pitch, eye_ratio, quality, smile
                 FROM faces WHERE event_id = ?1 AND lm IS NOT NULL ORDER BY id",
            )
            .db()?;
        let faces = stmt.query_map([event], face_from_row).db()?;
        for face in faces {
            let (photo, face) = face.db()?;
            // Both lists are in id order; the photo of a face is found by binary search.
            if let Ok(i) = photos.binary_search_by_key(&photo, |p| p.id) {
                photos[i].faces.push(face);
            }
        }
        Ok(photos)
    }

    /// One transaction: sets the four cleanup columns of the listed photos. A listed photo of
    /// another event is left alone. A score that is not a finite number is stored as NULL.
    pub fn apply_cleanup(&self, event: EventId, rows: &[CleanupUpdate]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        {
            let mut stmt = tx
                .prepare(
                    "UPDATE photos SET burst_id = ?3, burst_best = ?4, photo_score = ?5,
                         auto_hidden = ?6
                     WHERE id = ?1 AND event_id = ?2",
                )
                .db()?;
            for row in rows {
                stmt.execute(params![
                    row.id,
                    event,
                    row.burst_id,
                    row.burst_best,
                    row.score.filter(|s| s.is_finite()).map(f64::from),
                    row.auto_hidden
                ])
                .db()?;
            }
        }
        tx.commit().db()
    }

    /// The analysis and cleanup columns of one photo; `None` when there is no such photo.
    pub fn analysis_state(&self, photo: PhotoId) -> Result<Option<AnalysisState>> {
        self.conn()
            .query_row(
                "SELECT analysis_ver, graded, burst_id, burst_best, photo_score, auto_hidden
                 FROM photos WHERE id = ?1",
                [photo],
                |r| {
                    Ok(AnalysisState {
                        analysis_ver: r.get(0)?,
                        graded: r.get(1)?,
                        burst_id: r.get(2)?,
                        burst_best: r.get(3)?,
                        score: real(r, 4)?,
                        auto_hidden: r.get(5)?,
                    })
                },
            )
            .optional()
            .db()
    }
}
