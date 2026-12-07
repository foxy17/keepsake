//! Analysis signals of photos and faces: what burst grouping reads back, and the bursts, scores
//! and hidden flags it writes; what the backfill reads and fills in; one photo's analysis for
//! the dashboard.
//!
//! `insert_photo` writes a photo's and its faces' signals, and `set_analysis` fills them in on
//! existing rows; a face "has signals" when its `lm` column is set (the analysis stage writes
//! all of a face's signal columns together).

use pf_core::Result;
use pf_core::config::ANALYSIS_VERSION;
use pf_core::types::{BBox, EventId, FaceExtras, FaceId, FaceSignals, PhotoId, PhotoSignals};
use rusqlite::{OptionalExtension, Row, params};

use crate::photos::{PHOTO_COLS, photo_from_row};
use crate::{DbResultExt, PhotoFile, PhotoRow, Store, bad_column};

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

/// One photo's analysis as stored, for the dashboard.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoAnalysisRow {
    pub photo: PhotoRow,
    /// `None` = not analysed (below `ANALYSIS_VERSION`).
    pub signals: Option<PhotoSignals>,
    pub score: Option<f32>,
    pub auto_hidden: bool,
    /// Face id, box in pixels, detection score, signals (`None` = not analysed), in face id
    /// order.
    pub faces: Vec<(FaceId, BBox, f32, Option<FaceSignals>)>,
    /// The burst's frames in capture order: photo id, score, best, hidden. Empty when the
    /// photo is in no burst.
    pub burst: Vec<(PhotoId, Option<f32>, bool, bool)>,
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

/// The box in columns `col..col + 4` (`x, y, w, h`).
fn bbox(r: &Row<'_>, col: usize) -> rusqlite::Result<BBox> {
    Ok(BBox {
        x: r.get::<_, f64>(col)? as f32,
        y: r.get::<_, f64>(col + 1)? as f32,
        w: r.get::<_, f64>(col + 2)? as f32,
        h: r.get::<_, f64>(col + 3)? as f32,
    })
}

/// The signal columns `lm, emb_norm, rel_size, blur, roll, yaw, pitch, eye_ratio, quality,
/// smile`, starting at `col` with `lm` (which must be set).
fn signals_at(r: &Row<'_>, col: usize) -> rusqlite::Result<FaceSignals> {
    let lm = floats(r, col)?;
    let landmarks: [f32; 10] = lm
        .as_slice()
        .try_into()
        .map_err(|_| bad_column(col, format!("{} landmark values, expected 10", lm.len())))?;
    Ok(FaceSignals {
        landmarks: [0, 1, 2, 3, 4].map(|i| [landmarks[2 * i], landmarks[2 * i + 1]]),
        norm: signal(r, col + 1)?,
        rel_size: signal(r, col + 2)?,
        blur: signal(r, col + 3)?,
        roll: signal(r, col + 4)?,
        yaw: signal(r, col + 5)?,
        pitch: signal(r, col + 6)?,
        extras: FaceExtras {
            eye_ratio: real(r, col + 7)?,
            quality: real(r, col + 8)?,
            smile: real(r, col + 9)?,
        },
    })
}

/// `(photo id, face)` from a row of the `faces` query in [`Store::cleanup_inputs`].
fn face_from_row(r: &Row<'_>) -> rusqlite::Result<(PhotoId, CleanupFace)> {
    let face = CleanupFace {
        face_id: r.get(0)?,
        bbox: bbox(r, 2)?,
        embedding: floats(r, 6)?,
        signals: signals_at(r, 7)?,
    };
    Ok((r.get(1)?, face))
}

