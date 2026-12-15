use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Serialize;
use sha2::{Digest, Sha256};

pub(super) const STORAGE: &str =
    "Cannot update the local photo copy. Check disk space and permissions in the data folder.";
pub(super) const INVALID: &str =
    "The imported folder has changed on disk. Check the local copy before retrying.";

pub(super) struct RemotePhoto {
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
    pub version: String,
    pub size: u64,
}

pub(super) trait PhotoSource: Sync {
    fn list(&self, folder: &str) -> impl Future<Output = Result<Vec<RemotePhoto>, String>> + Send;
    fn download(
        &self,
        photo: &RemotePhoto,
        path: &Path,
    ) -> impl Future<Output = Result<(), String>> + Send;
}

pub(super) fn key(text: &str) -> String {
    hex::encode(&Sha256::digest(text.as_bytes())[..12])
}

pub(super) fn directory(path: &Path) -> Result<(), String> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(path).map_err(|_| STORAGE)?;
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err(INVALID.into());
            }
            Ok(())
        }
        Err(_) => Err(STORAGE.into()),
    }
}

pub(super) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .map(Some)
            .map_err(|_| INVALID.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(STORAGE.into()),
    }
}

pub(super) fn write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
    serde_json::to_writer(&mut temp, value).map_err(|_| STORAGE)?;
    temp.as_file().sync_all().map_err(|_| STORAGE)?;
    temp.persist(path).map_err(|_| STORAGE)?;
    Ok(())
}

fn clean(name: &str) -> String {
    let mut part: String = name
        .chars()
        .take(64)
        .map(|c| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    part.truncate(part.trim_end().len());
    if part.is_empty()
        || matches!(
            part.to_ascii_uppercase().as_str(),
            "AUX" | "PRN" | "CON" | "NUL"
        )
        || part.to_ascii_uppercase().starts_with("COM")
        || part.to_ascii_uppercase().starts_with("LPT")
    {
        part.insert(0, '_');
    }
    part
}

fn relative(photo: &RemotePhoto) -> Result<PathBuf, String> {
    let (stem, ext) = photo.name.rsplit_once('.').ok_or(INVALID)?;
    if !pf_imaging::is_supported(Path::new(&photo.name))
        || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(INVALID.into());
    }
    let mut path: PathBuf = photo.folders.iter().map(|part| clean(part)).collect();
    // A changed original must never be served under the previous photo's guest grants.
    let suffix = key(&format!("{}:{}", photo.id, photo.version));
    path.push(format!("{}-{suffix}.{ext}", clean(stem)));
    Ok(path)
}

fn checked_path(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(INVALID.into());
    }
    let mut dir = root.to_owned();
    for part in relative.parent().ok_or(INVALID)? {
        dir.push(part);
        directory(&dir)?;
    }
    Ok(root.join(relative))
}

fn complete(path: &Path, size: u64) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() == size => Ok(true),
        Ok(_) => Err(INVALID.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(STORAGE.into()),
    }
}

struct Plan {
    files: BTreeMap<String, PathBuf>,
    downloads: Vec<(RemotePhoto, PathBuf)>,
    changes: Vec<(PathBuf, PathBuf)>,
}

fn plan(root: &Path, photos: Vec<RemotePhoto>) -> Result<Plan, String> {
    if photos.is_empty() {
        return Err(
            "No supported photos found. Check the folder and its sharing permissions.".into(),
        );
    }
    let target = root.join("photos");
    let staging = root.join(".incoming");
    let archive = root.join(".previous");
    for path in [&target, &staging, &archive] {
        directory(path)?;
    }
    let mut files: BTreeMap<String, PathBuf> = read(&root.join("files.json"))?.unwrap_or_default();
    let mut changes = Vec::new();
    let mut downloads = Vec::new();
    let mut needed = 0u64;
    for photo in photos {
        let path = relative(&photo)?;
        let dest = checked_path(&target, &path)?;
        let previous = files.insert(photo.id.clone(), path.clone());
        if !complete(&dest, photo.size)? {
            let tmp = staging.join(path.file_name().ok_or(INVALID)?);
            if !complete(&tmp, photo.size)? {
                needed = needed.saturating_add(photo.size);
                downloads.push((photo, tmp.clone()));
            }
            changes.push((tmp, dest));
        }
        if let Some(previous) = previous
            && previous != path
        {
            changes.push((
                checked_path(&target, &previous)?,
                checked_path(&archive, &previous)?,
            ));
        }
    }
    if needed > 0
        && crate::uploads::free_space(root)
            .is_some_and(|free| free < needed.saturating_add(64 * 1024 * 1024))
    {
        return Err("Free up space on the data volume, then refresh the folder.".into());
    }
    Ok(Plan {
        files,
        downloads,
        changes,
    })
}

