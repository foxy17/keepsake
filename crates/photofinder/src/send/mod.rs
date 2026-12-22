//! `Keepsake send`: copies an exported library to a server over SSH. Files the server already
//! has are skipped, so running it again continues an interrupted transfer.

mod archive;
mod library;
mod remote;
#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Context, Result, ensure};

use archive::Progress;
use library::Library;
use remote::Receiver;
pub use remote::{Ssh, parse_host};

const RETRY: &str = "The transfer is not finished. Run the same command again to continue";

/// Room to leave on the server's disk. Below 2 GiB Keepsake pauses guest uploads.
const SPARE: u64 = 1 << 30;

pub fn send(data: &Path, folder: &Path, ssh: &Ssh, replace: bool) -> Result<()> {
    library::prepare(data, folder)?;
    let library = Library::scan(folder)?;
    let receiver = Receiver {
        ssh,
        id: &library.id,
        replace,
    };
    println!(
        "Connecting to {}. A password is asked for twice, an SSH key avoids that.",
        ssh.host
    );
    let received = receiver.upload(|before, free, out| {
        let missing = library.missing(before);
        let size = missing.iter().map(|f| f.size).sum();
        ensure!(
            size + SPARE < free,
            "{} are left to send and the server has {} free",
            archive::megabytes(size),
            archive::megabytes(free)
        );
        println!(
            "{} of {} files are already on the server. Sending {} files, {}.",
            library.files.len() - missing.len(),
            library.files.len(),
            missing.len(),
            archive::megabytes(size)
        );
        archive::write(&library, &missing, out, &mut Progress::new(size))
    })?;
    let missing = library.missing(&received);
    ensure!(
        missing.is_empty(),
        "{RETRY}.\n{} files did not arrive completely, for example {}",
        missing.len(),
        missing[0].path
    );
    println!("All files arrived. Starting the library on the server.");
    receiver.finish().context(RETRY)
}
