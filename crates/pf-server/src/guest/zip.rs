//! `POST /zip`: the selected photos as one streamed, stored (uncompressed) zip64 archive.
//!
//! A producer task writes the archive into a `tokio::io::duplex` pipe whose read half is the
//! response body, so memory stays at one pipe buffer however large the download. When the
//! client goes away the body (and the read half) is dropped, the next pipe write fails and the
//! producer stops reading files. Originals that cannot be opened are skipped and listed in a
//! final `MISSING.txt`.
//!
//! The guest page submits this route as a plain HTML form, so refusals are shown to browsers
//! (`Accept: text/html`) as a short HTML page instead of JSON.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::SystemTime;

use async_zip::base::write::ZipFileWriter;
use async_zip::{Compression, ZipDateTimeBuilder, ZipEntryBuilder};
use axum::Form;
use axum::body::Body;
use axum::extract::rejection::FormRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use pf_core::api::{DownloadMode, LogKind};
use pf_core::types::PhotoId;
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio_util::compat::FuturesAsyncWriteCompatExt;
use tokio_util::io::ReaderStream;

use super::images::downloads_disabled;
use super::{SlugPath, invalid, log, log_entry, may_open, original_path, with_jpg_ext};
use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

/// Pipe and read buffer size.
const CHUNK: usize = 64 * 1024;

#[derive(Deserialize)]
pub(super) struct ZipForm {
    #[serde(default)]
    ids: String,
}

/// One archive entry: its name and the file to copy (`None` when the path is unusable).
struct Item {
    name: String,
    rel_path: String,
    source: Option<PathBuf>,
}

pub(super) async fn zip(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    headers: HeaderMap,
    session: Result<GuestSession, ApiError>,
    client: ClientInfo,
    form: Result<Form<ZipForm>, FormRejection>,
) -> Response {
    let result = match session {
        Ok(session) => start(state, session, client, form).await,
        Err(e) => Err(e),
    };
    match result {
        Ok(resp) => resp,
        Err(e) if wants_html(&headers) => html_error(&slug, &e),
        Err(e) => e.into_response(),
    }
}

async fn start(
    state: AppState,
    session: GuestSession,
    client: ClientInfo,
    form: Result<Form<ZipForm>, FormRejection>,
) -> ApiResult<Response> {
    let mode = session.event.download_mode;
    if mode == DownloadMode::None {
        return Err(downloads_disabled());
    }
    let Form(form) = form.map_err(|_| invalid("Choose the photos to download."))?;
    let requested = parse_ids(&form.ids);

    // Ids of other events and unknown ids drop out here; the allowed set does the rest.
    let event_id = session.event.id;
    let photos = db(&state, move |s| {
        let known: HashSet<PhotoId> = s.list_photo_ids(event_id)?.into_iter().collect();
        let ids: Vec<PhotoId> = requested
            .into_iter()
            .filter(|id| known.contains(id))
            .collect();
        s.get_photos_by_ids(event_id, &ids)
    })
    .await?;
    let photos: Vec<_> = photos
        .into_iter()
        .filter(|p| may_open(&state, &session, p.id))
        .collect();

    let mut names = HashSet::new();
    let items: Vec<Item> = photos
        .into_iter()
        .map(|p| {
            let (name, source) = match mode {
                DownloadMode::Previews => {
                    let (_, preview) =
                        pf_indexer::cache_paths(&state.cache_dir(), p.event_id, p.id);
                    (with_jpg_ext(&p.rel_path), Some(preview))
                }
                _ => (
                    p.rel_path.clone(),
                    original_path(&session.event, &p.rel_path),
                ),
            };
            // Two photos can share a preview name (`a.png`, `a.jpg`): keep entries unique.
            let name = if names.insert(name.clone()) {
                name
            } else {
                let seg = name.rfind('/').map_or(0, |i| i + 1);
                let unique = match name[seg..].rfind('.') {
                    Some(dot) if dot > 0 => {
                        let (stem, ext) = name.split_at(seg + dot);
                        format!("{stem}-{}{ext}", p.id)
                    }
                    _ => format!("{name}-{}", p.id),
                };
                names.insert(unique.clone());
                unique
            };
            Item {
                name,
                rel_path: p.rel_path,
                source,
            }
        })
        .collect();

    let detail = json!({ "count": items.len(), "mode": mode });
    let entry = log_entry(
        event_id,
        Some(session.guest.id),
        LogKind::Zip,
        detail,
        &client,
    );
    log(&state, entry).await;

    let (writer, reader) = tokio::io::duplex(CHUNK);
    tokio::spawn(async move {
        #[cfg(test)]
        let _active = Active::new();
        if let Err(e) = produce(writer, items).await {
            tracing::debug!("zip stream ended early: {e}");
        }
    });

    let filename = format!("{}-photos.zip", session.event.slug);
    let mut resp = Response::new(Body::from_stream(ReaderStream::with_capacity(
        reader, CHUNK,
    )));
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    if let Ok(v) = HeaderValue::from_str(&super::attachment(&filename)) {
        headers.insert(header::CONTENT_DISPOSITION, v);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

/// Comma-separated ids; anything unparseable is ignored, duplicates are dropped.
fn parse_ids(raw: &str) -> Vec<PhotoId> {
    let mut seen = HashSet::new();
    raw.split(',')
        .filter_map(|s| s.trim().parse::<PhotoId>().ok())
        .filter(|id| seen.insert(*id))
        .collect()
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Writes the archive into the pipe. Returns early (with the error) when the pipe closes.
async fn produce(pipe: DuplexStream, items: Vec<Item>) -> Result<(), BoxError> {
    let mut zip = ZipFileWriter::with_tokio(pipe);
    let mut missing = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    for item in items {
        let file = match &item.source {
            Some(path) => open_regular(path).await,
            None => None,
        };
        let Some((mut file, modified)) = file else {
            missing.push(item.rel_path);
            continue;
        };
        let mut entry = ZipEntryBuilder::new(item.name.into(), Compression::Stored);
        if let Some(date) = modified.and_then(zip_date) {
            entry = entry.last_modification_date(date);
        }
        let mut out = zip.write_entry_stream(entry).await?.compat_write();
        loop {
            let n = match file.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    #[cfg(test)]
                    FILE_BYTES_READ.fetch_add(n as u64, std::sync::atomic::Ordering::SeqCst);
                    n
                }
                Err(e) => {
                    // Keep the archive valid; the entry is cut short and listed as missing.
                    missing.push(format!("{} (read error: {e})", item.rel_path));
                    break;
                }
            };
            out.write_all(&buf[..n]).await?;
        }
        out.into_inner().close().await?;
    }
    if !missing.is_empty() {
        let mut text = String::from(
            "These photos could not be read when the download was made (moved or deleted):\r\n",
        );
        for rel in &missing {
            text.push_str(rel);
            text.push_str("\r\n");
        }
        let entry = ZipEntryBuilder::new("MISSING.txt".to_string().into(), Compression::Stored);
        let mut out = zip.write_entry_stream(entry).await?.compat_write();
        out.write_all(text.as_bytes()).await?;
        out.into_inner().close().await?;
    }
    let mut pipe = zip.close().await?.into_inner();
    pipe.shutdown().await?;
    Ok(())
}

/// Opens `path` if it is a regular file; also returns its modification time.
async fn open_regular(path: &std::path::Path) -> Option<(tokio::fs::File, Option<SystemTime>)> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let meta = file.metadata().await.ok()?;
    meta.is_file().then(|| (file, meta.modified().ok()))
}

