//! `POST /zip`: the selected photos as one streamed, stored (uncompressed) zip archive
//! (zip64 only where an entry or the archive passes 4 GiB; see [`writer`]).
//!
//! A producer task writes the archive into a `tokio::io::duplex` pipe whose read half is the
//! response body, so memory stays at one pipe buffer however large the download. When the
//! client goes away the body (and the read half) is dropped, the next pipe write fails and the
//! producer stops reading files. If the producer fails any other way, the body ends with an
//! error, so the transfer aborts visibly instead of looking complete. Originals that cannot be
//! opened (missing, resolving outside the event folder through a link, or holding HEIC content
//! not yet converted; see [`open_original`]) are skipped and listed in a final `MISSING.txt`.
//!
//! A converted (HEIC) photo is added as its JPEG copy from the data folder (see
//! [`open_converted`]), named like its source with a `.jpg` extension
//! (`ceremony/IMG_1234.jpg`); the HEIC itself is never read. A missing copy is listed in
//! `MISSING.txt` under the source's path. A name that collides with another entry (ignoring
//! case) gets the photo id added, as for previews.
//!
//! An approved guest upload is read from the data folder (`pf_core::sources::resolve`) and
//! named `Guest uploads/<upload id>-<file name>` in the archive: nothing in it says which guest
//! added it (the owner's export keeps the guest folders).
//!
//! Only photos shared with guests are included: the request is resolved with the shared-only
//! query, and each entry is checked again just before its file is opened, so a photo the owner
//! stops sharing while a long download is streaming is left out (silently, like an unknown id).
//!
//! The guest page submits this route as a plain HTML form, so refusals are shown to browsers
//! (`Accept: text/html`) as a short HTML page instead of JSON.
//!
//! In tunnel budget mode, for requests that came through the quick tunnel ([`TunnelBudget`]), a
//! guest may stream one zip at a time: a second one is refused 429 `busy` until the first ends
//! or its client goes away. There is no limit across guests, and none for LAN guests or outside
//! that mode.

use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use axum::Form;
use axum::body::Body;
use axum::extract::rejection::FormRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use futures_util::StreamExt;
use pf_core::api::{DownloadMode, LogKind};
use pf_core::config::UPLOAD_PREFIX;
use pf_core::sources::resolve;
use pf_core::types::{EventId, PhotoId};
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncSeekExt, DuplexStream};
use tokio::sync::oneshot;
use tokio_util::io::ReaderStream;

use super::images::downloads_disabled;
use super::original::{Opened, open_converted, open_original};
use super::{
    SlugPath, accessible_photos, invalid, is_inside, log, log_entry, page_or_json, with_jpg_ext,
};
use crate::auth::GuestSession;
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult, db};
use crate::inflight::TunnelBudget;
use crate::state::AppState;
use crate::uploads::GUEST_UPLOADS_DIR;

/// Pipe and read buffer size.
const CHUNK: usize = 64 * 1024;

#[derive(Deserialize)]
pub(super) struct ZipForm {
    #[serde(default)]
    ids: String,
}

/// One archive entry: its photo, its name and where its bytes come from (`None` when the name
/// is unusable).
struct Item {
    photo_id: PhotoId,
    name: String,
    rel_path: String,
    source: Option<Source>,
}

enum Source {
    /// A file the server wrote itself (the preview JPEG in the cache).
    Cache(PathBuf),
    /// `rel_path` inside `folder`, opened with [`open_original`]: the event's photo folder, or
    /// the approved uploads folder for a guest upload (both from `pf_core::sources::resolve`).
    Original {
        folder: Arc<std::path::Path>,
        rel_path: String,
    },
    /// The JPEG copy of a converted (HEIC) photo of `event` under the cache folder `cache`,
    /// opened with [`open_converted`]. Never the HEIC source.
    Converted {
        cache: Arc<std::path::Path>,
        event: EventId,
    },
}

pub(super) async fn zip(
    State(state): State<AppState>,
    Path(SlugPath { slug }): Path<SlugPath>,
    TunnelBudget(one_per_guest): TunnelBudget,
    (headers, folder): (HeaderMap, Option<axum::Extension<super::FolderRoute>>),
    session: Result<GuestSession, ApiError>,
    client: ClientInfo,
    form: Result<Form<ZipForm>, FormRejection>,
) -> Response {
    let result = match session {
        Ok(session) => start(state, one_per_guest, session, client, form).await,
        Err(e) => Err(e),
    };
    page_or_json(folder.is_some(), result, &headers, &slug)
}

