//! `POST /zip`: the selected photos as one streamed, stored (uncompressed) zip archive
//! (zip64 only where an entry or the archive passes 4 GiB; see [`writer`]).
//!
//! A producer task writes the archive into a `tokio::io::duplex` pipe whose read half is the
//! response body, so memory stays at one pipe buffer however large the download. When the
//! client goes away the body (and the read half) is dropped, the next pipe write fails and the
//! producer stops reading files. If the producer fails any other way, the body ends with an
//! error, so the transfer aborts visibly instead of looking complete. Originals that cannot be
//! opened are skipped and listed in a final `MISSING.txt`.
//!
//! The guest page submits this route as a plain HTML form, so refusals are shown to browsers
//! (`Accept: text/html`) as a short HTML page instead of JSON.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::SystemTime;

use axum::Form;
use axum::body::Body;
use axum::extract::rejection::FormRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use futures_util::StreamExt;
use pf_core::api::{DownloadMode, LogKind};
use pf_core::types::PhotoId;
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncReadExt, DuplexStream};
use tokio::sync::oneshot;
use tokio_util::io::ReaderStream;

use super::images::downloads_disabled;
use super::{
    SlugPath, invalid, is_inside, log, log_entry, may_open, original_path, page_or_json,
    with_jpg_ext,
};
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
    page_or_json(result, &headers, &slug)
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
            // A path that could leave the folder is never used as an entry name either.
            let source = source.filter(|_| is_inside(&name));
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
    let (done_tx, done_rx) = oneshot::channel();
    tokio::spawn(async move {
        #[cfg(test)]
        let _active = Active::new();
        let result = produce(writer, items).await;
        if let Err(e) = &result {
            tracing::debug!("zip stream ended early: {e}");
        }
        let _ = done_tx.send(result);
    });

    let filename = format!("{}-photos.zip", session.event.slug);
    let mut resp = Response::new(zip_body(reader, done_rx));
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

/// The pipe's bytes, then: nothing more if the producer finished, or an error (which makes the
/// server abort the response) if it failed or panicked.
fn zip_body(reader: DuplexStream, done: oneshot::Receiver<std::io::Result<()>>) -> Body {
    let outcome = futures_util::stream::once(async move {
        match done.await {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(Err(e)),
            Err(_) => Some(Err(std::io::Error::other("zip producer stopped"))),
        }
    })
    .filter_map(std::future::ready);
    Body::from_stream(ReaderStream::with_capacity(reader, CHUNK).chain(outcome))
}

/// Comma-separated ids; anything unparseable is ignored, duplicates are dropped.
fn parse_ids(raw: &str) -> Vec<PhotoId> {
    let mut seen = HashSet::new();
    raw.split(',')
        .filter_map(|s| s.trim().parse::<PhotoId>().ok())
        .filter(|id| seen.insert(*id))
        .collect()
}

/// Writes the archive into the pipe. Returns early (with the error) when the pipe closes.
async fn produce(pipe: DuplexStream, items: Vec<Item>) -> std::io::Result<()> {
    let mut zip = writer::ZipWriter::new(pipe);
    let mut missing = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    for item in items {
        let file = match &item.source {
            Some(path) => open_regular(path).await,
            None => None,
        };
        let Some((file, len, modified)) = file else {
            missing.push(item.rel_path);
            continue;
        };
        // Read no more than the size seen at open, so the entry's zip64 decision holds.
        let mut file = file.take(len);
        let mut entry = zip
            .begin_entry(&item.name, modified.map(dos_time), len)
            .await?;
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
            zip.write_data(&mut entry, &buf[..n]).await?;
        }
        zip.finish_entry(entry).await?;
    }
    if !missing.is_empty() {
        let mut text = String::from(
            "These photos could not be read when the download was made (moved or deleted):\r\n",
        );
        for rel in &missing {
            text.push_str(rel);
            text.push_str("\r\n");
        }
        let mut entry = zip
            .begin_entry("MISSING.txt", None, text.len() as u64)
            .await?;
        zip.write_data(&mut entry, text.as_bytes()).await?;
        zip.finish_entry(entry).await?;
    }
    zip.finish().await.map(drop)
}