/// Landmarks as stored: ten little-endian `f32`s.
fn encode_landmarks(landmarks: &[[f32; 2]; 5]) -> Vec<u8> {
    landmarks
        .as_flattened()
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect()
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

    /// Photos whose `analysis_ver` is below `ANALYSIS_VERSION`, plus, when `want_graded`,
    /// analysed photos with `graded = 0`; in id order.
    pub fn photos_to_analyse(&self, event: EventId, want_graded: bool) -> Result<Vec<PhotoFile>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT id, rel_path, file_size, mtime_ms, converted FROM photos
                 WHERE event_id = ?1 AND (analysis_ver < ?2 OR (?3 AND graded = 0))
                 ORDER BY id",
            )
            .db()?;
        let rows = stmt
            .query_map(params![event, ANALYSIS_VERSION, want_graded], |r| {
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

    /// The photo's faces as stored, in face id order: id and box in pixels.
    pub fn stored_faces(&self, photo: PhotoId) -> Result<Vec<(FaceId, BBox)>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT id, x, y, w, h FROM faces WHERE photo_id = ?1 ORDER BY id")
            .db()?;
        let rows = stmt
            .query_map([photo], |r| Ok((r.get(0)?, bbox(r, 1)?)))
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// One transaction: the photo's signals and `analysis_ver`, and the listed faces' signals.
    /// Faces not listed keep what they have; a listed face of another photo is left alone.
    /// Never touches ids, boxes or embeddings. A value that is not a finite number is stored as
    /// NULL, as `insert_photo` does.
    pub fn set_analysis(
        &self,
        photo: PhotoId,
        signals: PhotoSignals,
        faces: &[(FaceId, FaceSignals)],
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        tx.execute(
            "UPDATE photos SET taken_at = ?2, taken_exif = ?3, dhash = ?4, analysis_ver = ?5,
                 graded = ?6
             WHERE id = ?1",
            params![
                photo,
                signals.taken_at,
                signals.taken_exif,
                signals.dhash as i64,
                ANALYSIS_VERSION,
                signals.graded
            ],
        )
        .db()?;
        {
            let mut stmt = tx
                .prepare(
                    "UPDATE faces SET lm = ?3, emb_norm = ?4, rel_size = ?5, blur = ?6, roll = ?7,
                         yaw = ?8, pitch = ?9, eye_ratio = ?10, quality = ?11, smile = ?12
                     WHERE id = ?1 AND photo_id = ?2",
                )
                .db()?;
            let num = |v: f32| Some(f64::from(v)).filter(|v| v.is_finite());
            let opt = |v: Option<f32>| v.and_then(num);
            for (face, s) in faces {
                stmt.execute(params![
                    face,
                    photo,
                    encode_landmarks(&s.landmarks),
                    num(s.norm),
                    num(s.rel_size),
                    num(s.blur),
                    num(s.roll),
                    num(s.yaw),
                    num(s.pitch),
                    opt(s.extras.eye_ratio),
                    opt(s.extras.quality),
                    opt(s.extras.smile)
                ])
                .db()?;
            }
        }
        tx.commit().db()
    }

    /// The columns `PhotoAnalysis` needs, with the photo's faces and the frames of its burst.
    /// `None` when the photo is not one of this event's. All reads happen in one transaction,
    /// so a concurrent burst recompute is seen whole or not at all.
    pub fn photo_analysis(
        &self,
        event: EventId,
        photo: PhotoId,
    ) -> Result<Option<PhotoAnalysisRow>> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let Some(row) = tx
            .query_row(
                &format!("SELECT {PHOTO_COLS} FROM photos WHERE event_id = ?1 AND id = ?2"),
                [event, photo],
                photo_from_row,
            )
            .optional()
            .db()?
        else {
            return Ok(None);
        };
        let (signals, score, auto_hidden) = tx
            .query_row(
                "SELECT taken_at, taken_exif, dhash, analysis_ver, graded, photo_score,
                     auto_hidden
                 FROM photos WHERE id = ?1",
                [photo],
                |r| {
                    let taken_at: Option<i64> = r.get(0)?;
                    let dhash: Option<i64> = r.get(2)?;
                    let analysis_ver: u32 = r.get(3)?;
                    let signals = match (taken_at, dhash) {
                        (Some(taken_at), Some(dhash)) if analysis_ver >= ANALYSIS_VERSION => {
                            Some(PhotoSignals {
                                taken_at,
                                taken_exif: r.get(1)?,
                                dhash: dhash as u64,
                                graded: r.get(4)?,
                            })
                        }
                        _ => None,
                    };
                    Ok((signals, real(r, 5)?, r.get::<_, bool>(6)?))
                },
            )
            .db()?;
        let faces = {
            let mut stmt = tx
                .prepare(
                    "SELECT id, x, y, w, h, det_score, lm, emb_norm, rel_size, blur, roll, yaw,
                         pitch, eye_ratio, quality, smile
                     FROM faces WHERE photo_id = ?1 ORDER BY id",
                )
                .db()?;
            let rows = stmt
                .query_map([photo], |r| {
                    let signals = match r.get_ref(6)? {
                        rusqlite::types::ValueRef::Null => None,
                        _ => Some(signals_at(r, 6)?),
                    };
                    Ok((r.get(0)?, bbox(r, 1)?, r.get::<_, f64>(5)? as f32, signals))
                })
                .db()?;
            rows.collect::<rusqlite::Result<Vec<_>>>().db()?
        };
        let burst = match row.burst_id {
            None => Vec::new(),
            Some(burst_id) => {
                // The order `plan_cleanup` finds bursts in.
                let mut stmt = tx
                    .prepare(
                        "SELECT id, photo_score, burst_best, auto_hidden FROM photos
                         WHERE event_id = ?1 AND burst_id = ?2
                         ORDER BY taken_at, rel_path, id",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([event, burst_id], |r| {
                        Ok((r.get(0)?, real(r, 1)?, r.get(2)?, r.get(3)?))
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<Vec<_>>>().db()?
            }
        };
        tx.commit().db()?;
        Ok(Some(PhotoAnalysisRow {
            photo: row,
            signals,
            score,
            auto_hidden,
            faces,
            burst,
        }))
    }
}
