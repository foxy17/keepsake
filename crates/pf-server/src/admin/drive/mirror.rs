use super::super::photo_source::{
    INVALID, PhotoSource, STORAGE, copy_folder, directory, key, read, write,
};
use crate::error::now;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub(super) struct Import {
    folder: String,
    service: bool,
    photo_dir: PathBuf,
    count: usize,
    updated_at: i64,
}

fn root(data: &Path, folder: &str, service: bool) -> PathBuf {
    data.join(".sources/google")
        .join(key(&format!("{service}/{folder}")))
}

pub(super) fn imports(data: &Path) -> Result<Vec<Import>, String> {
    let data = std::path::absolute(data).map_err(|_| STORAGE)?;
    let entries = match fs::read_dir(data.join(".sources/google")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(STORAGE.into()),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|_| STORAGE)?;
        if !entry.file_type().map_err(|_| STORAGE)?.is_dir() {
            continue;
        }
        let path = entry.path();
        let Some(mut item) = read::<Import>(&path.join("import.json"))? else {
            continue;
        };
        if root(&data, &item.folder, item.service) != path {
            return Err(INVALID.into());
        }
        item.photo_dir = path.join("photos");
        found.push(item);
    }
    found.sort_by_key(|i| std::cmp::Reverse(i.updated_at));
    Ok(found)
}

pub(super) async fn sync(
    source: &impl PhotoSource,
    data: &Path,
    folder: &str,
    service: bool,
) -> Result<(), String> {
    let root = root(data, folder, service);
    for path in [
        data.join(".sources"),
        data.join(".sources/google"),
        root.clone(),
    ] {
        directory(&path)?;
    }
    let count = copy_folder(source, &root, folder).await?;
    write(
        &root.join("import.json"),
        &Import {
            folder: folder.into(),
            service,
            photo_dir: root.join("photos"),
            count,
            updated_at: now(),
        },
    )
}