/// Opens `path` if it is a regular file; also returns its length and modification time.
async fn open_regular(
    path: &std::path::Path,
) -> Option<(tokio::fs::File, u64, Option<SystemTime>)> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let meta = file.metadata().await.ok()?;
    meta.is_file()
        .then(|| (file, meta.len(), meta.modified().ok()))
}

/// The file time as MS-DOS `(time, date)`, in UTC; 1980-01-01 00:00 outside 1980..=2107.
fn dos_time(t: SystemTime) -> (u16, u16) {
    let dt = time::OffsetDateTime::from(t);
    if !(1980..=2107).contains(&dt.year()) {
        return writer::DOS_EPOCH;
    }
    let time =
        (u16::from(dt.hour()) << 11) | (u16::from(dt.minute()) << 5) | (u16::from(dt.second()) / 2);
    let date = (((dt.year() - 1980) as u16) << 9)
        | (u16::from(u8::from(dt.month())) << 5)
        | u16::from(dt.day());
    (time, date)
}

/// A minimal streaming zip writer: Stored entries, UTF-8 names, sizes and CRC in a data
/// descriptor after each entry (general purpose bits 3 and 11), zip64 only where needed.
///
/// Per APPNOTE 6.3: an entry whose expected size reaches 4 GiB carries a zip64 extra field in
/// its local header and an 8-byte-size data descriptor; every other entry has no extra field
/// and a 4-byte-size descriptor. The central directory adds zip64 fields only for values that
/// do not fit 32 bits, and the zip64 end records are written only when the archive needs them.
pub(super) mod writer {
    use tokio::io::{AsyncWrite, AsyncWriteExt};

    const LOCAL_SIG: u32 = 0x0403_4b50;
    const DESCRIPTOR_SIG: u32 = 0x0807_4b50;
    const CENTRAL_SIG: u32 = 0x0201_4b50;
    const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
    const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
    const EOCD_SIG: u32 = 0x0605_4b50;
    /// Data descriptor follows (bit 3) + UTF-8 names (bit 11).
    const FLAGS: u16 = 0x0808;
    const VERSION_DEFAULT: u16 = 20;
    const VERSION_ZIP64: u16 = 45;
    const U32_MAX: u64 = 0xFFFF_FFFF;
    pub const DOS_EPOCH: (u16, u16) = (0, (1 << 5) | 1);

    struct Central {
        name: Vec<u8>,
        dos: (u16, u16),
        crc: u32,
        size: u64,
        offset: u64,
        zip64_local: bool,
    }

    /// An entry being written: its running CRC and size.
    pub struct Entry {
        name: Vec<u8>,
        dos: (u16, u16),
        offset: u64,
        zip64_local: bool,
        crc: u32,
        size: u64,
    }

    pub struct ZipWriter<W> {
        out: W,
        offset: u64,
        entries: Vec<Central>,
    }

    impl<W: AsyncWrite + Unpin> ZipWriter<W> {
        pub fn new(out: W) -> Self {
            Self {
                out,
                offset: 0,
                entries: Vec::new(),
            }
        }

        async fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
            self.out.write_all(bytes).await?;
            self.offset += bytes.len() as u64;
            Ok(())
        }