pub(super) async fn copy_folder(
    source: &impl PhotoSource,
    root: &Path,
    folder: &str,
) -> Result<usize, String> {
    let photos = source.list(folder).await?;
    let dir = root.to_owned();
    let Plan {
        files,
        downloads,
        changes,
    } = tokio::task::spawn_blocking(move || plan(&dir, photos))
        .await
        .map_err(|_| STORAGE)??;
    for (photo, tmp) in downloads {
        source.download(&photo, &tmp).await?;
        if !complete(&tmp, photo.size)? {
            return Err(STORAGE.into());
        }
    }
    let index = root.join("files.json");
    tokio::task::spawn_blocking(move || {
        for (from, to) in changes {
            if from.try_exists().map_err(|_| STORAGE)? {
                fs::rename(from, to).map_err(|_| STORAGE)?;
            }
        }
        write(&index, &files)?;
        Ok(files.len())
    })
    .await
    .map_err(|_| STORAGE)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Album {
        version: u8,
        fail_second: bool,
        downloads: AtomicUsize,
    }

    impl PhotoSource for Album {
        async fn list(&self, _: &str) -> Result<Vec<RemotePhoto>, String> {
            Ok(["a", "b"]
                .into_iter()
                .map(|id| RemotePhoto {
                    id: id.into(),
                    version: self.version.to_string(),
                    size: 1,
                    folders: vec!["..".into(), "C:/another".into(), "CON".into()],
                    name: "../same.jpg".into(),
                })
                .collect())
        }

        async fn download(&self, photo: &RemotePhoto, path: &Path) -> Result<(), String> {
            if self.fail_second && photo.id == "b" {
                return Err("offline".into());
            }
            self.downloads.fetch_add(1, Ordering::SeqCst);
            fs::write(path, [self.version]).unwrap();
            Ok(())
        }
    }

    #[tokio::test]
    async fn interrupted_refresh_preserves_the_index_and_reuses_completed_downloads() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut album = Album {
            version: 1,
            fail_second: false,
            downloads: AtomicUsize::new(0),
        };
        assert_eq!(copy_folder(&album, dir, "album").await.unwrap(), 2);
        let original: BTreeMap<String, PathBuf> = read(&dir.join("files.json")).unwrap().unwrap();
        assert_ne!(original["a"], original["b"]);
        let photos = dir.join("photos");
        for path in original.values() {
            assert!(
                photos
                    .join(path)
                    .canonicalize()
                    .unwrap()
                    .starts_with(photos.canonicalize().unwrap())
            );
        }
        album.version = 2;
        album.fail_second = true;
        assert_eq!(
            copy_folder(&album, dir, "album").await.unwrap_err(),
            "offline"
        );
        assert_eq!(
            read::<BTreeMap<String, PathBuf>>(&dir.join("files.json"))
                .unwrap()
                .unwrap(),
            original
        );
        for path in original.values() {
            assert_eq!(fs::read(photos.join(path)).unwrap(), [1]);
        }
        album.fail_second = false;
        copy_folder(&album, dir, "album").await.unwrap();
        let updated: BTreeMap<String, PathBuf> = read(&dir.join("files.json")).unwrap().unwrap();
        for (id, path) in updated {
            assert_ne!(path, original[&id]);
            assert!(!photos.join(&original[&id]).exists());
            assert_eq!(fs::read(photos.join(path)).unwrap(), [2]);
        }
        assert_eq!(album.downloads.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn a_redirected_manifest_path_cannot_retire_an_unrelated_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(checked_path(dir.path(), Path::new("../elsewhere.jpg")).is_err());
        assert!(checked_path(dir.path(), dir.path()).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), dir.path().join("link")).unwrap();
            assert!(checked_path(dir.path(), Path::new("link/file.jpg")).is_err());
        }
    }
}
