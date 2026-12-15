//! People, their corrections ("pins"), merge suggestions, families, person and family links,
//! and guests' "Not me" (migration 010).
//!
//! A face belongs to at most one person (`faces.person_id`). Everything the owner does to a
//! person *pins* it: the row survives regrouping, and the action is remembered as pins, each the
//! path of a photo plus the embedding of the face it meant, so the face is found again after
//! the file is re-indexed under new ids. Every such action adds one to `events.people_rev` in
//! the same transaction; a regroup whose input was read at an older value writes nothing.
//!
//! "Main subject" is derived at read time from the boxes, exactly as `pf_analysis::rel_sizes`
//! and `is_main` do: a face's area over the largest face area of its photo, at least
//! `bg_face_ratio`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use pf_core::api::{
    FamilyPatch, FamilyStatus, FamilySummary, LinkKind, MergeSuggestion, PersonFace,
    PersonGroupFilter, PersonPatch, PersonSummary, SplitTo,
};
use pf_core::config::{GROUP_MIN_FACES, PIN_FACES_PER_ACTION};
use pf_core::types::{BBox, EventId, FaceExtras, FaceId, FaceSignals, GuestId, PhotoId};
use pf_core::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Params, Row, params};

use crate::photos::{PHOTO_COLS, photo_from_row};
use crate::{DbResultExt, PhotoRow, Store, bad_column};

/// One face of the event, as grouping needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceFeat {
    pub id: FaceId,
    pub photo_id: PhotoId,
    pub rel_path: String,
    /// Pixels of the photo as indexed.
    pub bbox: BBox,
    pub det_score: f32,
    pub embedding: Vec<f32>,
    /// `None` when the face was never analysed.
    pub signals: Option<FaceSignals>,
    pub person_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonRow {
    pub id: i64,
    pub name: Option<String>,
    pub hidden: bool,
    pub is_couple: bool,
    /// The owner corrected, named or shared it: it survives regrouping.
    pub pinned: bool,
    pub created_at: i64,
}

/// A correction: the face in the photo at `rel_path` that looks like `embedding` is (or, with
/// `is == false`, is not) `person_id`.
#[derive(Clone, Debug, PartialEq)]
pub struct PinRow {
    pub person_id: i64,
    pub is: bool,
    pub rel_path: String,
    pub embedding: Vec<f32>,
}

/// Everything a regroup reads, at revision `rev`.
#[derive(Clone, Debug, PartialEq)]
pub struct PeopleInputs {
    pub rev: i64,
    /// The largest face id read (0 when the event has no face). Pass it back to
    /// [`Store::apply_grouping`]: faces above it were indexed after this read.
    pub max_face_id: FaceId,
    /// In face id order.
    pub faces: Vec<FaceFeat>,
    /// In id order.
    pub people: Vec<PersonRow>,
    pub pins: Vec<PinRow>,
    /// Pairs marked "not the same person", `a < b`.
    pub distinct: Vec<(i64, i64)>,
}

/// One group of a regroup result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupWrite {
    /// An existing person, or `None` to create one.
    pub person: Option<i64>,
    pub faces: Vec<FaceId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRow {
    pub id: i64,
    pub event_id: EventId,
    /// Stored in clear so the owner can copy the link again.
    pub token: String,
    /// Exactly one of `person_id` and `family_id` is set.
    pub person_id: Option<i64>,
    pub family_id: Option<i64>,
    pub created_at: i64,
    pub revoked_at: Option<i64>,
}

/// Which of a person's photos to list. `limit` is a plain SQL-style limit: `0` returns none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonQuery {
    /// Kept by the photo's number of main subjects.
    pub group: PersonGroupFilter,
    /// Every listed person is also a main subject of the photo.
    pub with: Vec<i64>,
    /// The person is a main subject of the photo (not only in the background).
    pub main_only: bool,
    pub offset: u32,
    pub limit: u32,
}

const PERSON_LABEL: &str = "Photos picked for you";
const FAMILY_LABEL: &str = "Family photos";

const PERSON_COLS: &str = "id, name, hidden, is_couple, pinned, created_at";
const LINK_COLS: &str = "id, event_id, token, person_id, family_id, created_at, revoked_at";

/// Ordering key of a face `f` for "strongest": `det_score * sqrt(box area)`, squared (the same
/// order, and SQLite needs no `sqrt`).
const STRENGTH: &str = "(f.det_score * f.det_score * MAX(f.w, 0) * MAX(f.h, 0))";

/// True for a row of `photos` that the owner chose not to share.
const IS_EXCLUDED: &str = "EXISTS (SELECT 1 FROM photo_exclusions x \
     WHERE x.event_id = photos.event_id AND x.rel_path = photos.rel_path)";

/// The label of the link row `l`: the person's or family's name, or a plain default.
fn label_sql() -> String {
    format!(
        "CASE WHEN l.person_id IS NOT NULL
             THEN COALESCE((SELECT NULLIF(name, '') FROM persons WHERE id = l.person_id),
                           '{PERSON_LABEL}')
             ELSE COALESCE((SELECT NULLIF(name, '') FROM families WHERE id = l.family_id),
                           '{FAMILY_LABEL}')
         END"
    )
}

fn kind_str(is: bool) -> &'static str {
    if is { "is" } else { "is_not" }
}

fn family_status_str(s: FamilyStatus) -> &'static str {
    match s {
        FamilyStatus::Suggested => "suggested",
        FamilyStatus::Accepted => "accepted",
        FamilyStatus::Dismissed => "dismissed",
    }
}

fn parse_family_status(col: usize, s: &str) -> rusqlite::Result<FamilyStatus> {
    Ok(match s {
        "suggested" => FamilyStatus::Suggested,
        "accepted" => FamilyStatus::Accepted,
        "dismissed" => FamilyStatus::Dismissed,
        other => return Err(bad_column(col, format!("unknown family status {other:?}"))),
    })
}

fn invalid() -> Error {
    Error::Invalid("invalid".into())
}

// ---- row decoding (the same layout as `photos.rs` and `analysis.rs` write) ----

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

/// A signal column of an analysed face; NULL (a NaN as SQLite stores it) reads back as NaN.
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
/// smile` from `col`; `None` when `lm` is NULL (the face was never analysed).
fn signals_at(r: &Row<'_>, col: usize) -> rusqlite::Result<Option<FaceSignals>> {
    if r.get_ref(col)?.data_type() == rusqlite::types::Type::Null {
        return Ok(None);
    }
    let lm = floats(r, col)?;
    let landmarks: [f32; 10] = lm
        .as_slice()
        .try_into()
        .map_err(|_| bad_column(col, format!("{} landmark values, expected 10", lm.len())))?;
    Ok(Some(FaceSignals {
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
    }))
}

fn person_from_row(r: &Row<'_>) -> rusqlite::Result<PersonRow> {
    Ok(PersonRow {
        id: r.get(0)?,
        name: r.get(1)?,
        hidden: r.get(2)?,
        is_couple: r.get(3)?,
        pinned: r.get(4)?,
        created_at: r.get(5)?,
    })
}

fn link_from_row(r: &Row<'_>) -> rusqlite::Result<LinkRow> {
    Ok(LinkRow {
        id: r.get(0)?,
        event_id: r.get(1)?,
        token: r.get(2)?,
        person_id: r.get(3)?,
        family_id: r.get(4)?,
        created_at: r.get(5)?,
        revoked_at: r.get(6)?,
    })
}

// ---- shared steps ----

