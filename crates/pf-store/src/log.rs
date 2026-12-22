//! The guest access log: writing entries, and reading them one by one or grouped by person.

use pf_core::Result;
use rusqlite::{Row, ToSql, named_params, params};

use crate::{
    Contact, DbResultExt, LogFilter, LogPersonRow, LogRow, NewLogEntry, Store, bad_column,
    log_kind_str, parse_log_kind, text,
};

/// The rows of `access_log a` a [`LogFilter`] selects; its parameters are bound by
/// [`with_filter`]. Guests are matched in subqueries, once per guest rather than once per entry.
const MATCHES: &str = "
    (:event IS NULL OR a.event_id = :event)
    AND (:guest IS NULL OR a.guest_id = :guest)
    AND (:kind IS NULL OR a.kind = :kind)
    AND (NOT :hide_failed OR a.kind <> 'enter_failed')
    AND (:person IS NULL OR a.guest_id IN (
        SELECT g.id FROM guests g JOIN guests p ON p.id = :person
        WHERE g.event_id = p.event_id AND fold(g.name) = fold(p.name)
          AND digits(g.phone) IS digits(p.phone) AND fold(g.email) IS fold(p.email)))
    AND (:search IS NULL
        OR a.guest_id IN (
            SELECT id FROM guests
            WHERE instr(fold(name), :search) OR instr(fold(email), :search)
               OR instr(digits(phone), :digits))
        OR (a.guest_id IS NULL AND instr(fold(json_extract(a.detail, '$.name')), :search)))";

/// Runs `query` with the parameters of [`MATCHES`] and of `LIMIT :limit OFFSET :offset`.
fn with_filter<T>(f: &LogFilter, query: impl FnOnce(&[(&str, &dyn ToSql)]) -> T) -> T {
    let search = f
        .search
        .as_deref()
        .map(text::fold)
        .filter(|s| !s.is_empty());
    let digits = search.as_deref().and_then(text::phone_search);
    let limit: i64 = if f.limit == 0 { -1 } else { i64::from(f.limit) };
    query(named_params! {
        ":event": f.event_id,
        ":guest": f.guest_id,
        ":person": f.person,
        ":kind": f.kind.map(log_kind_str),
        ":hide_failed": f.hide_failed,
        ":search": search,
        ":digits": digits,
        ":limit": limit,
        ":offset": f.offset,
    })
}

fn log_from_row(r: &Row<'_>) -> rusqlite::Result<LogRow> {
    let kind: String = r.get(7)?;
    let detail: String = r.get(8)?;
    Ok(LogRow {
        id: r.get(0)?,
        ts: r.get(1)?,
        event_id: r.get(2)?,
        event_name: r.get(3)?,
        guest_id: r.get(4)?,
        guest_name: r.get(5)?,
        contact: Contact {
            phone: r.get(6)?,
            email: r.get(12)?,
        },
        kind: parse_log_kind(&kind)
            .ok_or_else(|| bad_column(7, format!("unknown log kind {kind:?}")))?,
        detail: serde_json::from_str(&detail)
            .map_err(|e| bad_column(8, format!("bad log detail: {e}")))?,
        ip: r.get(9)?,
        country: r.get(10)?,
        user_agent: r.get(11)?,
    })
}

impl Store {
    pub fn log_access(&self, e: NewLogEntry) -> Result<()> {
        // An empty marker reuses the immutable guest user agent. NULL still means absent.
        self.conn()
            .execute(
                "INSERT INTO access_log (ts, event_id, guest_id, kind, detail, ip, country, user_agent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7,
                    CASE WHEN ?8 = (SELECT user_agent FROM guests WHERE id = ?3)
                         THEN '' ELSE ?8 END)",
                params![
                    e.ts,
                    e.event_id,
                    e.guest_id,
                    log_kind_str(e.kind),
                    e.detail.to_string(),
                    e.ip,
                    e.country,
                    e.user_agent
                ],
            )
            .db()?;
        Ok(())
    }

    /// Log rows matching the filter, newest first (`ts DESC, id DESC`).
    pub fn query_log(&self, f: &LogFilter) -> Result<Vec<LogRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT a.id, a.ts, a.event_id, e.name, a.guest_id, g.name, g.phone, a.kind,
                        a.detail, a.ip, a.country,
                        CASE WHEN a.user_agent = '' THEN g.user_agent ELSE a.user_agent END,
                        g.email
                 FROM access_log a
                 JOIN events e ON e.id = a.event_id
                 LEFT JOIN guests g ON g.id = a.guest_id
                 WHERE {MATCHES}
                 ORDER BY a.ts DESC, a.id DESC
                 LIMIT :limit OFFSET :offset"
            ))
            .db()?;
        with_filter(f, |params| {
            stmt.query_map(params, log_from_row)
                .db()?
                .collect::<rusqlite::Result<_>>()
                .db()
        })
    }

    /// The people behind the rows matching the filter, most recently active first. Guests of an
    /// event with the same name, phone and email are one person, shown as in their latest
    /// matching entry; the event's failed passwords are one row without a guest.
    pub fn query_log_people(&self, f: &LogFilter) -> Result<Vec<LogPersonRow>> {
        let conn = self.conn();
        // With a single `MAX`, SQLite takes the bare columns from the row that holds it.
        let mut stmt = conn
            .prepare(&format!(
                "WITH per_guest AS (
                     SELECT a.event_id, a.guest_id, MAX(a.ts) AS last_ts, COUNT(*) AS entries
                     FROM access_log a WHERE {MATCHES}
                     GROUP BY a.event_id, a.guest_id)
                 SELECT p.event_id, e.name, g.id, g.name, g.phone, g.email,
                        MAX(p.last_ts) AS last_ts, SUM(p.entries)
                 FROM per_guest p
                 JOIN events e ON e.id = p.event_id
                 LEFT JOIN guests g ON g.id = p.guest_id
                 GROUP BY p.event_id, fold(g.name), digits(g.phone), fold(g.email)
                 ORDER BY last_ts DESC, p.event_id, g.id DESC
                 LIMIT :limit OFFSET :offset"
            ))
            .db()?;
        with_filter(f, |params| {
            stmt.query_map(params, |r| {
                Ok(LogPersonRow {
                    event_id: r.get(0)?,
                    event_name: r.get(1)?,
                    guest_id: r.get(2)?,
                    name: r.get(3)?,
                    contact: Contact {
                        phone: r.get(4)?,
                        email: r.get(5)?,
                    },
                    last_ts: r.get(6)?,
                    entries: r.get(7)?,
                })
            })
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
        })
    }
}