        /// Writes the local header. `expected_len` decides whether the entry uses zip64.
        pub async fn begin_entry(
            &mut self,
            name: &str,
            dos: Option<(u16, u16)>,
            expected_len: u64,
        ) -> std::io::Result<Entry> {
            let entry = Entry {
                name: name.as_bytes().to_vec(),
                dos: dos.unwrap_or(DOS_EPOCH),
                offset: self.offset,
                zip64_local: expected_len >= U32_MAX,
                crc: 0,
                size: 0,
            };
            let mut h = Vec::with_capacity(30 + entry.name.len() + 20);
            h.extend_from_slice(&LOCAL_SIG.to_le_bytes());
            let version = if entry.zip64_local {
                VERSION_ZIP64
            } else {
                VERSION_DEFAULT
            };
            h.extend_from_slice(&version.to_le_bytes());
            h.extend_from_slice(&FLAGS.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&entry.dos.0.to_le_bytes());
            h.extend_from_slice(&entry.dos.1.to_le_bytes());
            h.extend_from_slice(&0u32.to_le_bytes()); // crc: in the descriptor
            let size_field: u32 = if entry.zip64_local { u32::MAX } else { 0 };
            h.extend_from_slice(&size_field.to_le_bytes()); // compressed size
            h.extend_from_slice(&size_field.to_le_bytes()); // uncompressed size
            h.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            let extra_len: u16 = if entry.zip64_local { 20 } else { 0 };
            h.extend_from_slice(&extra_len.to_le_bytes());
            h.extend_from_slice(&entry.name);
            if entry.zip64_local {
                h.extend_from_slice(&1u16.to_le_bytes()); // zip64 extended information
                h.extend_from_slice(&16u16.to_le_bytes());
                h.extend_from_slice(&0u64.to_le_bytes()); // uncompressed: in the descriptor
                h.extend_from_slice(&0u64.to_le_bytes()); // compressed: in the descriptor
            }
            self.put(&h).await?;
            Ok(entry)
        }

        pub async fn write_data(&mut self, entry: &mut Entry, data: &[u8]) -> std::io::Result<()> {
            entry.crc = crc32_update(entry.crc, data);
            entry.size += data.len() as u64;
            self.put(data).await
        }

        /// Writes the data descriptor.
        pub async fn finish_entry(&mut self, entry: Entry) -> std::io::Result<()> {
            if !entry.zip64_local && entry.size >= U32_MAX {
                return Err(std::io::Error::other("entry grew past 4 GiB"));
            }
            let mut d = Vec::with_capacity(24);
            d.extend_from_slice(&DESCRIPTOR_SIG.to_le_bytes());
            d.extend_from_slice(&entry.crc.to_le_bytes());
            if entry.zip64_local {
                d.extend_from_slice(&entry.size.to_le_bytes());
                d.extend_from_slice(&entry.size.to_le_bytes());
            } else {
                d.extend_from_slice(&(entry.size as u32).to_le_bytes());
                d.extend_from_slice(&(entry.size as u32).to_le_bytes());
            }
            self.put(&d).await?;
            self.entries.push(Central {
                name: entry.name,
                dos: entry.dos,
                crc: entry.crc,
                size: entry.size,
                offset: entry.offset,
                zip64_local: entry.zip64_local,
            });
            Ok(())
        }

