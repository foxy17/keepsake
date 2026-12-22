//! The tar stream sent to the server, and its progress line.

use std::io::{self, BufWriter, IsTerminal, Read, Write};
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use pf_server::guest::{ExactPath, open_inside};
use tar::{Builder, EntryType, Header};

use super::library::{Item, Library};

/// Writes every folder and then `files`, in order.
pub fn write(
    library: &Library,
    files: &[&Item],
    out: &mut impl Write,
    progress: &mut Progress,
) -> Result<()> {
    // Dropping a tar builder ends the archive with zeros. After a read error they could fill up
    // the unfinished file to its full size on the server, so only a complete archive is ended.
    let mut tar = ManuallyDrop::new(Builder::new(BufWriter::with_capacity(256 * 1024, out)));
    for folder in &library.folders {
        let mut header = header(EntryType::Directory, 0o700, 0);
        tar.append_data(&mut header, folder, io::empty())?;
    }
    for file in files {
        append(&mut tar, library, file, progress)
            .with_context(|| format!("Cannot send {}", file.path))?;
    }
    ManuallyDrop::into_inner(tar).into_inner()?.flush()?;
    progress.finish();
    Ok(())
}

fn append(
    tar: &mut Builder<impl Write>,
    library: &Library,
    item: &Item,
    progress: &mut Progress,
) -> Result<()> {
    const CHANGED: &str = "The file changed while it was being sent";
    // Refuses links, also ones that appeared after the scan.
    let (file, meta) = open_inside(&library.root, &item.path, ExactPath::Yes)?;
    ensure!(meta.len() == item.size, CHANGED);
    let modified = meta.modified()?;
    let since_epoch = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
    // The plain header only has whole seconds, and the indexer compares milliseconds.
    let precise = format!(
        "{}.{:09}",
        since_epoch.as_secs(),
        since_epoch.subsec_nanos()
    );
    tar.append_pax_extensions([("mtime", precise.as_bytes())])?;
    let mut header = header(EntryType::Regular, 0o600, item.size);
    header.set_mtime(since_epoch.as_secs());
    let mut data = Counted {
        file: (&file).take(item.size),
        progress,
    };
    tar.append_data(&mut header, &item.path, &mut data)?;
    let after = file.metadata()?;
    ensure!(
        data.file.limit() == 0 && after.len() == item.size && after.modified()? == modified,
        CHANGED
    );
    Ok(())
}

fn header(kind: EntryType, mode: u32, size: u64) -> Header {
    let mut header = Header::new_ustar();
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_size(size);
    header
}

struct Counted<'a, R> {
    file: io::Take<R>,
    progress: &'a mut Progress,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.progress.add(n as u64);
        Ok(n)
    }
}

/// A line that updates in place, on a terminal only.
pub struct Progress {
    total: u64,
    sent: u64,
    terminal: bool,
    drawn: Option<Instant>,
}

impl Progress {
    pub fn new(total: u64) -> Progress {
        Progress {
            total,
            sent: 0,
            terminal: io::stdout().is_terminal(),
            drawn: None,
        }
    }

    fn add(&mut self, bytes: u64) {
        self.sent += bytes;
        let due = |t: Instant| t.elapsed() >= Duration::from_millis(250);
        if self.terminal && self.drawn.is_none_or(due) {
            self.draw();
            self.drawn = Some(Instant::now());
        }
    }

    fn finish(&self) {
        if self.terminal && self.total > 0 {
            self.draw();
        }
    }

    fn draw(&self) {
        print!("\r{}   ", self.line());
        let _ = io::stdout().flush();
    }

    fn line(&self) -> String {
        let percent = (self.sent * 100).checked_div(self.total).unwrap_or(100);
        format!(
            "{percent:3}%  {} of {}",
            megabytes(self.sent),
            megabytes(self.total)
        )
    }
}

/// Ends the line, so that an error message starts on its own.
impl Drop for Progress {
    fn drop(&mut self) {
        if self.drawn.is_some() {
            println!();
        }
    }
}

pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

#[test]
fn progress_line() {
    let mut progress = Progress::new(0);
    progress.terminal = false;
    assert_eq!(progress.line(), "100%  0.0 MB of 0.0 MB");
    progress.total = 2_000_000;
    progress.add(500_000);
    assert_eq!(progress.line(), " 25%  0.5 MB of 2.0 MB");
}
