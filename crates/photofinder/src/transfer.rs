//! Offline export of indexed files and their matching SQLite snapshot.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, ensure};
use pf_core::sources::resolve;
use pf_indexer::{cache_paths, full_copy_path};
use pf_server::guest::{ExactPath, open_inside};
use pf_store::{PhotoFile, Store};

fn copy(root: &Path, relative: &Path, target: &Path, indexed: Option<&PhotoFile>) -> Result<()> {
    let path = root.join(relative);
    let exact = if indexed.is_some() {
        ExactPath::No
    } else {
        ExactPath::Yes
    };
    let (mut source, meta) = open_inside(root, relative.to_str().context("Invalid path")?, exact)?;
    ensure!(
        meta.is_file() && meta.len() > 0,
        "Missing or empty image: {}",
        path.display()
    );
    let modified = meta.modified()?;
    if let Some(photo) = indexed {
        let ms = modified
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        ensure!(
            meta.len() == photo.file_size && ms == photo.mtime_ms as u128,
            "Photo changed since indexing: {}. Rescan on the PC before export.",
            path.display()
        );
    }
    let destination = target.join(relative);
    fs::create_dir_all(destination.parent().context("Invalid output path")?)?;
    let mut output = File::create_new(destination)?;
    let bytes = io::copy(&mut source, &mut output)?;
    ensure!(
        bytes == meta.len() && source.metadata()?.modified()? == modified,
        "File changed during export: {}",
        path.display()
    );
    output.set_modified(modified)?;
    Ok(())
}

pub fn export(data: &Path, destination: &Path) -> Result<()> {
    ensure!(
        !destination.try_exists()?,
        "Choose a new destination. {} already exists.",
        destination.display()
    );
    let parent = destination
        .parent()
        .context("Choose a new destination folder")?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let stage = builder
        .prefix(".keepsake-")
        .tempdir_in(parent)
        .context("Cannot create staging folder. Check the destination parent and free space.")?;
    let out = stage.path().join("data");
    fs::create_dir(&out)?;
    let db = "photofinder.db";
    let (snapshot, events) =
        Store::vps_snapshot(&data.join(db), &out.join(db)).with_context(|| {
            format!(
                "Cannot snapshot {}. Stop Keepsake and check --data-dir.",
                data.join(db).display()
            )
        })?;
    let mut count = 0;
    for event in events {
        let target = stage.path().join("photos").join(event.id.to_string());
        fs::create_dir_all(&target)?;
        let files = snapshot.list_photo_files(event.id)?;
        println!("Copying {} indexed photos for {}", files.len(), event.name);
        for photo in files {
            let (root, below) = resolve(
                Path::new(&event.photo_dir),
                &data.join("uploads"),
                event.id,
                &photo.rel_path,
            );
            let (output, _) = resolve(&target, &out.join("uploads"), event.id, &photo.rel_path);
            ensure!(
                below
                    .split('/')
                    .all(|p| !matches!(p, "" | "." | "..") && !p.contains(['\\', ':'])),
                "Unsafe photo path: {}",
                photo.rel_path
            );
            copy(&root, Path::new(below), &output, Some(&photo))
                .with_context(|| format!("Cannot export {}", root.join(below).display()))?;
            let (thumb, preview) = cache_paths(Path::new(""), event.id, photo.id);
            let full = photo
                .converted
                .then(|| full_copy_path(Path::new(""), event.id, photo.id));
            for file in [thumb, preview].into_iter().chain(full) {
                copy(&data.join("cache"), &file, &out.join("cache"), None).with_context(|| {
                    format!(
                        "Cannot copy {}. Check the cache and rebuild previews before export.",
                        file.display()
                    )
                })?;
            }
            count += 1;
        }
    }
    ensure!(
        count > 0,
        "No indexed photos to export. Check --data-dir and finish indexing first."
    );
    drop(snapshot);
    fs::rename(stage.path(), destination)?;
    let _ = stage.keep();
    println!(
        "Exported {count} photos to {}. Keep private. Includes originals, face data, guest password hashes and sharing links.",
        destination.display()
    );
    Ok(())
}

#[cfg(test)]
pub(crate) fn seed_library(
    data: &Path,
    converted: bool,
) -> Result<(Store, pf_store::EventRow, i64)> {
    use pf_store::{NewEvent, NewPhoto};
    let source = Store::open(&data.join("photofinder.db"))?;
    source.set_setting("admin_password_hash", "private")?;
    let event = source.create_event(NewEvent {
        name: "Party".into(),
        slug: "party".into(),
        photo_dir: data.display().to_string(),
        password_hash: "guest".into(),
        created_at: 1,
    })?;
    let file = data.join("party.jpg");
    fs::write(&file, b"jpg")?;
    let (id, _) = source.insert_photo(
        NewPhoto {
            event_id: event.id,
            rel_path: "party.jpg".into(),
            file_size: 3,
            converted,
            mtime_ms: file
                .metadata()?
                .modified()?
                .duration_since(UNIX_EPOCH)?
                .as_millis() as i64,
            analysis: Some(Default::default()),
            ..Default::default()
        },
        &[],
    )?;
    let (thumb, preview) = cache_paths(&data.join("cache"), event.id, id);
    for path in [thumb, preview] {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, b"preview")?;
    }
    Ok((source, event, id))
}

#[test]
fn export_retains_analysis_and_removes_admin_secrets() -> Result<()> {
    let root = tempfile::tempdir()?;
    let data = root.path();
    let (source, event, id) = seed_library(data, false)?;
    let file = data.join("party.jpg");
    let dest = data.join("export");
    export(data, &dest)?;
    assert!(export(data, &dest).is_err());
    let copy = Store::open(&dest.join("data/photofinder.db"))?;
    assert_eq!(copy.get_setting("admin_password_hash")?, None);
    assert_eq!(copy.get_event(event.id)?.unwrap().photo_dir, "/photos/1");
    assert_eq!(fs::read(dest.join("photos/1/party.jpg"))?, b"jpg");
    assert!(copy.analysis_state(id)?.unwrap().analysis_ver > 0);
    assert_eq!(source.get_event(event.id)?.unwrap(), event);
    fs::write(file, b"changed")?;
    let failed = data.join("failed");
    assert!(export(data, &failed).is_err());
    assert!(!failed.exists());
    Ok(())
}

#[cfg(any(unix, windows))]
#[test]
fn export_rejects_cache_redirects_between_events() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cache = dir.path().join("cache");
    let (_, event, id) = seed_library(dir.path(), true)?;
    let expected = full_copy_path(&cache, event.id, id);
    let other_file = full_copy_path(&cache, event.id + 1, id);
    let other = other_file.parent().unwrap();
    fs::create_dir_all(other)?;
    fs::write(&other_file, b"other event")?;
    let link = expected.parent().unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(other, link)?;
    #[cfg(windows)]
    ensure!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(other)
            .output()?
            .status
            .success()
    );
    let target = dir.path().join("export");
    assert_eq!(fs::read(&expected)?, b"other event");
    let error = export(dir.path(), &target).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(!target.exists());
    assert_eq!(fs::read(other_file)?, b"other event");
    Ok(())
}
