//! The access log: paged JSON and a CSV export.

use axum::extract::{Json, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use pf_core::api::{LogEntry, LogKind, LogPage, LogPeoplePage, LogPerson};
use pf_core::types::{EventId, GuestId};
use pf_services::device_label;
use pf_store::{LogFilter, LogPersonRow, LogRow};
use serde::Deserialize;

use super::ApiQuery;
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

const LOG_DEFAULT: u32 = 100;
const LOG_MAX: u32 = 500;
const CSV_HEADER: [&str; 10] = [
    "time", "event", "guest", "phone", "email", "kind", "detail", "ip", "country", "device",
];

/// The filters every log route takes (see [`LogFilter`]), and the page the paged ones return.
#[derive(Deserialize)]
pub(crate) struct LogQuery {
    event_id: Option<EventId>,
    guest_id: Option<GuestId>,
    person: Option<GuestId>,
    kind: Option<LogKind>,
    #[serde(default)]
    hide_failed: bool,
    q: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

impl LogQuery {
    /// Every matching row.
    fn filter(self) -> LogFilter {
        LogFilter {
            event_id: self.event_id,
            guest_id: self.guest_id,
            person: self.person,
            kind: self.kind,
            hide_failed: self.hide_failed,
            search: self.q,
            offset: 0,
            limit: 0,
        }
    }

    fn page(self) -> Page {
        let offset = self.offset.unwrap_or(0);
        let limit = self.limit.unwrap_or(LOG_DEFAULT).clamp(1, LOG_MAX);
        // One extra row tells whether there is a next page.
        let filter = LogFilter {
            offset,
            limit: limit + 1,
            ..self.filter()
        };
        Page { filter, limit }
    }
}

struct Page {
    filter: LogFilter,
    limit: u32,
}

/// Drops the extra row of a [`Page`]; returns where the next page starts, if there is one.
fn cut_page<T>(rows: &mut Vec<T>, offset: u32, limit: u32) -> Option<u32> {
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    more.then(|| offset.saturating_add(limit))
}

fn entry(r: LogRow) -> LogEntry {
    LogEntry {
        id: r.id,
        ts: r.ts,
        event_id: r.event_id,
        event_name: r.event_name,
        guest_id: r.guest_id,
        guest_name: r.guest_name,
        phone: r.contact.phone,
        email: r.contact.email,
        kind: r.kind,
        detail: r.detail,
        ip: r.ip,
        country: r.country,
        device: device_label(r.user_agent.as_deref().unwrap_or("")),
    }
}

fn person(r: LogPersonRow) -> LogPerson {
    LogPerson {
        event_id: r.event_id,
        event_name: r.event_name,
        guest_id: r.guest_id,
        name: r.name,
        phone: r.contact.phone,
        email: r.contact.email,
        last_ts: r.last_ts,
        entries: r.entries,
    }
}

/// `GET /log?event_id&guest_id&person&kind&hide_failed&q&offset&limit`: newest first; `limit` 100 by default, at most 500.
pub(crate) async fn page(
    _: AdminSession,
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LogQuery>,
) -> ApiResult<Json<LogPage>> {
    let Page { filter, limit } = q.page();
    let offset = filter.offset;
    let mut rows = db(&state, move |s| s.query_log(&filter)).await?;
    Ok(Json(LogPage {
        next_offset: cut_page(&mut rows, offset, limit),
        items: rows.into_iter().map(entry).collect(),
    }))
}

/// `GET /log/people` with the query of `GET /log`: who the matching entries belong to, most
/// recently active first.
pub(crate) async fn people(
    _: AdminSession,
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LogQuery>,
) -> ApiResult<Json<LogPeoplePage>> {
    let Page { filter, limit } = q.page();
    let offset = filter.offset;
    let mut rows = db(&state, move |s| s.query_log_people(&filter)).await?;
    Ok(Json(LogPeoplePage {
        next_offset: cut_page(&mut rows, offset, limit),
        items: rows.into_iter().map(person).collect(),
    }))
}

/// `GET /log.csv` with the filters of `GET /log`: every matching row, newest first.
pub(crate) async fn csv(
    _: AdminSession,
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LogQuery>,
) -> ApiResult<Response> {
    let filter = q.filter();
    let rows = db(&state, move |s| s.query_log(&filter)).await?;
    let body = tokio::task::spawn_blocking(move || to_csv(rows))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"photofinder-log.csv\"",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response())
}

/// UTF-8 byte order mark: without it Excel on Windows reads the file as the local code page
/// and garbles non-ASCII guest names.
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

fn to_csv(rows: Vec<LogRow>) -> Result<Vec<u8>, csv::Error> {
    let mut w = csv::Writer::from_writer(UTF8_BOM.to_vec());
    w.write_record(CSV_HEADER)?;
    for r in rows {
        let e = entry(r);
        let kind = serde_json::to_value(e.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        w.write_record([
            rfc3339_utc(e.ts),
            cell(&e.event_name),
            cell(e.guest_name.as_deref().unwrap_or("")),
            cell(e.phone.as_deref().unwrap_or("")),
            cell(e.email.as_deref().unwrap_or("")),
            kind,
            cell(&e.detail.to_string()),
            cell(e.ip.as_deref().unwrap_or("")),
            cell(e.country.as_deref().unwrap_or("")),
            cell(&e.device),
        ])?;
    }
    w.into_inner().map_err(|e| csv::Error::from(e.into_error()))
}

/// Guest names, phones and emails are typed by guests: a leading `=`, `+`, `-`, `@`, tab or CR would
/// make a spreadsheet treat the cell as a formula, so such cells get a leading `'`.
fn cell(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

/// Unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
fn rfc3339_utc(ts: i64) -> String {
    match time::OffsetDateTime::from_unix_timestamp(ts) {
        Ok(t) => format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            t.year(),
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute(),
            t.second()
        ),
        Err(_) => ts.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_and_formula_cells() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(1_733_443_200), "2024-12-06T00:00:00Z");
        assert_eq!(rfc3339_utc(1_733_486_405), "2024-12-06T12:00:05Z");
        assert_eq!(cell("=1+1"), "'=1+1");
        assert_eq!(cell("+91 98"), "'+91 98");
        assert_eq!(cell("-x"), "'-x");
        assert_eq!(cell("@me"), "'@me");
        assert_eq!(cell("Ann"), "Ann");
        assert_eq!(cell(""), "");
    }
}
