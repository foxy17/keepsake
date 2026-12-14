use anyhow::{Context, Result};
use image::{Rgb, RgbImage};
use pf_core::api::{EventFeaturesPatch, ShareFolderChange};
use pf_store::{EventUpdate, NewEvent, NewPhoto, Store};
use std::{fs, path::Path};

fn numbered_card(n: u32) -> RgbImage {
    let mut image = RgbImage::from_fn(480, 320, |x, y| {
        if x + y < 170 + n * 3 {
            Rgb([245, 188, 77])
        } else if x + y > 590 + n * 2 {
            Rgb([233, 106, 100])
        } else {
            Rgb([24, 56 + (n * 2) as u8, 117])
        }
    });
    let digits = [
        0x7b6f, 0x2492, 0x73e7, 0x73cf, 0x5bc9, 0x79cf, 0x79ef, 0x7249, 0x7bef, 0x7bcf,
    ];
    for (left, digit) in [(157, n / 10), (247, n % 10)] {
        for bit in 0..15 {
            if digits[digit as usize] & (1 << (14 - bit)) != 0 {
                let x = left + bit % 3 * 24;
                let y = 100 + bit / 3 * 24;
                for row in y..y + 24 {
                    for col in x..x + 24 {
                        image.put_pixel(col, row, Rgb([255, 255, 247]));
                    }
                }
            }
        }
    }
    image
}

pub fn create(directory: &Path) -> Result<()> {
    let root = std::path::absolute(directory)?;
    fs::create_dir_all(root.parent().context("Choose a new sample directory")?)?;
    fs::create_dir(&root)
        .context("Choose a new directory. The sample never replaces an existing folder")?;
    let store = Store::open(&root.join("photofinder.db"))?;
    for (slug, name) in [("empty", "Empty album"), ("sample", "Sample album")] {
        let photos = root.join(slug);
        fs::create_dir(&photos)?;
        let event = store.create_event(NewEvent {
            name: name.into(),
            slug: slug.into(),
            photo_dir: photos.to_string_lossy().into_owned(),
            password_hash: "guest-access-without-password".into(),
            created_at: 0,
        })?;
        store.update_event(
            event.id,
            EventUpdate {
                features: Some(EventFeaturesPatch {
                    uploads_enabled: Some(true),
                    upload_max_count: Some(50),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )?;
        if slug == "empty" {
            continue;
        }
        let cache = root.join("cache").join(event.id.to_string());
        for sub in ["thumb", "preview"] {
            fs::create_dir_all(cache.join(sub))?;
        }
        let mut ids = Vec::new();
        for n in 1..=50 {
            let card = numbered_card(n);
            let rel_path = match n {
                49 => "left/duplicate.jpg".to_owned(),
                50 => "right/duplicate.jpg".to_owned(),
                _ => format!("card-{n:02}.{}", if n % 2 == 0 { "png" } else { "jpg" }),
            };
            let path = photos.join(&rel_path);
            fs::create_dir_all(path.parent().unwrap())?;
            card.save(&path)?;
            let (id, _) = store.insert_photo(
                NewPhoto {
                    event_id: event.id,
                    rel_path,
                    file_size: path.metadata()?.len(),
                    mtime_ms: 0,
                    width: 480,
                    height: 320,
                    indexed_at: 0,
                    converted: false,
                    analysis: None,
                },
                &[],
            )?;
            card.save(cache.join("preview").join(format!("{id}.jpg")))?;
            image::imageops::thumbnail(&card, 240, 160)
                .save(cache.join("thumb").join(format!("{id}.jpg")))?;
            ids.push(id);
        }
        let token = format!("{:032x}", rand::random::<u128>());
        store.edit_share_folder(
            event.id,
            ShareFolderChange::Create {
                name: "Three cards".into(),
                ids: ids[..3].to_vec(),
            },
            &token,
        )?;
        println!("Folder: http://127.0.0.1:18471/s/{token}/");
    }
    println!(
        "Run: cargo run -p photofinder --no-default-features -- --no-open --gallery-only --port 18470 --data-dir \"{}\"",
        root.display()
    );
    println!("Albums: http://127.0.0.1:18471/e/sample/ and http://127.0.0.1:18471/e/empty/");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_is_isolated_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("example");
        create(&root).unwrap();
        assert!(create(&root).is_err());
        let store = Store::open(&root.join("photofinder.db")).unwrap();
        let sample = store.get_event_by_slug("sample").unwrap().unwrap();
        let empty = store.get_event_by_slug("empty").unwrap().unwrap();
        assert_eq!(store.count_shared_photos(empty.id).unwrap(), 0);
        assert_eq!(store.count_shared_photos(sample.id).unwrap(), 50);
        assert_eq!(store.share_folders(sample.id).unwrap()[0].ids.len(), 3);
        assert_ne!(
            fs::read(root.join("sample/left/duplicate.jpg")).unwrap(),
            fs::read(root.join("sample/right/duplicate.jpg")).unwrap()
        );
    }
}