fn get_person(conn: &Connection, event: EventId, id: i64) -> Result<Option<PersonRow>> {
    conn.query_row(
        &format!("SELECT {PERSON_COLS} FROM persons WHERE id = ?1 AND event_id = ?2"),
        [id, event],
        person_from_row,
    )
    .optional()
    .db()
}

/// The person, or `NotFound` when it is not a person of `event`.
fn require_person(conn: &Connection, event: EventId, id: i64) -> Result<PersonRow> {
    get_person(conn, event, id)?.ok_or(Error::NotFound)
}

/// Adds one to `exclusion_rev`: a link or family stopped (or started) granting photos, so
/// open guest pages re-read their lists on their next heartbeat.
fn bump_exclusion_rev(conn: &Connection, event: EventId) -> Result<()> {
    conn.execute(
        "UPDATE events SET exclusion_rev = exclusion_rev + 1 WHERE id = ?1",
        [event],
    )
    .db()?;
    Ok(())
}

fn bump_rev(conn: &Connection, event: EventId) -> Result<()> {
    conn.execute(
        "UPDATE events SET people_rev = people_rev + 1 WHERE id = ?1",
        [event],
    )
    .db()?;
    Ok(())
}

fn create_person(conn: &Connection, event: EventId, pinned: bool, now: i64) -> Result<i64> {
    conn.execute(
        "INSERT INTO persons (event_id, pinned, created_at) VALUES (?1, ?2, ?3)",
        params![event, pinned, now],
    )
    .db()?;
    Ok(conn.last_insert_rowid())
}

/// The person's `n` strongest faces, strongest first.
fn strongest_faces(conn: &Connection, person: i64, n: usize) -> Result<Vec<FaceId>> {
    let mut stmt = conn
        .prepare_cached(&format!(
            "SELECT f.id FROM faces f WHERE f.person_id = ?1 ORDER BY {STRENGTH} DESC, f.id
             LIMIT ?2"
        ))
        .db()?;
    let rows = stmt
        .query_map(params![person, n as i64], |r| r.get(0))
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}

/// Remembers that `face` is (or is not) `person`, by the face's photo path and embedding. An
/// identical pin is not written twice, and a pin of the opposite kind for the same face and
/// person is dropped (the owner changed their mind).
fn pin_face(conn: &Connection, person: i64, face: FaceId, is: bool) -> Result<()> {
    conn.prepare_cached(
        "DELETE FROM person_pins WHERE person_id = ?1 AND kind = ?3 AND EXISTS (
             SELECT 1 FROM faces f JOIN photos p ON p.id = f.photo_id
             WHERE f.id = ?2 AND p.rel_path = person_pins.rel_path
               AND f.embedding = person_pins.embedding)",
    )
    .db()?
    .execute(params![person, face, kind_str(!is)])
    .db()?;
    conn.prepare_cached(
        "INSERT INTO person_pins (event_id, person_id, kind, rel_path, embedding)
         SELECT f.event_id, ?1, ?3, p.rel_path, f.embedding
         FROM faces f JOIN photos p ON p.id = f.photo_id
         WHERE f.id = ?2 AND NOT EXISTS (
             SELECT 1 FROM person_pins q WHERE q.person_id = ?1 AND q.kind = ?3
               AND q.rel_path = p.rel_path AND q.embedding = f.embedding)",
    )
    .db()?
    .execute(params![person, face, kind_str(is)])
    .db()?;
    Ok(())
}

/// Pins a person: `pinned = 1` and, when it has no `is` pin yet, one for each of its
/// `PIN_FACES_PER_ACTION` strongest faces.
fn pin_person(conn: &Connection, person: i64) -> Result<()> {
    conn.execute("UPDATE persons SET pinned = 1 WHERE id = ?1", [person])
        .db()?;
    let has_pin: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM person_pins WHERE person_id = ?1 AND kind = 'is')",
            [person],
            |r| r.get(0),
        )
        .db()?;
    if !has_pin {
        for face in strongest_faces(conn, person, PIN_FACES_PER_ACTION)? {
            pin_face(conn, person, face, true)?;
        }
    }
    Ok(())
}

fn subject_photos(
    conn: &Connection,
    event: EventId,
    people_sql: &str,
    target: i64,
    bg_face_ratio: f32,
) -> Result<Vec<PhotoId>> {
    let people: HashSet<i64> = {
        let mut stmt = conn.prepare(people_sql).db()?;
        let rows = stmt.query_map([target], |r| r.get(0)).db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    let in_photos = format!("SELECT g.photo_id FROM faces g WHERE g.person_id IN ({people_sql})");
    let spots = spots(
        conn,
        &format!("f.event_id = ?2 AND f.photo_id IN ({in_photos})"),
        [target, event],
        bg_face_ratio,
    )?;
    let mut stmt = conn
        .prepare(&format!(
            "SELECT id FROM photos WHERE id IN ({in_photos}) AND NOT {IS_EXCLUDED}
                 ORDER BY rel_path"
        ))
        .db()?;
    let rows = stmt.query_map([target], |r| r.get::<_, PhotoId>(0)).db()?;
    let shared: Vec<PhotoId> = rows.collect::<rusqlite::Result<_>>().db()?;
    Ok(shared
        .into_iter()
        .filter(|id| {
            spots.get(id).is_some_and(|spots| {
                spots
                    .iter()
                    .any(|s| s.main && s.person.is_some_and(|p| people.contains(&p)))
            })
        })
        .collect())
}

fn get_family(conn: &Connection, event: EventId, id: i64) -> Result<Option<FamilySummary>> {
    let row = conn
        .query_row(
            "SELECT id, name, status, selfie_access FROM families WHERE id = ?1 AND event_id = ?2",
            [id, event],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, bool>(3)?,
                    parse_family_status(
                        2,
                        r.get_ref(2)?.as_str().map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                2,
                                rusqlite::types::Type::Text,
                                Box::new(e),
                            )
                        })?,
                    )?,
                ))
            },
        )
        .optional()
        .db()?;
    let Some((id, name, access, status)) = row else {
        return Ok(None);
    };
    Ok(Some(FamilySummary {
        selfie_access: access.then_some(true),
        id,
        name,
        status,
        person_ids: family_members(conn, id)?,
    }))
}

fn family_members(conn: &Connection, family: i64) -> Result<Vec<i64>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT person_id FROM family_members WHERE family_id = ?1 ORDER BY person_id",
        )
        .db()?;
    let rows = stmt.query_map([family], |r| r.get(0)).db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}

fn get_link(conn: &Connection, id: i64) -> Result<Option<LinkRow>> {
    conn.query_row(
        &format!("SELECT {LINK_COLS} FROM share_links WHERE id = ?1"),
        [id],
        link_from_row,
    )
    .optional()
    .db()
}

fn link_live(conn: &Connection, id: i64) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM share_links l WHERE l.id = ?1 AND l.revoked_at IS NULL
             AND (EXISTS (SELECT 1 FROM persons p
                          WHERE p.id = l.person_id AND p.event_id = l.event_id)
               OR EXISTS (SELECT 1 FROM families fa
                          WHERE fa.id = l.family_id AND fa.event_id = l.event_id
                            AND fa.status = 'accepted')))",
        [id],
        |r| r.get(0),
    )
    .db()
}

/// One face of a photo: its person and whether it is a main subject.
#[derive(Clone, Copy, Debug)]
struct Spot {
    person: Option<i64>,
    main: bool,
}

