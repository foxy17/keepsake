//! The guest access log.

use pf_core::Result;
use rusqlite::params;

use crate::{
    DbResultExt, LogFilter, LogRow, NewLogEntry, Store, bad_column, log_kind_str, parse_log_kind,
};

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

    /// Log rows matching the filter, newest first (`ts DESC, id DESC`). `limit == 0` = no limit.
    pub fn query_log(&self, f: &LogFilter) -> Result<Vec<LogRow>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT a.id, a.ts, a.event_id, e.name, a.guest_id, g.name, g.contact, a.kind,
                        a.detail, a.ip, a.country,
                        CASE WHEN a.user_agent = '' THEN g.user_agent ELSE a.user_agent END
                 FROM access_log a
                 JOIN events e ON e.id = a.event_id
                 LEFT JOIN guests g ON g.id = a.guest_id
                 WHERE (?1 IS NULL OR a.event_id = ?1) AND (?2 IS NULL OR a.guest_id = ?2)
                 ORDER BY a.ts DESC, a.id DESC
                 LIMIT ?3 OFFSET ?4",
            )
            .db()?;
        let limit: i64 = if f.limit == 0 { -1 } else { i64::from(f.limit) };
        let rows = stmt
            .query_map(params![f.event_id, f.guest_id, limit, f.offset], |r| {
                let kind: String = r.get(7)?;
                let detail: String = r.get(8)?;
                Ok(LogRow {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    event_id: r.get(2)?,
                    event_name: r.get(3)?,
                    guest_id: r.get(4)?,
                    guest_name: r.get(5)?,
                    contact: r.get(6)?,
                    kind: parse_log_kind(&kind)
                        .ok_or_else(|| bad_column(7, format!("unknown log kind {kind:?}")))?,
                    detail: serde_json::from_str(&detail)
                        .map_err(|e| bad_column(8, format!("bad log detail: {e}")))?,
                    ip: r.get(9)?,
                    country: r.get(10)?,
                    user_agent: r.get(11)?,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()
    }
}