/// `one_per_guest`: tunnel budget mode, where a guest may stream one zip at a time.
async fn start(
    state: AppState,
    one_per_guest: bool,
    session: GuestSession,
    client: ClientInfo,
    form: Result<Form<ZipForm>, FormRejection>,
) -> ApiResult<Response> {
    let mode = session.event.download_mode;
    if mode == DownloadMode::None {
        return Err(downloads_disabled());
    }
    // Checked once, here: a zip that has started runs to the end.
    if crate::expiry::downloads_closed(&session.event, crate::error::now()) {
        return Err(crate::expiry::downloads_closed_error());
    }
    // Held by the producer task, so it is released when the stream ends or the client leaves.
    let permit = if one_per_guest {
        let permit = state.inflight.try_zip(session.guest.id).ok_or_else(|| {
            ApiError::busy(
                "Your download is already running. Wait for it to finish, then try again.",
                30,
            )
        })?;
        Some(permit)
    } else {
        None
    };
    let Form(form) = form.map_err(|_| invalid("Choose the photos to download."))?;
    let grants = state.guest_mem.hold_for_zip(session.guest.id);
    let requested = parse_ids(&form.ids);

    // Ids of other events, unknown ids and photos that are not shared drop out here; the
    // access rule does the rest.
    let event_id = session.event.id;
    let ids = db(&state, move |s| {
        // Filter in memory first, so a form stuffed with made-up ids costs one query, not
        // one lookup per id.
        let shared: HashSet<PhotoId> = s.list_shared_photo_ids(event_id)?.into_iter().collect();
        Ok(requested
            .into_iter()
            .filter(|id| shared.contains(id))
            .collect::<Vec<PhotoId>>())
    })
    .await?;
    let photos = accessible_photos(&state, &session, &ids).await?;

    let photo_dir = PathBuf::from(&session.event.photo_dir);
    let uploads_dir = state.uploads_dir();
    let cache: Arc<std::path::Path> = state.cache_dir().into();
    let mut names = HashSet::new();
    let items: Vec<Item> = photos
        .into_iter()
        .map(|p| {
            let (name, source) = match mode {
                DownloadMode::Previews => {
                    let (_, preview) =
                        pf_indexer::cache_paths(&state.cache_dir(), p.event_id, p.id);
                    (
                        with_jpg_ext(&entry_path(&p.rel_path)),
                        Source::Cache(preview),
                    )
                }
                // A converted (HEIC) photo is sent only as its JPEG copy, named `<stem>.jpg`.
                _ if p.converted => (
                    with_jpg_ext(&entry_path(&p.rel_path)),
                    Source::Converted {
                        cache: cache.clone(),
                        event: p.event_id,
                    },
                ),
                _ => {
                    let (folder, rel_path) =
                        resolve(&photo_dir, &uploads_dir, p.event_id, &p.rel_path);
                    let source = Source::Original {
                        folder: folder.into(),
                        rel_path: rel_path.to_owned(),
                    };
                    (entry_path(&p.rel_path), source)
                }
            };
            // A path that could leave the folder is never used as an entry name either.
            let source = is_inside(&name).then_some(source);
            // Two photos can share a name (`a.png` and `a.jpg` as previews, or names differing only
            // in case): keep entries unique.
            let name = unique_name(&mut names, name, p.id);
            Item {
                photo_id: p.id,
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
    let check_state = state.clone();
    let folder_id = session.folder_id;
    let filename = if folder_id.is_some() {
        "shared-photos.zip".to_string()
    } else {
        format!("{}-photos.zip", session.event.slug)
    };
    let guest_id = session.guest.id;
    let still_shared = move |id: PhotoId| {
        let state = check_state.clone();
        async move {
            // Long archives can outlive a change to browsing, family or link permissions.
            let Ok(Some(session)) = db(&state, move |s| {
                let Some(event) = s.get_event(event_id)? else {
                    return Ok(None);
                };
                let Some(guest) = s.get_guest(guest_id)? else {
                    return Ok(None);
                };
                Ok((guest.revoked_at.is_none()
                    && guest.event_id == event_id
                    && guest.password_version == event.password_version)
                    .then_some(GuestSession {
                        guest,
                        event,
                        folder_id,
                    }))
            })
            .await
            else {
                return false;
            };
            match accessible_photos(&state, &session, &[id]).await {
                Ok(photos) => !photos.is_empty(),
                // Fail closed: a photo whose state cannot be read is not sent.
                Err(e) => {
                    tracing::warn!("zip share check for photo {id} failed: {}", e.message());
                    false
                }
            }
        }
    };
    tokio::spawn(async move {
        let _permit = permit;
        let _grants = grants;
        #[cfg(test)]
        let _active = Active::new();
        let result = produce(writer, items, &done_tx, still_shared).await;
        if let Err(e) = &result {
            tracing::debug!("zip stream ended early: {e}");
        }
        let _ = done_tx.send(result);
    });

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

/// The archive path of a stored `rel_path`: an approved guest upload is
/// `Guest uploads/<upload id>-<file name>` (the stored `.keepsake-uploads/` would be a hidden
/// folder once extracted, and the stored guest folder would show other guests who added it);
/// any other photo keeps its path in the photo folder.
fn entry_path(rel_path: &str) -> String {
    match rel_path.strip_prefix(UPLOAD_PREFIX) {
        Some(below) => {
            let file = below.rsplit('/').next().unwrap_or(below);
            format!("{GUEST_UPLOADS_DIR}/{file}")
        }
        None => rel_path.to_owned(),
    }
}

/// `name`, or `name` with the photo id (and, if that is taken too, a counter) added before its
/// extension when an earlier entry already took it. `taken` holds lowercased names: Windows and
/// macOS extract names that differ only in case (`IMG_1.jpg`, `IMG_1.JPG`) to the same file.
fn unique_name(taken: &mut HashSet<String>, name: String, id: PhotoId) -> String {
    if taken.insert(name.to_lowercase()) {
        return name;
    }
    let seg = name.rfind('/').map_or(0, |i| i + 1);
    let (stem, ext) = match name[seg..].rfind('.') {
        Some(dot) if dot > 0 => name.split_at(seg + dot),
        _ => (name.as_str(), ""),
    };
    let mut n = 1u64;
    loop {
        let unique = if n == 1 {
            format!("{stem}-{id}{ext}")
        } else {
            format!("{stem}-{id}-{n}{ext}")
        };
        if taken.insert(unique.to_lowercase()) {
            return unique;
        }
        n += 1;
    }
}

/// Comma-separated ids; anything unparseable is ignored, duplicates are dropped.
fn parse_ids(raw: &str) -> Vec<PhotoId> {
    let mut seen = HashSet::new();
    raw.split(',')
        .filter_map(|s| s.trim().parse::<PhotoId>().ok())
        .filter(|id| seen.insert(*id))
        .collect()
}

/// Writes the archive into the pipe. Returns early with an error when the pipe closes (client
/// gone) or when a file changed between its checksum pass and its data pass (the response is
/// then aborted rather than ending with a corrupt entry). `done` is the channel the body waits
/// on; it closes when the body is dropped, which stops the checksum pass too.
///
/// `shared` is asked about each photo just before its file is opened; a "no" (the owner stopped
/// sharing it after the download started) skips the item without a `MISSING.txt` line.
async fn produce<F, Fut>(
    pipe: DuplexStream,
    items: Vec<Item>,
    done: &oneshot::Sender<std::io::Result<()>>,
    shared: F,
) -> std::io::Result<()>
where
    F: Fn(PhotoId) -> Fut,
    Fut: Future<Output = bool>,
{
    let mut zip = writer::ZipWriter::new(pipe);
    let mut missing = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    for item in items {
        if !shared(item.photo_id).await {
            continue;
        }
        if item.name.len() > usize::from(u16::MAX) {
            missing.push(item.rel_path);
            continue;
        }
        let opened = match &item.source {
            Some(Source::Cache(path)) => open_regular(path).await,
            Some(Source::Original { folder, rel_path }) => {
                open_original(folder, rel_path).await.ok()
            }
            Some(Source::Converted { cache, event }) => {
                open_converted(cache, *event, item.photo_id).await.ok()
            }
            None => None,
        };
        let Some(Opened {
            mut file,
            len,
            modified,
        }) = opened
        else {
            missing.push(item.rel_path);
            continue;
        };

        // Pass 1: the CRC, so the local header can carry real values (no data descriptor).
        let crc = match checksum(&mut file, len, &mut buf, done).await? {
            Ok(crc) => crc,
            Err(why) => {
                missing.push(format!("{} ({why})", item.rel_path));
                continue;
            }
        };
        // Unchanged since it was opened?
        let still = file.metadata().await.ok();
        if still.as_ref().map(|m| (m.len(), m.modified().ok())) != Some((len, modified)) {
            missing.push(format!("{} (changed while downloading)", item.rel_path));
            continue;
        }
        file.seek(std::io::SeekFrom::Start(0)).await?;

        // Pass 2: header, then the data; a mismatch now aborts the response.
        let mut entry = zip
            .begin_entry(&item.name, modified.map(dos_time), len, crc)
            .await?;
        let mut data = file.take(len);
        loop {
            let n = data.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            #[cfg(test)]
            FILE_BYTES_READ.fetch_add(n as u64, std::sync::atomic::Ordering::SeqCst);
            zip.write_data(&mut entry, &buf[..n]).await?;
        }
        zip.finish_entry(entry)?;
    }
    if !missing.is_empty() {
        let mut text = String::from(
            "These photos could not be read when the download was made (moved or deleted):\r\n",
        );
        for rel in &missing {
            text.push_str(rel);
            text.push_str("\r\n");
        }
        let bytes = text.as_bytes();
        let crc = writer::crc32_update(0, bytes);
        let mut entry = zip
            .begin_entry("MISSING.txt", None, bytes.len() as u64, crc)
            .await?;
        zip.write_data(&mut entry, bytes).await?;
        zip.finish_entry(entry)?;
    }
    zip.finish().await.map(drop)
}

/// CRC-32 of the first `len` bytes of `file`. Inner `Err` (the file is skipped): a read error
/// or a different length. Outer `Err`: the client went away.
async fn checksum(
    file: &mut tokio::fs::File,
    len: u64,
    buf: &mut [u8],
    done: &oneshot::Sender<std::io::Result<()>>,
) -> std::io::Result<Result<u32, String>> {
    let mut crc = 0;
    let mut seen = 0u64;
    let mut data = (&mut *file).take(len);
    loop {
        if done.is_closed() {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        let n = match data.read(buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Ok(Err(format!("read error: {e}"))),
        };
        #[cfg(test)]
        FILE_BYTES_READ.fetch_add(n as u64, std::sync::atomic::Ordering::SeqCst);
        crc = writer::crc32_update(crc, &buf[..n]);
        seen += n as u64;
    }
    if seen != len {
        return Ok(Err("changed while downloading".into()));
    }
    Ok(Ok(crc))
}

/// Opens a cache file if it is a regular file.
async fn open_regular(path: &std::path::Path) -> Option<Opened> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let meta = file.metadata().await.ok()?;
    meta.is_file().then(|| Opened {
        file,
        len: meta.len(),
        modified: meta.modified().ok(),
    })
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

/// A minimal streaming zip writer: Stored entries with UTF-8 names (general purpose bit 11)
/// and the real CRC and sizes in the local header, so there are no data descriptors (Java's
/// `ZipInputStream`, used by many Android apps, refuses STORED entries with one).
///
/// An entry of 4 GiB or more has version 4.5, sizes `0xFFFFFFFF` and a zip64 extra field with
/// the real sizes in its local header. The central directory adds zip64 fields only for values
/// that do not fit 32 bits, and the zip64 end records are written only when the archive needs
/// them. The caller declares CRC and length up front; [`ZipWriter::finish_entry`] fails if the
/// data written does not match, so a changed file aborts the archive instead of corrupting it.
pub(super) mod writer {
    use tokio::io::{AsyncWrite, AsyncWriteExt};

    const LOCAL_SIG: u32 = 0x0403_4b50;
    const CENTRAL_SIG: u32 = 0x0201_4b50;
    const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
    const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
    const EOCD_SIG: u32 = 0x0605_4b50;
    /// UTF-8 names (bit 11). Bit 3 (data descriptor) is never set.
    const FLAGS: u16 = 0x0800;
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

    /// An entry being written: what was declared and what has been written so far.
    pub struct Entry {
        central: Central,
        crc: u32,
        written: u64,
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

        /// Writes the local header for an entry of `len` bytes with CRC-32 `crc`. Names longer
        /// than `u16::MAX` bytes are refused.
        pub async fn begin_entry(
            &mut self,
            name: &str,
            dos: Option<(u16, u16)>,
            len: u64,
            crc: u32,
        ) -> std::io::Result<Entry> {
            let name_len = u16::try_from(name.len())
                .map_err(|_| std::io::Error::other("entry name too long"))?;
            let central = Central {
                name: name.as_bytes().to_vec(),
                dos: dos.unwrap_or(DOS_EPOCH),
                crc,
                size: len,
                offset: self.offset,
                zip64_local: len >= U32_MAX,
            };
            let zip64 = central.zip64_local;
            let mut h = Vec::with_capacity(30 + central.name.len() + 20);
            h.extend_from_slice(&LOCAL_SIG.to_le_bytes());
            let version = if zip64 {
                VERSION_ZIP64
            } else {
                VERSION_DEFAULT
            };
            h.extend_from_slice(&version.to_le_bytes());
            h.extend_from_slice(&FLAGS.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&central.dos.0.to_le_bytes());
            h.extend_from_slice(&central.dos.1.to_le_bytes());
            h.extend_from_slice(&crc.to_le_bytes());
            let size32 = if zip64 { u32::MAX } else { len as u32 };
            h.extend_from_slice(&size32.to_le_bytes()); // compressed size
            h.extend_from_slice(&size32.to_le_bytes()); // uncompressed size
            h.extend_from_slice(&name_len.to_le_bytes());
            let extra_len: u16 = if zip64 { 20 } else { 0 };
            h.extend_from_slice(&extra_len.to_le_bytes());
            h.extend_from_slice(&central.name);
            if zip64 {
                h.extend_from_slice(&1u16.to_le_bytes()); // zip64 extended information
                h.extend_from_slice(&16u16.to_le_bytes());
                h.extend_from_slice(&len.to_le_bytes()); // uncompressed
                h.extend_from_slice(&len.to_le_bytes()); // compressed
            }
            self.put(&h).await?;
            Ok(Entry {
                central,
                crc: 0,
                written: 0,
            })
        }

        /// Writes entry data; fails before writing past the declared length.
        pub async fn write_data(&mut self, entry: &mut Entry, data: &[u8]) -> std::io::Result<()> {
            if entry.written + data.len() as u64 > entry.central.size {
                return Err(std::io::Error::other("entry data longer than declared"));
            }
            entry.crc = crc32_update(entry.crc, data);
            entry.written += data.len() as u64;
            self.put(data).await
        }

        /// Checks the data matched the header and records the entry.
        pub fn finish_entry(&mut self, entry: Entry) -> std::io::Result<()> {
            if entry.written != entry.central.size || entry.crc != entry.central.crc {
                return Err(std::io::Error::other(
                    "entry data does not match its header",
                ));
            }
            self.entries.push(entry.central);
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

    /// Other guests download the upload too: its entry names neither the uploader nor their id.
    #[test]
    fn upload_entries_do_not_name_the_guest() {
        let stored = format!(
            "{UPLOAD_PREFIX}{}",
            crate::uploads::approved_path(3, "Asha Rao", 12, "IMG_1.jpg")
        );
        assert_eq!(entry_path(&stored), "Guest uploads/12-IMG_1.jpg");
        assert_eq!(entry_path("ceremony/IMG_1.jpg"), "ceremony/IMG_1.jpg");
    }

    #[test]
    fn ids_are_parsed_leniently() {
        assert_eq!(parse_ids("3, 1,x,,3,-2,1"), vec![3, 1, -2]);
        assert!(parse_ids("").is_empty());
    }

    /// Names differing only in case collide on Windows and macOS extraction, so they count as
    /// taken; a suffixed name that is itself taken gets a further suffix.
    #[test]
    fn entry_names_are_unique_ignoring_case() {
        let mut taken = HashSet::new();
        let a = unique_name(&mut taken, "c/IMG_1234.JPG".into(), 5);
        let b = unique_name(&mut taken, "c/IMG_1234.jpg".into(), 6);
        assert_eq!(a, "c/IMG_1234.JPG");
        assert_eq!(b, "c/IMG_1234-6.jpg");

        let mut taken = HashSet::new();
        let names: Vec<String> = [("a.jpg", 1), ("a-12.jpg", 2), ("a.jpg", 12), ("A.JPG", 12)]
            .into_iter()
            .map(|(n, id)| unique_name(&mut taken, n.into(), id))
            .collect();
        let lower: HashSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
        assert_eq!(lower.len(), names.len(), "{names:?}");
        assert_eq!(names[0], "a.jpg");
        assert_eq!(names[1], "a-12.jpg");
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

    /// An entry of 4 GiB or more gets version 4.5, `0xFFFFFFFF` sizes and a zip64 extra field
    /// with the real sizes; never a data descriptor.
    #[tokio::test]
    async fn large_entries_use_zip64_locally() {
        const LEN: u64 = 5_000_000_000;
        let mut zip = writer::ZipWriter::new(Vec::new());
        let entry = zip.begin_entry("big.bin", None, LEN, 0xDEAD_BEEF).await;
        drop(entry.unwrap()); // only the header is inspected
        let bytes = zip.finish().await.unwrap();
        assert_eq!(u32_at(&bytes, 0), 0x0403_4b50);
        assert_eq!(u16_at(&bytes, 4), 45);
        assert_eq!(u16_at(&bytes, 6) & 0x0008, 0, "no data descriptor");
        assert_eq!(u32_at(&bytes, 14), 0xDEAD_BEEF);
        assert_eq!(
            (u32_at(&bytes, 18), u32_at(&bytes, 22)),
            (u32::MAX, u32::MAX)
        );
        assert_eq!(u16_at(&bytes, 28), 20);
        let extra = 30 + "big.bin".len();
        assert_eq!((u16_at(&bytes, extra), u16_at(&bytes, extra + 2)), (1, 16));
        assert_eq!(
            (u64_at(&bytes, extra + 4), u64_at(&bytes, extra + 12)),
            (LEN, LEN)
        );
    }

    /// Data that does not match the declared length or CRC is an error, never an entry.
    #[tokio::test]
    async fn mismatched_entry_data_is_refused() {
        let crc = writer::crc32_update(0, b"abc");
        let mut zip = writer::ZipWriter::new(Vec::new());
        let mut short = zip.begin_entry("a", None, 3, crc).await.unwrap();
        zip.write_data(&mut short, b"ab").await.unwrap();
        assert!(zip.finish_entry(short).is_err(), "too short");
        let mut long = zip.begin_entry("b", None, 3, crc).await.unwrap();
        assert!(
            zip.write_data(&mut long, b"abcd").await.is_err(),
            "too long"
        );
        let mut changed = zip.begin_entry("c", None, 3, crc).await.unwrap();
        zip.write_data(&mut changed, b"abd").await.unwrap();
        assert!(zip.finish_entry(changed).is_err(), "different bytes");
        let long_name = "x".repeat(70_000);
        assert!(zip.begin_entry(&long_name, None, 0, 0).await.is_err());

        let mut zip = writer::ZipWriter::new(Vec::new());
        let mut ok = zip.begin_entry("ok.txt", None, 3, crc).await.unwrap();
        zip.write_data(&mut ok, b"abc").await.unwrap();
        zip.finish_entry(ok).unwrap();
        let bytes = zip.finish().await.unwrap();
        let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut archive.by_name("ok.txt").unwrap(), &mut got).unwrap();
        assert_eq!(got, b"abc");
    }

    async fn collect(body: Body) -> Result<Vec<u8>, String> {
        use http_body_util::BodyExt;
        body.collect()
            .await
            .map(|b| b.to_bytes().to_vec())
            .map_err(|e| e.to_string())
    }

    /// The share check runs just before each file is opened: a photo excluded while the
    /// download is already streaming is left out, and is not listed in `MISSING.txt`.
    #[tokio::test]
    async fn zip_skips_photos_excluded_mid_download() {
        let dir = tempfile::tempdir().unwrap();
        let folder: Arc<std::path::Path> = dir.path().into();
        let items: Vec<Item> = (1..=3)
            .map(|i| {
                let name = format!("{i}.txt");
                let path = dir.path().join(&name);
                std::fs::write(&path, format!("photo {i}")).unwrap();
                Item {
                    photo_id: i,
                    name: name.clone(),
                    rel_path: name.clone(),
                    source: Some(Source::Original {
                        folder: folder.clone(),
                        rel_path: name,
                    }),
                }
            })
            .collect();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let shared = move |id: PhotoId| {
            log.lock().unwrap().push(id);
            std::future::ready(id != 2)
        };
        let (w, mut r) = tokio::io::duplex(CHUNK);
        let (tx, _rx) = oneshot::channel();
        let reader = tokio::spawn(async move {
            let mut out = Vec::new();
            r.read_to_end(&mut out).await.unwrap();
            out
        });
        produce(w, items, &tx, shared).await.unwrap();
        let bytes = reader.await.unwrap();
        let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();
        assert_eq!(names, ["1.txt", "3.txt"]);
        let mut got = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("3.txt").unwrap(), &mut got).unwrap();
        assert_eq!(got, "photo 3");
        assert_eq!(*asked.lock().unwrap(), [1, 2, 3]);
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

/// One zip per guest in tunnel budget mode.
#[cfg(test)]
mod limit_tests {
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    use axum::Router;
    use axum::body::Body;
    use axum::extract::connect_info::MockConnectInfo;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;

    use crate::testing::{SeedPhoto, TestApp, body_bytes, call, test_app};

    /// An event "Zips" with one 300 KB original: far more than the 64 KB pipe, so an unread
    /// download keeps its producer waiting. Returns the app and the photo ids as a form value.
    pub(super) async fn zips() -> (TestApp, String) {
        let app = test_app().await;
        let rel_path = "big.png";
        let seed = SeedPhoto {
            rel_path,
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Zips", "zips", &[seed]).await;
        std::fs::OpenOptions::new()
            .write(true)
            .open(app.photo_dir("zips").join(rel_path))
            .unwrap()
            .set_len(300 * 1024)
            .unwrap();
        let ids = app.state.store.list_shared_photo_ids(ev.id).unwrap();
        let ids = ids
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join("%2C");
        (app, ids)
    }

    async fn start_tunnel(app: &TestApp) {
        app.state
            .tunnel
            .start(app.state.cfg.public_port)
            .await
            .unwrap();
    }

    pub(super) async fn post_zip(router: &Router, cookie: &str, ids: &str, html: bool) -> Response {
        let mut req = Request::post("/e/zips/api/zip")
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if html {
            req = req.header(header::ACCEPT, "text/html");
        }
        call(router, req.body(Body::from(format!("ids={ids}"))).unwrap()).await
    }

    #[tokio::test]
    async fn second_zip_by_the_same_guest_is_refused() {
        let (app, ids) = zips().await;
        start_tunnel(&app).await;
        let cookie = app.guest_cookie("zips", "Asha").await;

        let first = post_zip(&app.public, &cookie, &ids, true).await;
        assert_eq!(first.status(), StatusCode::OK);

        let second = post_zip(&app.public, &cookie, &ids, true).await;
        assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
        let ct = second.headers()[header::CONTENT_TYPE].to_str().unwrap();
        assert!(ct.starts_with("text/html"), "{ct}");
        assert_eq!(
            second.headers()[header::RETRY_AFTER],
            "30",
            "on the page too"
        );
        let page = String::from_utf8(body_bytes(second).await.to_vec()).unwrap();
        assert!(page.contains("Your download is already running"), "{page}");

        // JSON callers get the code and a 30 s retry.
        let json = post_zip(&app.public, &cookie, &ids, false).await;
        assert_eq!(json.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(json.headers()[header::RETRY_AFTER], "30");
        assert_eq!(crate::testing::body_json(json).await["error"], "busy");

        // Once the first download goes away, the guest may start another.
        drop(first);
        let start = Instant::now();
        loop {
            let next = post_zip(&app.public, &cookie, &ids, true).await;
            if next.status() == StatusCode::OK {
                break;
            }
            assert_eq!(next.status(), StatusCode::TOO_MANY_REQUESTS);
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "the first zip still blocks"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn many_guests_can_download_at_once() {
        let (app, ids) = zips().await;
        start_tunnel(&app).await;
        let mut open = Vec::new();
        for i in 0..20 {
            let cookie = app.guest_cookie("zips", &format!("Guest {i}")).await;
            let resp = post_zip(&app.public, &cookie, &ids, true).await;
            assert_eq!(resp.status(), StatusCode::OK, "guest {i}");
            open.push(resp);
        }
    }

    #[tokio::test]
    async fn zip_limit_is_off_without_the_tunnel() {
        let (app, ids) = zips().await;
        let cookie = app.guest_cookie("zips", "Asha").await;
        let first = post_zip(&app.public, &cookie, &ids, true).await;
        let second = post_zip(&app.public, &cookie, &ids, true).await;
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(second.status(), StatusCode::OK);
    }

    /// A LAN guest on the public port (`--bind 0.0.0.0`) does not use the tunnel.
    #[tokio::test]
    async fn zip_limit_is_off_for_lan_guests() {
        let (app, ids) = zips().await;
        start_tunnel(&app).await;
        let lan =
            crate::router::build_router(app.state.clone(), crate::config::Surface::Public).layer(
                MockConnectInfo(SocketAddr::from(([192, 168, 1, 20], 50_000))),
            );
        let cookie = app.guest_cookie("zips", "Asha").await;
        let first = post_zip(&lan, &cookie, &ids, true).await;
        let second = post_zip(&lan, &cookie, &ids, true).await;
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(second.status(), StatusCode::OK);
    }
}

/// A zip that has started is not cut off when the link expires.
#[cfg(test)]
mod expiry_tests {
    use axum::http::StatusCode;
    use pf_store::EventRow;

    use super::limit_tests::{post_zip, zips};
    use crate::error::now;
    use crate::expiry::test_times::set_expiry;
    use crate::testing::{body_bytes, body_json};

    async fn two_photos() -> (crate::testing::TestApp, EventRow, String, i64) {
        let (app, first) = zips().await;
        let store = &app.state.store;
        let event = store.get_event_by_slug("zips").unwrap().unwrap();
        let second = app.seed_photo(
            &event,
            crate::testing::SeedPhoto {
                rel_path: "second.png",
                left: [0; 3],
                right: [0; 3],
            },
            false,
        );
        (app, event, first, second)
    }

    #[tokio::test]
    async fn idle_expiry_keeps_later_matches_in_a_streaming_zip() {
        let (app, event, first, second) = two_photos().await;
        let store = &app.state.store;
        store
            .update_event(
                event.id,
                pf_store::EventUpdate {
                    allow_all_photos: Some(false),
                    ..Default::default()
                },
            )
            .unwrap();
        let cookie = app.guest_cookie("zips", "Asha").await;
        let guest = store.list_guests(Some(event.id)).unwrap()[0].guest.id;
        let mem = &app.state.guest_mem;
        mem.set_allowed(guest, [first.parse().unwrap(), second].into());
        let response = post_zip(&app.public, &cookie, &format!("{first}%2C{second}"), false).await;
        assert_eq!(response.status(), StatusCode::OK);
        // The unread first entry fills the pipe before the producer can check the second.
        mem.expire(std::time::Instant::now() + std::time::Duration::from_secs(3601));
        let bytes = body_bytes(response).await;
        let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut actual = Vec::new();
        std::io::Read::read_to_end(&mut archive.by_name("second.png").unwrap(), &mut actual)
            .unwrap();
        assert_eq!(
            actual,
            std::fs::read(app.photo_dir("zips").join("second.png")).unwrap()
        );
    }

    #[tokio::test]
    async fn password_rotation_skips_unopened_zip_entries() {
        use futures_util::StreamExt;
        let (app, event, first, second) = two_photos().await;
        let store = &app.state.store;
        let cookie = app.guest_cookie("zips", "Asha").await;
        let response = post_zip(&app.public, &cookie, &format!("{first}%2C{second}"), false).await;
        let mut stream = response.into_body().into_data_stream();
        let mut bytes = stream.next().await.unwrap().unwrap().to_vec();
        store
            .update_event(
                event.id,
                pf_store::EventUpdate {
                    password_hash: Some(crate::auth::PASSWORDLESS.into()),
                    ..Default::default()
                },
            )
            .unwrap();
        while let Some(chunk) = stream.next().await {
            bytes.extend(chunk.unwrap());
        }
        let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(archive.len(), 1);
        assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "big.png");
    }

    #[tokio::test]
    async fn a_zip_in_flight_finishes() {
        let (app, ids) = zips().await;
        let ev: EventRow = app.state.store.get_event_by_slug("zips").unwrap().unwrap();
        let cookie = app.guest_cookie("zips", "Asha").await;
        // 300 KB against a 64 KB pipe: the producer waits for the reader.
        let resp = post_zip(&app.public, &cookie, &ids, false).await;
        assert_eq!(resp.status(), StatusCode::OK);

        set_expiry(&app, &ev, Some(now() - 1));
        let bytes = body_bytes(resp).await;
        let mut archive = ::zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(archive.len(), 1);
        let entry = archive.by_name("big.png").unwrap();
        assert_eq!(entry.size(), 300 * 1024);

        let again = post_zip(&app.public, &cookie, &ids, false).await;
        assert_eq!(again.status(), StatusCode::GONE);
        assert_eq!(body_json(again).await["error"], "event_expired");
    }
}