/// The faces matching `face_where` (a condition on `faces f`), grouped by photo, each with
/// whether it is a main subject. `face_where` must select every face of a photo it selects any
/// of, or the sizes are relative to the wrong largest face.
fn spots<P: Params>(
    conn: &Connection,
    face_where: &str,
    args: P,
    ratio: f32,
) -> Result<BTreeMap<PhotoId, Vec<Spot>>> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT f.id, f.photo_id, f.person_id, f.w, f.h FROM faces f WHERE {face_where}
             ORDER BY f.photo_id, f.id"
        ))
        .db()?;
    let rows = stmt
        .query_map(args, |r| {
            let area =
                (r.get::<_, f64>(3)? as f32).max(0.0) * (r.get::<_, f64>(4)? as f32).max(0.0);
            Ok((
                r.get::<_, FaceId>(0)?,
                r.get::<_, PhotoId>(1)?,
                r.get(2)?,
                area,
            ))
        })
        .db()?;
    let mut by_photo: BTreeMap<PhotoId, Vec<(FaceId, Option<i64>, f32)>> = BTreeMap::new();
    for row in rows {
        let (face, photo, person, area) = row.db()?;
        by_photo
            .entry(photo)
            .or_default()
            .push((face, person, area));
    }
    Ok(by_photo
        .into_iter()
        .map(|(photo, faces)| {
            // As `pf_analysis::rel_sizes` and `is_main`.
            let largest = faces.iter().map(|f| f.2).fold(0.0, f32::max);
            let spots = faces
                .into_iter()
                .map(|(_, person, area)| Spot {
                    person,
                    main: largest <= 0.0 || area / largest >= ratio,
                })
                .collect();
            (photo, spots)
        })
        .collect())
}

fn main_subject(spots: &[Spot], person: i64) -> bool {
    spots.iter().any(|s| s.main && s.person == Some(person))
}

/// Photo rows in the order of `ids`.
fn photo_rows(conn: &Connection, ids: &[PhotoId]) -> Result<Vec<PhotoRow>> {
    let mut stmt = conn
        .prepare_cached(&format!("SELECT {PHOTO_COLS} FROM photos WHERE id = ?1"))
        .db()?;
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        if let Some(row) = stmt.query_row([id], photo_from_row).optional().db()? {
            out.push(row);
        }
    }
    Ok(out)
}

impl Store {
    // ---- regroup ----

