//! Verified, resumable file downloads (used for the face models and test assets).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::models::RemoteFile;
use crate::{Error, Result};

/// Downloads `file` to `<dest_dir>/<name>`, blocking.
///
/// Returns at once if the final file already exists and, when `file.size` is given, has that size.
/// Otherwise streams into `<dest_dir>/<name>.part` (resuming with a `Range` header if a `.part`
/// exists), checks the size and SHA-256 when given, then renames the `.part` into place.
/// A size or hash mismatch deletes the `.part` and returns `Error::Net`. A network failure,
/// including a read that stalls for [`READ_TIMEOUT`], returns `Error::Net` and keeps the `.part`
/// so the next call resumes.
/// `progress` receives `(bytes_done, total_if_known)`, never the same pair twice in a row;
/// the last call has `total == Some(done)`.
pub fn download_verified(
    file: &RemoteFile,
    dest_dir: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf> {
    download_verified_with_read_timeout(file, dest_dir, READ_TIMEOUT, progress)
}

/// How long one network read (response headers or a body chunk) may stall before
/// [`download_verified`] gives up.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// [`download_verified`] with a custom per-read stall timeout (tests use a short one).
pub fn download_verified_with_read_timeout(
    file: &RemoteFile,
    dest_dir: &Path,
    read_timeout: Duration,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf> {
    let final_path = dest_dir.join(file.name);
    if let Ok(meta) = fs::metadata(&final_path)
        && meta.is_file()
        && file.size.is_none_or(|size| meta.len() == size)
    {
        return Ok(final_path);
    }
    fs::create_dir_all(dest_dir)?;
    let part_path = dest_dir.join(format!("{}.part", file.name));

    let mut have = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if file.size.is_some_and(|size| have > size) {
        fs::remove_file(&part_path)?;
        have = 0;
    }

    let mut last = None;
    let mut report = |done: u64, total: Option<u64>| {
        if last != Some((done, total)) {
            last = Some((done, total));
            progress(done, total);
        }
    };
    let done = fetch_into_part(file, &part_path, have, read_timeout, &mut report)?;
    report(done, Some(done));

    if let Some(size) = file.size
        && done != size
    {
        fs::remove_file(&part_path)?;
        return Err(Error::Net(format!(
            "{}: expected {size} bytes, got {done}",
            file.name
        )));
    }
    if let Some(expected) = file.sha256 {
        let actual = sha256_file(&part_path)?;
        if !actual.eq_ignore_ascii_case(expected) {
            fs::remove_file(&part_path)?;
            return Err(Error::Net(format!(
                "{}: sha256 mismatch: expected {expected}, got {actual}",
                file.name
            )));
        }
    }
    fs::rename(&part_path, &final_path)?;
    Ok(final_path)
}

/// Fetches the remainder of `file` into `part_path`, which already holds `have` bytes.
/// Returns the `.part` file's final length.
fn fetch_into_part(
    file: &RemoteFile,
    part_path: &Path,
    mut have: u64,
    read_timeout: Duration,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64> {
    let net = |e: ureq::Error| Error::Net(format!("{}: {e}", file.url));
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        // Byte ranges must refer to the stored bytes, so ask for no transfer compression.
        .accept_encoding("identity")
        .timeout_connect(Some(Duration::from_secs(30)))
        // Covers response headers and every body read; no total body limit (files are large).
        .timeout_per_read(Some(read_timeout))
        .build()
        .new_agent();

    let mut request = agent.get(file.url);
    if have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut response = request.call().map_err(net)?;

    let status = response.status().as_u16();
    let mut out = match status {
        206 if have > 0 => {
            let content_range = response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok());
            if let Some(range) = content_range
                && !range.starts_with(&format!("bytes {have}-"))
            {
                return Err(Error::Net(format!(
                    "{}: unexpected Content-Range {range:?} when resuming at {have}",
                    file.url
                )));
            }
            OpenOptions::new().append(true).open(part_path)?
        }
        200 => {
            have = 0;
            File::create(part_path)?
        }
        // The `.part` already holds the whole file; verification decides whether it is good.
        416 if have > 0 => return Ok(have),
        _ => {
            return Err(Error::Net(format!(
                "{}: unexpected http status {status}",
                file.url
            )));
        }
    };

    let total = response
        .body()
        .content_length()
        .map(|len| have + len)
        .or(file.size);
    progress(have, total);

    let mut reader = response.body_mut().as_reader();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Net(format!("{}: {e}", file.url))),
        };
        out.write_all(&buf[..n])?;
        have += n as u64;
        progress(have, total);
    }
    out.flush()?;
    Ok(have)
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}