        /// Writes the central directory and end records, then shuts the output down.
        pub async fn finish(mut self) -> std::io::Result<W> {
            let cd_offset = self.offset;
            let entries = std::mem::take(&mut self.entries);
            for e in &entries {
                let big_size = e.size >= U32_MAX;
                let big_offset = e.offset >= U32_MAX;
                let mut extra = Vec::new();
                if big_size || big_offset {
                    let len = 8 * (2 * u16::from(big_size) + u16::from(big_offset));
                    extra.extend_from_slice(&1u16.to_le_bytes());
                    extra.extend_from_slice(&len.to_le_bytes());
                    if big_size {
                        extra.extend_from_slice(&e.size.to_le_bytes());
                        extra.extend_from_slice(&e.size.to_le_bytes());
                    }
                    if big_offset {
                        extra.extend_from_slice(&e.offset.to_le_bytes());
                    }
                }
                let version = if e.zip64_local || !extra.is_empty() {
                    VERSION_ZIP64
                } else {
                    VERSION_DEFAULT
                };
                let size32 = if big_size { u32::MAX } else { e.size as u32 };
                let offset32 = if big_offset {
                    u32::MAX
                } else {
                    e.offset as u32
                };
                let mut h = Vec::with_capacity(46 + e.name.len() + extra.len());
                h.extend_from_slice(&CENTRAL_SIG.to_le_bytes());
                h.extend_from_slice(&version.to_le_bytes()); // made by (MS-DOS host)
                h.extend_from_slice(&version.to_le_bytes()); // needed
                h.extend_from_slice(&FLAGS.to_le_bytes());
                h.extend_from_slice(&0u16.to_le_bytes()); // stored
                h.extend_from_slice(&e.dos.0.to_le_bytes());
                h.extend_from_slice(&e.dos.1.to_le_bytes());
                h.extend_from_slice(&e.crc.to_le_bytes());
                h.extend_from_slice(&size32.to_le_bytes());
                h.extend_from_slice(&size32.to_le_bytes());
                h.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
                h.extend_from_slice(&(extra.len() as u16).to_le_bytes());
                h.extend_from_slice(&0u16.to_le_bytes()); // comment length
                h.extend_from_slice(&0u16.to_le_bytes()); // disk number
                h.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
                h.extend_from_slice(&0u32.to_le_bytes()); // external attributes
                h.extend_from_slice(&offset32.to_le_bytes());
                h.extend_from_slice(&e.name);
                h.extend_from_slice(&extra);
                self.put(&h).await?;
            }
            let cd_size = self.offset - cd_offset;
            let count = entries.len() as u64;
            let zip64 = count >= 0xFFFF || cd_size >= U32_MAX || cd_offset >= U32_MAX;
            let mut t = Vec::with_capacity(98);
            if zip64 {
                let record_offset = self.offset;
                t.extend_from_slice(&ZIP64_EOCD_SIG.to_le_bytes());
                t.extend_from_slice(&44u64.to_le_bytes());
                t.extend_from_slice(&VERSION_ZIP64.to_le_bytes());
                t.extend_from_slice(&VERSION_ZIP64.to_le_bytes());
                t.extend_from_slice(&0u32.to_le_bytes());
                t.extend_from_slice(&0u32.to_le_bytes());
                t.extend_from_slice(&count.to_le_bytes());
                t.extend_from_slice(&count.to_le_bytes());
                t.extend_from_slice(&cd_size.to_le_bytes());
                t.extend_from_slice(&cd_offset.to_le_bytes());
                t.extend_from_slice(&ZIP64_LOCATOR_SIG.to_le_bytes());
                t.extend_from_slice(&0u32.to_le_bytes());
                t.extend_from_slice(&record_offset.to_le_bytes());
                t.extend_from_slice(&1u32.to_le_bytes());
            }
            let count16 = if count >= 0xFFFF {
                u16::MAX
            } else {
                count as u16
            };
            let clamp32 = |v: u64| if v >= U32_MAX { u32::MAX } else { v as u32 };
            t.extend_from_slice(&EOCD_SIG.to_le_bytes());
            t.extend_from_slice(&0u16.to_le_bytes());
            t.extend_from_slice(&0u16.to_le_bytes());
            t.extend_from_slice(&count16.to_le_bytes());
            t.extend_from_slice(&count16.to_le_bytes());
            t.extend_from_slice(&clamp32(cd_size).to_le_bytes());
            t.extend_from_slice(&clamp32(cd_offset).to_le_bytes());
            t.extend_from_slice(&0u16.to_le_bytes()); // comment length
            self.put(&t).await?;
            self.out.shutdown().await?;
            Ok(self.out)
        }
    }

    const CRC_TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };

    /// CRC-32 (IEEE) continued over `data`; start from 0.
    pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
        let mut c = !crc;
        for &b in data {
            c = CRC_TABLE[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        }
        !c
    }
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
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(writer::crc32_update(0, b"123456789"), 0xCBF4_3926);
        let split = writer::crc32_update(writer::crc32_update(0, b"1234"), b"56789");
        assert_eq!(split, 0xCBF4_3926);
        assert_eq!(writer::crc32_update(0, b""), 0);
    }

    fn u16_at(b: &[u8], i: usize) -> u16 {
        u16::from_le_bytes([b[i], b[i + 1]])
    }

    fn u32_at(b: &[u8], i: usize) -> u32 {
        u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
    }

    fn u64_at(b: &[u8], i: usize) -> u64 {
        u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
    }

    /// An entry expected to reach 4 GiB gets a zip64 local extra and an 8-byte descriptor.
    #[tokio::test]
    async fn large_entries_use_zip64_locally() {
        let mut zip = writer::ZipWriter::new(Vec::new());
        let mut big = zip.begin_entry("big.bin", None, 0xFFFF_FFFF).await.unwrap();
        zip.write_data(&mut big, b"hello").await.unwrap();
        zip.finish_entry(big).await.unwrap();
        let mut small = zip.begin_entry("small.txt", None, 3).await.unwrap();
        zip.write_data(&mut small, b"abc").await.unwrap();
        zip.finish_entry(small).await.unwrap();
        let bytes = zip.finish().await.unwrap();

        // Local header: version 4.5, sizes 0xFFFFFFFF, zip64 extra with zero sizes.
        assert_eq!(u32_at(&bytes, 0), 0x0403_4b50);
        assert_eq!(u16_at(&bytes, 4), 45);
        assert_eq!(
            (u32_at(&bytes, 18), u32_at(&bytes, 22)),
            (u32::MAX, u32::MAX)
        );
        assert_eq!(u16_at(&bytes, 28), 20);
        let extra = 30 + "big.bin".len();
        assert_eq!((u16_at(&bytes, extra), u16_at(&bytes, extra + 2)), (1, 16));
        assert_eq!(
            (u64_at(&bytes, extra + 4), u64_at(&bytes, extra + 12)),
            (0, 0)
        );
        // Data, then a descriptor with 8-byte sizes.
        let desc = extra + 20 + 5;
        assert_eq!(&bytes[extra + 20..desc], b"hello");
        assert_eq!(u32_at(&bytes, desc), 0x0807_4b50);
        assert_eq!(u32_at(&bytes, desc + 4), writer::crc32_update(0, b"hello"));
        assert_eq!(
            (u64_at(&bytes, desc + 8), u64_at(&bytes, desc + 16)),
            (5, 5)
        );
        // The next entry is a plain one.
        let next = desc + 24;
        assert_eq!(u32_at(&bytes, next), 0x0403_4b50);
        assert_eq!(
            (u16_at(&bytes, next + 4), u16_at(&bytes, next + 28)),
            (20, 0)
        );

        let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        for (name, data) in [("big.bin", &b"hello"[..]), ("small.txt", b"abc")] {
            let mut f = archive.by_name(name).unwrap();
            let mut got = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut got).unwrap();
            assert_eq!(got, data);
        }
    }

    async fn collect(body: Body) -> Result<Vec<u8>, String> {
        use http_body_util::BodyExt;
        body.collect()
            .await
            .map(|b| b.to_bytes().to_vec())
            .map_err(|e| e.to_string())
    }

    #[tokio::test]
    async fn a_failed_producer_aborts_the_body() {
        use tokio::io::AsyncWriteExt;
        for outcome in [Ok(()), Err(std::io::Error::other("disk on fire"))] {
            let ok = outcome.is_ok();
            let (mut w, r) = tokio::io::duplex(64);
            let (tx, rx) = oneshot::channel();
            w.write_all(b"abc").await.unwrap();
            drop(w);
            tx.send(outcome).unwrap();
            let got = collect(zip_body(r, rx)).await;
            if ok {
                assert_eq!(got.unwrap(), b"abc");
            } else {
                assert!(got.is_err());
            }
        }
        // A producer that vanished (panicked) without reporting also aborts.
        let (w, r) = tokio::io::duplex(64);
        let (tx, rx) = oneshot::channel::<std::io::Result<()>>();
        drop((w, tx));
        assert!(collect(zip_body(r, rx)).await.is_err());
    }
}