/// The file time as a zip (DOS) date, in UTC; `None` before 1980.
fn zip_date(t: SystemTime) -> Option<async_zip::ZipDateTime> {
    let dt = time::OffsetDateTime::from(t);
    (1980..=2107).contains(&dt.year()).then(|| {
        ZipDateTimeBuilder::new()
            .year(dt.year())
            .month(u32::from(u8::from(dt.month())))
            .day(u32::from(dt.day()))
            .hour(u32::from(dt.hour()))
            .minute(u32::from(dt.minute()))
            .second(u32::from(dt.second()))
            .build()
    })
}

fn wants_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/html"))
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The refusal as a small page with a link back to the gallery; same status code.
fn html_error(slug: &str, e: &ApiError) -> Response {
    let mut back = String::from("/e/");
    for b in slug.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            back.push(char::from(b));
        } else {
            back.push_str(&format!("%{b:02X}"));
        }
    }
    back.push('/');
    let page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Download unavailable</title></head>\
         <body style=\"font-family:system-ui,sans-serif;max-width:32rem;margin:3rem auto;padding:0 1rem;line-height:1.5\">\
         <h1 style=\"font-size:1.25rem\">Download unavailable</h1><p>{}</p>\
         <p><a href=\"{}\">Back to the photos</a></p></body></html>\n",
        escape_html(e.message()),
        escape_html(&back),
    );
    let mut resp = (e.status(), page).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// Number of zip producers still running (tests check that a dropped download stops its
/// producer).
#[cfg(test)]
pub(super) static ACTIVE_PRODUCERS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Bytes read from photo files by all zip producers (tests check that a dropped download
/// stops reading).
#[cfg(test)]
pub(super) static FILE_BYTES_READ: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
struct Active;

#[cfg(test)]
impl Active {
    fn new() -> Self {
        ACTIVE_PRODUCERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Active
    }
}

#[cfg(test)]
impl Drop for Active {
    fn drop(&mut self) {
        ACTIVE_PRODUCERS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn ids_are_parsed_leniently() {
        assert_eq!(parse_ids("3, 1,x,,3,-2,1"), vec![3, 1, -2]);
        assert!(parse_ids("").is_empty());
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(
            escape_html("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }
}