    /// Everything a regroup reads, in one consistent read. `NotFound` for an unknown event.
    pub fn people_inputs(&self, event: EventId) -> Result<PeopleInputs> {
        let conn = self.conn();
        let rev: i64 = conn
            .query_row(
                "SELECT people_rev FROM events WHERE id = ?1",
                [event],
                |r| r.get(0),
            )
            .optional()
            .db()?
            .ok_or(Error::NotFound)?;
        let faces = {
            let mut stmt = conn
                .prepare(
                    "SELECT f.id, f.photo_id, p.rel_path, f.x, f.y, f.w, f.h, f.det_score,
                         f.embedding, f.person_id, f.lm, f.emb_norm, f.rel_size, f.blur, f.roll,
                         f.yaw, f.pitch, f.eye_ratio, f.quality, f.smile
                     FROM faces f JOIN photos p ON p.id = f.photo_id
                     WHERE f.event_id = ?1 ORDER BY f.id",
                )
                .db()?;
            let rows = stmt
                .query_map([event], |r| {
                    Ok(FaceFeat {
                        id: r.get(0)?,
                        photo_id: r.get(1)?,
                        rel_path: r.get(2)?,
                        bbox: bbox(r, 3)?,
                        det_score: r.get::<_, f64>(7)? as f32,
                        embedding: floats(r, 8)?,
                        person_id: r.get(9)?,
                        signals: signals_at(r, 10)?,
                    })
                })
                .db()?;
            rows.collect::<rusqlite::Result<Vec<_>>>().db()?
        };
        let people = {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {PERSON_COLS} FROM persons WHERE event_id = ?1 ORDER BY id"
                ))
                .db()?;
            let rows = stmt.query_map([event], person_from_row).db()?;
            rows.collect::<rusqlite::Result<Vec<_>>>().db()?
        };
        let pins = {
            let mut stmt = conn
                .prepare(
                    "SELECT person_id, kind, rel_path, embedding FROM person_pins
                     WHERE event_id = ?1 ORDER BY id",
                )
                .db()?;
            let rows = stmt
                .query_map([event], |r| {
                    Ok(PinRow {
                        person_id: r.get(0)?,
                        is: r.get::<_, String>(1)? == "is",
                        rel_path: r.get(2)?,
                        embedding: floats(r, 3)?,
                    })
                })
                .db()?;
            rows.collect::<rusqlite::Result<Vec<_>>>().db()?
        };
        let distinct = {
            let mut stmt = conn
                .prepare(
                    "SELECT d.a, d.b FROM person_distinct d JOIN persons p ON p.id = d.a
                     WHERE p.event_id = ?1 ORDER BY d.a, d.b",
                )
                .db()?;
            let rows = stmt
                .query_map([event], |r| Ok((r.get(0)?, r.get(1)?)))
                .db()?;
            rows.collect::<rusqlite::Result<Vec<_>>>().db()?
        };
        Ok(PeopleInputs {
            rev,
            max_face_id: faces.iter().map(|f| f.id).max().unwrap_or(0),
            faces,
            people,
            pins,
            distinct,
        })
    }

    /// Writes a regroup result in one transaction, unless `people_rev` is no longer
    /// `expect_rev` (then `None` and nothing is written). Faces in no group lose their person.
    /// Unpinned people left without faces are deleted. `merge_pairs` and `families` index into
    /// `groups`. Suggested families are replaced, except a set of members that already exists
    /// as accepted or dismissed; a suggested set suggested again keeps its row (id and
    /// `created_at`). Returns each group's person id.
    ///
    /// A group naming a person that is not one of the event's is `NotFound`; an index out of
    /// range is `Invalid("invalid")`. A merge pair marked distinct is not stored; a family of
    /// fewer than two people is skipped. Does not change `people_rev`.
    ///
    /// "Faces in no group" are the faces the regroup read: those with an id up to
    /// `max_face_id` (the [`PeopleInputs::max_face_id`] of its read). A face indexed and
    /// attached live after that read keeps its person until the next regroup reads it.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_grouping(
        &self,
        event: EventId,
        expect_rev: i64,
        max_face_id: FaceId,
        groups: &[GroupWrite],
        merge_pairs: &[(usize, usize, f32)],
        families: &[Vec<usize>],
        now: i64,
    ) -> Result<Option<Vec<i64>>> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let rev: i64 = tx
            .query_row(
                "SELECT people_rev FROM events WHERE id = ?1",
                [event],
                |r| r.get(0),
            )
            .optional()
            .db()?
            .ok_or(Error::NotFound)?;
        if rev != expect_rev {
            return Ok(None);
        }
        let mut ids = Vec::with_capacity(groups.len());
        for g in groups {
            ids.push(match g.person {
                Some(p) => require_person(&tx, event, p)?.id,
                None => create_person(&tx, event, false, now)?,
            });
        }
        let person_at = |i: usize| ids.get(i).copied().ok_or_else(invalid);

        // Only faces the regroup could have read lose their person: a face indexed (and
        // attached live) after `people_inputs` has a higher id than any face it read.
        tx.execute(
            "UPDATE faces SET person_id = NULL
             WHERE event_id = ?1 AND person_id IS NOT NULL AND id <= ?2",
            [event, max_face_id],
        )
        .db()?;
        {
            let mut set = tx
                .prepare("UPDATE faces SET person_id = ?1 WHERE id = ?2 AND event_id = ?3")
                .db()?;
            for (g, &person) in groups.iter().zip(&ids) {
                for &face in &g.faces {
                    set.execute(params![person, face, event]).db()?;
                }
            }
        }

        // Unpinned people without faces go (a group's own person stays, even if empty).
        let faceless: Vec<i64> = {
            let mut stmt = tx
                .prepare(
                    "SELECT id FROM persons WHERE event_id = ?1 AND pinned = 0
                     AND NOT EXISTS (SELECT 1 FROM faces f WHERE f.person_id = persons.id)",
                )
                .db()?;
            let rows = stmt.query_map([event], |r| r.get(0)).db()?;
            rows.collect::<rusqlite::Result<_>>().db()?
        };
        let kept: HashSet<i64> = ids.iter().copied().collect();
        for id in faceless.into_iter().filter(|id| !kept.contains(id)) {
            tx.execute("DELETE FROM persons WHERE id = ?1", [id]).db()?;
        }

        tx.execute("DELETE FROM merge_suggestions WHERE event_id = ?1", [event])
            .db()?;
        {
            let mut add = tx
                .prepare(
                    "INSERT OR REPLACE INTO merge_suggestions (event_id, a, b, score)
                     SELECT ?1, ?2, ?3, ?4
                     WHERE NOT EXISTS (SELECT 1 FROM person_distinct WHERE a = ?2 AND b = ?3)",
                )
                .db()?;
            for &(i, j, score) in merge_pairs {
                let (a, b) = (person_at(i)?, person_at(j)?);
                if a != b {
                    add.execute(params![event, a.min(b), a.max(b), f64::from(score)])
                        .db()?;
                }
            }
        }

        // Sets the owner already decided on are never suggested again.
        let mut taken: HashSet<Vec<i64>> = HashSet::new();
        {
            let mut stmt = tx
                .prepare("SELECT id FROM families WHERE event_id = ?1 AND status <> 'suggested'")
                .db()?;
            let decided: Vec<i64> = stmt
                .query_map([event], |r| r.get(0))
                .db()?
                .collect::<rusqlite::Result<_>>()
                .db()?;
            for family in decided {
                taken.insert(family_members(&tx, family)?);
            }
        }
        // A set suggested again keeps its row (id and created_at), so a page showing it can
        // still act on it; the rest of the old suggestions go.
        let mut suggested: HashMap<Vec<i64>, i64> = HashMap::new();
        let mut stale: Vec<i64> = Vec::new();
        {
            let mut stmt = tx
                .prepare("SELECT id FROM families WHERE event_id = ?1 AND status = 'suggested'")
                .db()?;
            let ids: Vec<i64> = stmt
                .query_map([event], |r| r.get(0))
                .db()?
                .collect::<rusqlite::Result<_>>()
                .db()?;
            for family in ids {
                let members = family_members(&tx, family)?;
                if taken.contains(&members) || suggested.contains_key(&members) {
                    stale.push(family);
                } else {
                    suggested.insert(members, family);
                }
            }
        }
        let mut fresh: Vec<Vec<i64>> = Vec::new();
        for family in families {
            let members: BTreeSet<i64> = family
                .iter()
                .map(|&i| person_at(i))
                .collect::<Result<_>>()?;
            let members: Vec<i64> = members.into_iter().collect();
            if members.len() < 2 || !taken.insert(members.clone()) {
                continue;
            }
            if suggested.remove(&members).is_none() {
                fresh.push(members);
            }
        }
        stale.extend(suggested.into_values());
        for family in stale {
            tx.execute("DELETE FROM families WHERE id = ?1", [family])
                .db()?;
        }
        for members in fresh {
            tx.execute(
                "INSERT INTO families (event_id, status, created_at) VALUES (?1, 'suggested', ?2)",
                params![event, now],
            )
            .db()?;
            let id = tx.last_insert_rowid();
            for person in members {
                tx.execute(
                    "INSERT INTO family_members (family_id, person_id) VALUES (?1, ?2)",
                    [id, person],
                )
                .db()?;
            }
        }
        tx.commit().db()?;
        Ok(Some(ids))
    }

    /// Live indexing: gives new faces a person. A pair whose person is not of the face's event
    /// is skipped. Does not bump `people_rev`.
    pub fn attach_faces(&self, pairs: &[(FaceId, i64)]) -> Result<()> {
        if pairs.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        {
            let mut stmt = tx
                .prepare(
                    "UPDATE faces SET person_id = ?2 WHERE id = ?1 AND EXISTS (
                         SELECT 1 FROM persons p WHERE p.id = ?2 AND p.event_id = faces.event_id)",
                )
                .db()?;
            for &(face, person) in pairs {
                stmt.execute([face, person]).db()?;
            }
        }
        tx.commit().db()
    }

    // ---- corrections (each pins what it touches and bumps `people_rev`) ----

    /// Renames, hides or marks as one of the couple; pins the person. `NotFound` for a person
    /// of another event.
    pub fn patch_person(
        &self,
        event: EventId,
        person: i64,
        patch: &PersonPatch,
    ) -> Result<PersonRow> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        require_person(&tx, event, person)?;
        if let Some(name) = &patch.name {
            tx.execute(
                "UPDATE persons SET name = ?2 WHERE id = ?1",
                params![person, name],
            )
            .db()?;
        }
        if let Some(hidden) = patch.hidden {
            tx.execute(
                "UPDATE persons SET hidden = ?2 WHERE id = ?1",
                params![person, hidden],
            )
            .db()?;
        }
        if let Some(is_couple) = patch.is_couple {
            tx.execute(
                "UPDATE persons SET is_couple = ?2 WHERE id = ?1",
                params![person, is_couple],
            )
            .db()?;
        }
        pin_person(&tx, person)?;
        bump_rev(&tx, event)?;
        let row = require_person(&tx, event, person)?;
        tx.commit().db()?;
        Ok(row)
    }

    /// Moves the faces, pins, links and family memberships of `from` to `into` and deletes
    /// `from`. `into` is pinned and gets `is` pins for `from`'s strongest faces; it takes
    /// `from`'s name when it has none, is one of the couple when either was, and inherits
    /// `from`'s "not the same person" marks. An empty `from`, or `into` in `from`, is
    /// `Invalid("invalid")`; any id that is not a person of `event` is `NotFound`.
    pub fn merge_people(&self, event: EventId, into: i64, from: &[i64]) -> Result<PersonRow> {
        if from.is_empty() || from.contains(&into) {
            return Err(invalid());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        require_person(&tx, event, into)?;
        let from: BTreeSet<i64> = from.iter().copied().collect();
        for &f in &from {
            require_person(&tx, event, f)?;
        }
        pin_person(&tx, into)?;
        for &f in &from {
            // The merge is the later decision: `into` drops every "is not" pin it holds
            // against a face of `from`, not only the strongest ones re-pinned below.
            tx.execute(
                "DELETE FROM person_pins WHERE person_id = ?1 AND kind = 'is_not' AND EXISTS (
                     SELECT 1 FROM faces f JOIN photos p ON p.id = f.photo_id
                     WHERE f.person_id = ?2 AND p.rel_path = person_pins.rel_path
                       AND f.embedding = person_pins.embedding)",
                [into, f],
            )
            .db()?;
            for face in strongest_faces(&tx, f, PIN_FACES_PER_ACTION)? {
                pin_face(&tx, into, face, true)?;
            }
            tx.execute(
                "UPDATE faces SET person_id = ?1 WHERE person_id = ?2",
                [into, f],
            )
            .db()?;
            // Pins `into` already holds are not copied twice, and a pin that contradicts one
            // of `into`'s (the opposite kind for the same face) is dropped: `into`'s stands.
            tx.execute(
                "DELETE FROM person_pins WHERE person_id = ?2 AND EXISTS (
                     SELECT 1 FROM person_pins q WHERE q.person_id = ?1
                       AND q.rel_path = person_pins.rel_path
                       AND q.embedding = person_pins.embedding)",
                [into, f],
            )
            .db()?;
            tx.execute(
                "UPDATE person_pins SET person_id = ?1 WHERE person_id = ?2",
                [into, f],
            )
            .db()?;
            tx.execute(
                "UPDATE OR IGNORE family_members SET person_id = ?1 WHERE person_id = ?2",
                [into, f],
            )
            .db()?;
            tx.execute(
                "UPDATE share_links SET person_id = ?1 WHERE person_id = ?2",
                [into, f],
            )
            .db()?;
            tx.execute(
                "INSERT OR IGNORE INTO person_distinct (a, b)
                 SELECT MIN(?1, other), MAX(?1, other) FROM (
                     SELECT CASE WHEN a = ?2 THEN b ELSE a END AS other FROM person_distinct
                     WHERE a = ?2 OR b = ?2)
                 WHERE other <> ?1",
                [into, f],
            )
            .db()?;
            tx.execute(
                "UPDATE persons SET
                     name = COALESCE(NULLIF(name, ''),
                                     (SELECT NULLIF(name, '') FROM persons WHERE id = ?2)),
                     is_couple = MAX(is_couple, (SELECT is_couple FROM persons WHERE id = ?2))
                 WHERE id = ?1",
                [into, f],
            )
            .db()?;
            // What is left of `from` (its family rows that `into` already had, its
            // suggestions) goes by cascade.
            tx.execute("DELETE FROM persons WHERE id = ?1", [f]).db()?;
        }
        bump_rev(&tx, event)?;
        let row = require_person(&tx, event, into)?;
        tx.commit().db()?;
        Ok(row)
    }

    /// Takes faces out of their person: an `is_not` pin each, then into a new person, an
    /// existing one, or none. Returns the person they went to.
    ///
    /// `New` creates a pinned person (`created_at = now`); `Person` needs `person` (else
    /// `Invalid("invalid")`) and is refused (`Invalid("invalid")`) when a face is already that
    /// person's; `Nobody` clears `person_id`. The people the faces left are pinned too, after
    /// the move. An empty list is `Invalid("invalid")`; a face or person of another event is
    /// `NotFound`.
    pub fn split_faces(
        &self,
        event: EventId,
        faces: &[FaceId],
        to: SplitTo,
        person: Option<i64>,
        now: i64,
    ) -> Result<Option<i64>> {
        if faces.is_empty() {
            return Err(invalid());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let target = match to {
            SplitTo::Person => Some(require_person(&tx, event, person.ok_or_else(invalid)?)?.id),
            SplitTo::New | SplitTo::Nobody => None,
        };
        let faces: BTreeSet<FaceId> = faces.iter().copied().collect();
        let mut current: Vec<(FaceId, Option<i64>)> = Vec::with_capacity(faces.len());
        for &face in &faces {
            let person: Option<i64> = tx
                .query_row(
                    "SELECT person_id FROM faces WHERE id = ?1 AND event_id = ?2",
                    [face, event],
                    |r| r.get(0),
                )
                .optional()
                .db()?
                .ok_or(Error::NotFound)?;
            if target.is_some() && person == target {
                return Err(invalid());
            }
            current.push((face, person));
        }
        let mut sources = BTreeSet::new();
        for &(face, person) in &current {
            if let Some(p) = person {
                pin_face(&tx, p, face, false)?;
                sources.insert(p);
            }
        }
        let dest = match to {
            SplitTo::New => Some(create_person(&tx, event, true, now)?),
            SplitTo::Person => target,
            SplitTo::Nobody => None,
        };
        for &face in &faces {
            tx.execute(
                "UPDATE faces SET person_id = ?1 WHERE id = ?2",
                params![dest, face],
            )
            .db()?;
        }
        for &p in &sources {
            pin_person(&tx, p)?;
        }
        if let Some(d) = dest {
            pin_person(&tx, d)?;
            for &face in &faces {
                pin_face(&tx, d, face, true)?;
            }
        }
        bump_rev(&tx, event)?;
        tx.commit().db()?;
        Ok(dest)
    }

    /// Marks two people as not the same person (a dismissed merge suggestion); pins both.
    /// `a == b` is `Invalid("invalid")`; a person of another event is `NotFound`.
    pub fn mark_distinct(&self, event: EventId, a: i64, b: i64) -> Result<()> {
        if a == b {
            return Err(invalid());
        }
        let (a, b) = (a.min(b), a.max(b));
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        require_person(&tx, event, a)?;
        require_person(&tx, event, b)?;
        tx.execute(
            "INSERT OR IGNORE INTO person_distinct (a, b) VALUES (?1, ?2)",
            [a, b],
        )
        .db()?;
        tx.execute(
            "DELETE FROM merge_suggestions WHERE a = ?1 AND b = ?2",
            [a, b],
        )
        .db()?;
        pin_person(&tx, a)?;
        pin_person(&tx, b)?;
        bump_rev(&tx, event)?;
        tx.commit().db()
    }

    /// Accepts, dismisses or renames a family. Accepting pins every member. `NotFound` for a
    /// family of another event.
    pub fn patch_family(
        &self,
        event: EventId,
        family: i64,
        patch: &FamilyPatch,
    ) -> Result<FamilySummary> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let current = get_family(&tx, event, family)?.ok_or(Error::NotFound)?;
        if let Some(status) = patch.status {
            // A family link lives only while its family is accepted: open guest pages re-read.
            if (status == FamilyStatus::Accepted) != (current.status == FamilyStatus::Accepted) {
                bump_exclusion_rev(&tx, event)?;
            }
            tx.execute(
                "UPDATE families SET status = ?2, selfie_access = CASE WHEN ?2='accepted' THEN selfie_access ELSE 0 END WHERE id = ?1",
                params![family, family_status_str(status)],
            )
            .db()?;
            if status == FamilyStatus::Accepted {
                for &person in &current.person_ids {
                    pin_person(&tx, person)?;
                }
            }
        }
        if let Some(name) = &patch.name {
            tx.execute(
                "UPDATE families SET name = ?2 WHERE id = ?1",
                params![family, name],
            )
            .db()?;
        }
        bump_rev(&tx, event)?;
        let out = get_family(&tx, event, family)?.ok_or(Error::NotFound)?;
        tx.commit().db()?;
        Ok(out)
    }

    // ---- reading ----

    /// The event's people, hidden ones included, most photos first (then most faces, then
    /// id). `photo_count` counts photos where the person is a main subject; `cover_face_id`
    /// is the person's strongest face.
    pub fn list_people(&self, event: EventId, bg_face_ratio: f32) -> Result<Vec<PersonSummary>> {
        let conn = self.conn();
        let people: Vec<PersonRow> = {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {PERSON_COLS} FROM persons WHERE event_id = ?1 ORDER BY id"
                ))
                .db()?;
            let rows = stmt.query_map([event], person_from_row).db()?;
            rows.collect::<rusqlite::Result<_>>().db()?
        };
        let mut faces: HashMap<i64, u32> = HashMap::new();
        let mut cover: HashMap<i64, FaceId> = HashMap::new();
        {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT f.person_id, f.id FROM faces f
                     WHERE f.event_id = ?1 AND f.person_id IS NOT NULL
                     ORDER BY {STRENGTH} DESC, f.id"
                ))
                .db()?;
            let rows = stmt
                .query_map([event], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, FaceId>(1)?))
                })
                .db()?;
            for row in rows {
                let (person, face) = row.db()?;
                *faces.entry(person).or_default() += 1;
                cover.entry(person).or_insert(face);
            }
        }
        let mut photos: HashMap<i64, u32> = HashMap::new();
        for spots in spots(&conn, "f.event_id = ?1", [event], bg_face_ratio)?.values() {
            let mains: HashSet<i64> = spots
                .iter()
                .filter(|s| s.main)
                .filter_map(|s| s.person)
                .collect();
            for person in mains {
                *photos.entry(person).or_default() += 1;
            }
        }
        let mut out: Vec<PersonSummary> = people
            .into_iter()
            .map(|p| PersonSummary {
                id: p.id,
                name: p.name,
                photo_count: photos.get(&p.id).copied().unwrap_or(0),
                face_count: faces.get(&p.id).copied().unwrap_or(0),
                hidden: p.hidden,
                is_couple: p.is_couple,
                pinned: p.pinned,
                cover_face_id: cover.get(&p.id).copied(),
            })
            .collect();
        out.sort_by(|a, b| {
            b.photo_count
                .cmp(&a.photo_count)
                .then(b.face_count.cmp(&a.face_count))
                .then(a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// The event's merge suggestions, best first.
    pub fn list_merge_suggestions(&self, event: EventId) -> Result<Vec<MergeSuggestion>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT a, b, score FROM merge_suggestions WHERE event_id = ?1
                 ORDER BY score DESC, a, b",
            )
            .db()?;
        let rows = stmt
            .query_map([event], |r| {
                Ok(MergeSuggestion {
                    a: r.get(0)?,
                    b: r.get(1)?,
                    score: r.get::<_, f64>(2)? as f32,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// The event's families of every status, in id order, members sorted.
    pub fn list_families(&self, event: EventId) -> Result<Vec<FamilySummary>> {
        let conn = self.conn();
        let ids: Vec<i64> = {
            let mut stmt = conn
                .prepare("SELECT id FROM families WHERE event_id = ?1 ORDER BY id")
                .db()?;
            let rows = stmt.query_map([event], |r| r.get(0)).db()?;
            rows.collect::<rusqlite::Result<_>>().db()?
        };
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.extend(get_family(&conn, event, id)?);
        }
        Ok(out)
    }

    /// Faces of the event in no person.
    pub fn count_ungrouped_faces(&self, event: EventId) -> Result<u32> {
        self.conn()
            .query_row(
                "SELECT COUNT(*) FROM faces WHERE event_id = ?1 AND person_id IS NULL",
                [event],
                |r| r.get(0),
            )
            .db()
    }

    /// Photos (shared or not) that hold a face of the person (a main-subject face when
    /// `main_only`), kept by `q.group` on the photo's number of main subjects (`Alone` 1,
    /// `WithOthers` 2 to `GROUP_MIN_FACES - 1`, `Group` at least `GROUP_MIN_FACES`) and by
    /// `q.with` (every listed person is also a main subject). Ordered by `rel_path`, one page;
    /// the second value is the total. `NotFound` for a person of another event.
    pub fn person_photos(
        &self,
        event: EventId,
        person: i64,
        bg_face_ratio: f32,
        q: &PersonQuery,
    ) -> Result<(Vec<PhotoRow>, u32)> {
        let conn = self.conn();
        require_person(&conn, event, person)?;
        let spots = spots(
            &conn,
            "f.event_id = ?2 AND f.photo_id IN (SELECT g.photo_id FROM faces g WHERE g.person_id = ?1)",
            [person, event],
            bg_face_ratio,
        )?;
        let kept: HashSet<PhotoId> = spots
            .iter()
            .filter(|(_, spots)| {
                let holds = spots
                    .iter()
                    .any(|s| s.person == Some(person) && (s.main || !q.main_only));
                let mains = spots.iter().filter(|s| s.main).count() as u32;
                let group = match q.group {
                    PersonGroupFilter::Any => true,
                    PersonGroupFilter::Alone => mains == 1,
                    PersonGroupFilter::WithOthers => (2..GROUP_MIN_FACES).contains(&mains),
                    PersonGroupFilter::Group => mains >= GROUP_MIN_FACES,
                };
                holds && group && q.with.iter().all(|&w| main_subject(spots, w))
            })
            .map(|(&photo, _)| photo)
            .collect();
        let mut paths: Vec<(String, PhotoId)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT rel_path, id FROM photos WHERE id IN
                         (SELECT g.photo_id FROM faces g WHERE g.person_id = ?1)",
                )
                .db()?;
            let rows = stmt
                .query_map([person], |r| Ok((r.get(0)?, r.get(1)?)))
                .db()?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .db()?
                .into_iter()
                .filter(|(_, id)| kept.contains(id))
                .collect()
        };
        paths.sort();
        let total = paths.len() as u32;
        let page: Vec<PhotoId> = paths
            .into_iter()
            .skip(q.offset as usize)
            .take(q.limit as usize)
            .map(|(_, id)| id)
            .collect();
        Ok((photo_rows(&conn, &page)?, total))
    }

    /// One page of the person's faces, ordered by the photo's `rel_path`, and the total.
    /// `NotFound` for a person of another event.
    pub fn person_faces(
        &self,
        event: EventId,
        person: i64,
        offset: u32,
        limit: u32,
    ) -> Result<(Vec<PersonFace>, u32)> {
        let conn = self.conn();
        require_person(&conn, event, person)?;
        let total: u32 = conn
            .query_row(
                "SELECT COUNT(*) FROM faces WHERE person_id = ?1",
                [person],
                |r| r.get(0),
            )
            .db()?;
        let mut stmt = conn
            .prepare(
                "SELECT f.id, f.photo_id FROM faces f JOIN photos p ON p.id = f.photo_id
                 WHERE f.person_id = ?1 ORDER BY p.rel_path, f.id LIMIT ?2 OFFSET ?3",
            )
            .db()?;
        let rows = stmt
            .query_map(params![person, limit, offset], |r| {
                Ok(PersonFace {
                    face_id: r.get(0)?,
                    photo_id: r.get(1)?,
                })
            })
            .db()?;
        Ok((rows.collect::<rusqlite::Result<_>>().db()?, total))
    }

    /// What a face crop needs: the photo, the box in pixels and the photo's size. `None` for
    /// a face of another event.
    pub fn face_box(
        &self,
        event: EventId,
        face: FaceId,
    ) -> Result<Option<(PhotoId, BBox, u32, u32)>> {
        self.conn()
            .query_row(
                "SELECT f.photo_id, f.x, f.y, f.w, f.h, p.width, p.height
                 FROM faces f JOIN photos p ON p.id = f.photo_id
                 WHERE f.id = ?1 AND f.event_id = ?2",
                [face, event],
                |r| Ok((r.get(0)?, bbox(r, 1)?, r.get(5)?, r.get(6)?)),
            )
            .optional()
            .db()
    }

    // ---- links ----

    /// Shares a person (pinning it) or an accepted family as a link; bumps `people_rev`. A
    /// target of another event is `NotFound`; a family that is not accepted is
    /// `Invalid("family_not_accepted")`.
    pub fn create_link(
        &self,
        event: EventId,
        kind: LinkKind,
        target: i64,
        token: &str,
        now: i64,
    ) -> Result<LinkRow> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let (person, family) = match kind {
            LinkKind::Person => {
                require_person(&tx, event, target)?;
                pin_person(&tx, target)?;
                (Some(target), None)
            }
            LinkKind::Family => {
                let f = get_family(&tx, event, target)?.ok_or(Error::NotFound)?;
                if f.status != FamilyStatus::Accepted {
                    return Err(Error::Invalid("family_not_accepted".into()));
                }
                (None, Some(target))
            }
        };
        tx.execute(
            "INSERT INTO share_links (event_id, token, person_id, family_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![event, token, person, family, now],
        )
        .db()?;
        let id = tx.last_insert_rowid();
        bump_rev(&tx, event)?;
        let row = get_link(&tx, id)?.ok_or(Error::NotFound)?;
        tx.commit().db()?;
        Ok(row)
    }

    /// The event's links in id order, each with its label and the number of guests who came in
    /// through it.
    pub fn list_links(&self, event: EventId) -> Result<Vec<(LinkRow, String, u32)>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {LINK_COLS}, {label},
                     (SELECT COUNT(*) FROM guests g WHERE g.link_id = l.id)
                 FROM share_links l WHERE l.event_id = ?1 ORDER BY l.id",
                label = label_sql()
            ))
            .db()?;
        let rows = stmt
            .query_map([event], |r| Ok((link_from_row(r)?, r.get(7)?, r.get(8)?)))
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }

    /// Revokes a link of the event (the first revocation time is kept). `None` when there is
    /// no such link in the event.
    pub fn revoke_link(&self, event: EventId, link: i64, now: i64) -> Result<Option<LinkRow>> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        let changed = tx
            .execute(
                "UPDATE share_links SET revoked_at = ?3
                 WHERE id = ?1 AND event_id = ?2 AND revoked_at IS NULL",
                params![link, event, now],
            )
            .db()?;
        if changed > 0 {
            bump_exclusion_rev(&tx, event)?;
        }
        let out = get_link(&tx, link)?.filter(|l| l.event_id == event);
        tx.commit().db()?;
        Ok(out)
    }

    /// The event's link with this token, live or not.
    pub fn link_by_token(&self, event: EventId, token: &str) -> Result<Option<LinkRow>> {
        self.conn()
            .query_row(
                &format!("SELECT {LINK_COLS} FROM share_links WHERE event_id = ?1 AND token = ?2"),
                params![event, token],
                link_from_row,
            )
            .optional()
            .db()
    }

    /// Not revoked, and its person still exists or its family still exists and is accepted.
    pub fn link_live(&self, link: i64) -> Result<bool> {
        link_live(&self.conn(), link)
    }

    /// Shared photos in which the link's person (or any member of its family) is a main
    /// subject, by `rel_path`. Empty for a link that is not live.
    pub fn link_photo_ids(&self, link: i64, bg_face_ratio: f32) -> Result<Vec<PhotoId>> {
        let conn = self.conn();
        if !link_live(&conn, link)? {
            return Ok(Vec::new());
        }
        let Some(row) = get_link(&conn, link)? else {
            return Ok(Vec::new());
        };
        let (people_sql, target) = match (row.person_id, row.family_id) {
            (Some(p), _) => ("SELECT ?1", p),
            (None, Some(f)) => (
                "SELECT person_id FROM family_members WHERE family_id = ?1",
                f,
            ),
            (None, None) => return Ok(Vec::new()),
        };
        subject_photos(&conn, row.event_id, people_sql, target, bg_face_ratio)
    }

    pub fn has_selfie_families(&self, event: EventId) -> Result<bool> {
        self.conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM families
             WHERE event_id=?1 AND status='accepted' AND selfie_access=1)",
                [event],
                |r| r.get(0),
            )
            .db()
    }

    pub fn matched_family_photos(
        &self,
        event: EventId,
        faces: &[FaceId],
        bg_face_ratio: f32,
    ) -> Result<Vec<PhotoId>> {
        let conn = self.conn();
        let mut person = None;
        {
            let mut lookup = conn
                .prepare_cached(&format!(
                    "SELECT f.person_id FROM faces f JOIN photos ON photos.id=f.photo_id
                 JOIN persons p ON p.id=f.person_id WHERE f.id=?1 AND f.event_id=?2
                 AND p.event_id=?2 AND photos.event_id=?2 AND NOT p.hidden AND NOT {IS_EXCLUDED}"
                ))
                .db()?;
            for face in faces {
                let found: Option<i64> = lookup
                    .query_row([*face, event], |row| row.get(0))
                    .optional()
                    .db()?;
                if found.is_none() || (person.is_some() && person != found) {
                    return Ok(vec![]);
                }
                person = found;
            }
        }
        let Some(person) = person else {
            return Ok(vec![]);
        };
        let people_sql = "SELECT member.person_id FROM family_members mine
            JOIN families fam ON fam.id=mine.family_id
            JOIN family_members member ON member.family_id=fam.id
            WHERE mine.person_id=?1 AND fam.status='accepted' AND fam.selfie_access=1";
        subject_photos(&conn, event, people_sql, person, bg_face_ratio)
    }

    pub fn save_family(
        &self,
        event: EventId,
        id: Option<i64>,
        name: &str,
        members: &[i64],
        selfie_access: bool,
        now: i64,
    ) -> Result<FamilySummary> {
        let mut conn = self.conn();
        let tx = conn.transaction().db()?;
        if members.len() < 2 || members.iter().collect::<HashSet<_>>().len() != members.len() {
            return Err(Error::Invalid("family_members".into()));
        }
        for &person in members {
            if require_person(&tx, event, person)?.hidden {
                return Err(Error::Invalid("family_members".into()));
            }
        }
        let family = if let Some(id) = id {
            let changed = tx
                .execute(
                    "UPDATE families SET name=?3, selfie_access=?4
                 WHERE event_id=?1 AND id=?2 AND status='accepted'",
                    params![event, id, name, selfie_access],
                )
                .db()?;
            if changed != 1 {
                return Err(Error::NotFound);
            }
            tx.execute("DELETE FROM family_members WHERE family_id=?1", [id])
                .db()?;
            id
        } else {
            tx.execute(
                "INSERT INTO families(event_id,name,status,selfie_access,created_at)
                 VALUES (?1,?2,'accepted',?3,?4)",
                params![event, name, selfie_access, now],
            )
            .db()?;
            tx.last_insert_rowid()
        };
        for &person in members {
            pin_person(&tx, person)?;
            tx.execute(
                "INSERT INTO family_members(family_id,person_id) VALUES(?1,?2)",
                [family, person],
            )
            .db()?;
        }
        bump_rev(&tx, event)?;
        bump_exclusion_rev(&tx, event)?;
        let out = get_family(&tx, event, family)?.ok_or(Error::NotFound)?;
        tx.commit().db()?;
        Ok(out)
    }

    /// A person link's label is the person's name or "Photos picked for you"; a family link's
    /// is the family's name or "Family photos". `None` for an unknown link.
    pub fn link_label(&self, link: i64) -> Result<Option<String>> {
        self.conn()
            .query_row(
                &format!("SELECT {} FROM share_links l WHERE l.id = ?1", label_sql()),
                [link],
                |r| r.get(0),
            )
            .optional()
            .db()
    }

    // ---- guests ----

    /// Removes (`not_me`) or restores a photo in the guest's own matches. Stores the photo id
    /// only; the caller checks the guest may open the photo.
    pub fn set_not_me(&self, guest: GuestId, photo: PhotoId, not_me: bool) -> Result<()> {
        let sql = if not_me {
            "INSERT OR IGNORE INTO guest_not_me (guest_id, photo_id) VALUES (?1, ?2)"
        } else {
            "DELETE FROM guest_not_me WHERE guest_id = ?1 AND photo_id = ?2"
        };
        self.conn().execute(sql, [guest, photo]).db()?;
        Ok(())
    }

    /// The photos the guest marked "Not me".
    pub fn not_me_ids(&self, guest: GuestId) -> Result<HashSet<PhotoId>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT photo_id FROM guest_not_me WHERE guest_id = ?1")
            .db()?;
        let rows = stmt.query_map([guest], |r| r.get(0)).db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NewEvent, NewFace, NewPhoto};

    /// A person deleted by any path takes its links with it.
    #[test]
    fn deleting_the_person_kills_the_link() {
        let s = Store::open_in_memory().unwrap();
        let ev = s
            .create_event(NewEvent {
                slug: "e".into(),
                name: "E".into(),
                photo_dir: "C:/e".into(),
                password_hash: "h".into(),
                created_at: 1,
            })
            .unwrap()
            .id;
        let (_, faces) = s
            .insert_photo(
                NewPhoto {
                    event_id: ev,
                    rel_path: "a.jpg".into(),
                    width: 100,
                    height: 100,
                    ..Default::default()
                },
                &[NewFace {
                    bbox: BBox {
                        x: 0.0,
                        y: 0.0,
                        w: 50.0,
                        h: 50.0,
                    },
                    det_score: 0.9,
                    embedding: vec![1.0, 0.0],
                    signals: None,
                }],
            )
            .unwrap();
        let ids = s
            .apply_grouping(
                ev,
                0,
                faces[0],
                &[GroupWrite {
                    person: None,
                    faces: faces.clone(),
                }],
                &[],
                &[],
                1,
            )
            .unwrap()
            .unwrap();
        let link = s
            .create_link(ev, LinkKind::Person, ids[0], "tok", 1)
            .unwrap();
        assert!(s.link_live(link.id).unwrap());
        assert_eq!(s.link_photo_ids(link.id, 0.33).unwrap().len(), 1);
        s.conn()
            .execute("DELETE FROM persons WHERE id = ?1", [ids[0]])
            .unwrap();
        assert!(!s.link_live(link.id).unwrap());
        assert!(s.link_photo_ids(link.id, 0.33).unwrap().is_empty());
        assert_eq!(s.link_label(link.id).unwrap(), None);
    }

    /// An event with three people of one face each; returns the store, the event, the faces
    /// and the people's ids.
    fn three_people() -> (Store, EventId, Vec<FaceId>, Vec<i64>) {
        let s = Store::open_in_memory().unwrap();
        let ev = s
            .create_event(NewEvent {
                slug: "f".into(),
                name: "F".into(),
                photo_dir: "C:/f".into(),
                password_hash: "h".into(),
                created_at: 1,
            })
            .unwrap()
            .id;
        let face = |x: f32, dim: usize| {
            let mut embedding = vec![0.0; 3];
            embedding[dim] = 1.0;
            NewFace {
                bbox: BBox {
                    x,
                    y: 0.0,
                    w: 50.0,
                    h: 50.0,
                },
                det_score: 0.9,
                embedding,
                signals: None,
            }
        };
        let (_, faces) = s
            .insert_photo(
                NewPhoto {
                    event_id: ev,
                    rel_path: "abc.jpg".into(),
                    width: 400,
                    height: 100,
                    ..Default::default()
                },
                &[face(0.0, 0), face(100.0, 1), face(200.0, 2)],
            )
            .unwrap();
        let ids = regroup(&s, ev, &faces, &[], &[], 1);
        (s, ev, faces, ids)
    }

    /// Regroups the three one-face people (kept when `people` is given) with these families.
    fn regroup(
        s: &Store,
        ev: EventId,
        faces: &[FaceId],
        people: &[i64],
        families: &[Vec<usize>],
        now: i64,
    ) -> Vec<i64> {
        let rev = s.get_event(ev).unwrap().unwrap().people_rev;
        let groups: Vec<GroupWrite> = faces
            .iter()
            .enumerate()
            .map(|(i, &f)| GroupWrite {
                person: people.get(i).copied(),
                faces: vec![f],
            })
            .collect();
        s.apply_grouping(ev, rev, faces[2], &groups, &[], families, now)
            .unwrap()
            .expect("fresh revision")
    }

    fn family_row(s: &Store, id: i64) -> Option<(String, i64)> {
        s.conn()
            .query_row(
                "SELECT status, created_at FROM families WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .unwrap()
    }

    fn member_rows(s: &Store, family: i64) -> i64 {
        s.conn()
            .query_row(
                "SELECT COUNT(*) FROM family_members WHERE family_id = ?1",
                [family],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// A regroup that suggests the same set again keeps its row, so a page showing it can
    /// still act on it.
    #[test]
    fn a_resuggested_family_keeps_its_id() {
        let (s, ev, faces, people) = three_people();
        regroup(&s, ev, &faces, &people, &[vec![0, 1]], 5);
        let before = s.list_families(ev).unwrap();
        assert_eq!(before.len(), 1);
        let id = before[0].id;

        // Same set, given in another order, alongside a new one.
        regroup(&s, ev, &faces, &people, &[vec![1, 0], vec![1, 2]], 9);
        let after = s.list_families(ev).unwrap();
        assert_eq!(after.len(), 2);
        let kept = after.iter().find(|f| f.id == id).expect("same id");
        assert_eq!(kept.person_ids, vec![people[0], people[1]]);
        assert_eq!(kept.status, FamilyStatus::Suggested);
        assert_eq!(family_row(&s, id), Some(("suggested".into(), 5)));
        assert_eq!(member_rows(&s, id), 2);
        let new = after.iter().find(|f| f.id != id).unwrap();
        assert_eq!(new.person_ids, vec![people[1], people[2]]);
        assert_eq!(family_row(&s, new.id).unwrap().1, 9);
    }

    /// A suggested set the regroup no longer suggests goes, members and all.
    #[test]
    fn a_family_no_longer_suggested_is_removed() {
        let (s, ev, faces, people) = three_people();
        regroup(&s, ev, &faces, &people, &[vec![0, 1], vec![1, 2]], 5);
        let fams = s.list_families(ev).unwrap();
        let gone = fams.iter().find(|f| f.person_ids == [people[0], people[1]]);
        let gone = gone.unwrap().id;
        let stays = fams.iter().find(|f| f.id != gone).unwrap().id;
        // A decided set is never suggested again and is not touched.
        s.patch_family(
            ev,
            stays,
            &FamilyPatch {
                status: Some(FamilyStatus::Dismissed),
                name: None,
            },
        )
        .unwrap();

        regroup(&s, ev, &faces, &people, &[vec![1, 2]], 9);
        assert_eq!(family_row(&s, gone), None);
        assert_eq!(member_rows(&s, gone), 0);
        let left = s.list_families(ev).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, stays);
        assert_eq!(left[0].status, FamilyStatus::Dismissed);
        assert_eq!(member_rows(&s, stays), 2);

        regroup(&s, ev, &faces, &people, &[], 12);
        assert!(s.list_families(ev).unwrap().iter().all(|f| f.id == stays));
    }
}
