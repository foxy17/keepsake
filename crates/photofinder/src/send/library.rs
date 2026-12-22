//! The export folder on this computer: what it contains and what the server still needs.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::transfer;

const DATABASE: &str = "data/photofinder.db";

pub struct Item {
    /// Below the export folder, with `/` separators.
    pub path: String,
    pub size: u64,
}

pub struct Library {
    pub root: PathBuf,
    /// Names this export on the server, so parts of different exports never mix.
    pub id: String,
    pub folders: Vec<String>,
    /// The database comes last.
    pub files: Vec<Item>,
}

/// Exports the library into `folder`, or accepts the finished export that is already there.
pub fn prepare(data: &Path, folder: &Path) -> Result<()> {
    if !folder.try_exists()? {
        return transfer::export(data, folder);
    }
    ensure!(
        folder.join(DATABASE).is_file() && folder.join("photos").is_dir(),
        "{} already exists and is not a Keepsake export. Choose a new folder.",
        folder.display()
    );
    println!(
        "Using the export already in {}. To send later changes, choose a new folder.",
        folder.display()
    );
    Ok(())
}

impl Library {
    pub fn scan(root: &Path) -> Result<Library> {
        for journal in ["-wal", "-journal"] {
            ensure!(
                !root.join(format!("{DATABASE}{journal}")).try_exists()?,
                "Keepsake has opened the export in {}. Choose a new folder.",
                root.display()
            );
        }
        let mut folders = Vec::new();
        let mut files = Vec::new();
        for top in ["data", "photos"] {
            let walk = WalkDir::new(root.join(top))
                .follow_root_links(false)
                .sort_by_file_name();
            for entry in walk {
                let entry = entry?;
                let path = portable(entry.path().strip_prefix(root)?)?;
                if entry.file_type().is_dir() {
                    folders.push(path);
                    continue;
                }
                ensure!(
                    entry.file_type().is_file(),
                    "{} is a link or special file, so this is not a Keepsake export",
                    entry.path().display()
                );
                let size = entry.metadata()?.len();
                files.push(Item { path, size });
            }
        }
        files.sort_by_key(|f| f.path == DATABASE);
        Ok(Library {
            root: root.to_path_buf(),
            id: fingerprint(&root.join(DATABASE))?,
            folders,
            files,
        })
    }

    /// The files `received` (path to size) lacks or has with another size.
    pub fn missing(&self, received: &HashMap<String, u64>) -> Vec<&Item> {
        self.files
            .iter()
            .filter(|f| received.get(&f.path) != Some(&f.size))
            .collect()
    }
}

/// `path` with `/` separators, if it can be listed one per line.
fn portable(path: &Path) -> Result<String> {
    let parts: Option<Vec<_>> = path.iter().map(|p| p.to_str()).collect();
    parts
        .map(|p| p.join("/"))
        .filter(|p| !p.contains(char::is_control))
        .with_context(|| format!("Unsupported file name: {path:?}"))
}

/// The first 32 hex digits of the file's SHA-256.
fn fingerprint(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        match file.read(&mut buf)? {
            0 => break,
            n => hasher.update(&buf[..n]),
        }
    }
    Ok(hex::encode(&hasher.finalize()[..16]))
}
