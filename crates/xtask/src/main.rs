//! Developer tasks: `cargo xtask fetch-assets`.

mod sample;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use pf_core::fetch::download_verified;
use pf_core::models::{EXTRA, GLINTR100, RemoteFile, SCRFD_2_5G, SCRFD_10G};

#[derive(Parser)]
#[command(name = "cargo xtask", about = "photofinder developer tasks")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download models and test images into the assets folder ($PF_ASSETS_DIR or <repo>/assets).
    FetchAssets,
    /// Create two local test galleries without personal photos or face models.
    SampleEvent {
        #[arg(default_value = "target/keepsake-sample")]
        directory: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::SampleEvent { directory } => sample::create(&directory),
        Command::FetchAssets => fetch_assets(&pf_core::testing::assets_dir()),
    }
}

macro_rules! insightface_image {
    ($name:literal) => {
        concat!(
            "https://raw.githubusercontent.com/deepinsight/insightface/",
            "c6c3af7bd2d0a0bf4b78c78437357f3521aa5d52/python-package/insightface/data/images/",
            $name
        )
    };
}

const T1: RemoteFile = RemoteFile {
    name: "t1.jpg",
    url: insightface_image!("t1.jpg"),
    sha256: Some("47f682e945b659f93a9e490b9c9c4a2a864abe64dace9e1a2893845ddfd69489"),
    size: None,
};

const TOM_HANKS: RemoteFile = RemoteFile {
    name: "Tom_Hanks_54745.png",
    url: insightface_image!("Tom_Hanks_54745.png"),
    sha256: Some("8545da294e8c7c79911169c3915fed8528f1960cd0ed99b92453788ca4275083"),
    size: None,
};

const LFW_TGZ: RemoteFile = RemoteFile {
    name: "lfw.tgz",
    url: "https://ndownloader.figshare.com/files/5976018",
    sha256: None,
    size: Some(180_566_744),
};

const LFW_PAIRS: RemoteFile = RemoteFile {
    name: "pairs.txt",
    url: "https://ndownloader.figshare.com/files/5976006",
    sha256: Some("ea42330c62c92989f9d7c03237ed5d591365e89b3e649747777b70e692dc1592"),
    size: None,
};

/// The sample event's guests, each with at least 25 LFW images.
const SAMPLE_PEOPLE: [&str; 8] = [
    "George_W_Bush",
    "Colin_Powell",
    "Tony_Blair",
    "Donald_Rumsfeld",
    "Gerhard_Schroeder",
    "Ariel_Sharon",
    "Hugo_Chavez",
    "Serena_Williams",
];
const PHOTOS_PER_PERSON: u32 = 24; // images _0002 ..= _0025
const DISTRACTORS: usize = 100;

/// Written once `lfw.tgz` has been fully extracted, so later runs skip the archive.
const LFW_MARKER: &str = ".extracted";

fn fetch_assets(assets: &Path) -> Result<()> {
    let started = Instant::now();
    println!("assets folder: {}", assets.display());

    let models = assets.join("models");
    for file in [&SCRFD_10G, &SCRFD_2_5G, &GLINTR100]
        .into_iter()
        .chain(EXTRA)
    {
        fetch(file, &models)?;
    }

    let samples = assets.join("samples");
    for file in [&T1, &TOM_HANKS] {
        fetch(file, &samples)?;
    }

    let lfw = assets.join("lfw");
    fetch(&LFW_PAIRS, &lfw)?;
    if lfw.join(LFW_MARKER).is_file() && lfw.join("lfw").is_dir() {
        println!("  {:<24} already extracted", LFW_TGZ.name);
    } else {
        // A stale marker (images deleted) must not survive an interrupted re-extraction.
        if lfw.join(LFW_MARKER).exists() {
            fs::remove_file(lfw.join(LFW_MARKER))?;
        }
        let tgz = fetch(&LFW_TGZ, &assets.join("downloads"))?;
        extract_tgz(&tgz, &lfw)?;
        fs::write(lfw.join(LFW_MARKER), b"")?;
    }

    let photos = build_sample_event(&lfw.join("lfw"), &samples, &assets.join("sample-event"))?;
    println!("  sample-event             {photos} photos");
    println!("done in {:.1}s", started.elapsed().as_secs_f64());
    Ok(())
}

/// Downloads one file with a single in-place progress line.
fn fetch(file: &RemoteFile, dest_dir: &Path) -> Result<PathBuf> {
    let mut started: Option<Instant> = None;
    let mut last_draw: Option<Instant> = None;
    let mut progress = |done: u64, total: Option<u64>| {
        let now = Instant::now();
        let start = *started.get_or_insert(now);
        let finished = total == Some(done);
        if !finished && last_draw.is_some_and(|t| now.duration_since(t).as_millis() < 200) {
            return;
        }
        last_draw = Some(now);
        let secs = now.duration_since(start).as_secs_f64().max(0.001);
        let rate = done as f64 / secs / 1e6;
        let of = total.map_or(String::new(), |t| format!(" / {}", mb(t)));
        print!("\r  {:<24} {}{of}  {rate:.1} MB/s   ", file.name, mb(done));
        let _ = std::io::stdout().flush();
    };
    let result = download_verified(file, dest_dir, &mut progress);
    let downloaded = started.is_some();
    match result {
        Ok(path) => {
            if downloaded {
                println!();
            } else {
                println!("  {:<24} already present", file.name);
            }
            Ok(path)
        }
        Err(e) => {
            if downloaded {
                println!();
            }
            Err(e).with_context(|| format!("downloading {} from {}", file.name, file.url))
        }
    }
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

fn extract_tgz(tgz: &Path, into: &Path) -> Result<()> {
    println!("  extracting {} -> {}", tgz.display(), into.display());
    fs::create_dir_all(into)?;
    let gz = flate2::read::GzDecoder::new(fs::File::open(tgz)?);
    tar::Archive::new(gz)
        .unpack(into)
        .with_context(|| format!("extracting {}", tgz.display()))?;
    Ok(())
}

/// Builds `sample-event/` from LFW and returns the number of photos in it.
fn build_sample_event(lfw_people: &Path, samples: &Path, event: &Path) -> Result<usize> {
    let selfies = event.join("selfies");
    let photos = event.join("photos");
    let distractors = photos.join("distractors");
    let group = photos.join("group");
    for dir in [&selfies, &photos, &distractors, &group] {
        fs::create_dir_all(dir)?;
    }
    let mut count = 0;

    let mut people = Vec::new();
    for person in SAMPLE_PEOPLE {
        let src = lfw_people.join(person);
        copy_if_changed(
            &src.join(format!("{person}_0001.jpg")),
            &selfies.join(format!("{person}.jpg")),
        )?;
        let mut names = Vec::new();
        for n in 2..=PHOTOS_PER_PERSON + 1 {
            let name = format!("{person}_{n:04}.jpg");
            copy_if_changed(&src.join(&name), &photos.join(&name))?;
            names.push(name);
        }
        count += names.len();
        people.push(serde_json::json!({
            "name": person,
            "selfie": format!("selfies/{person}.jpg"),
            "photos": names,
        }));
    }

    for person in single_image_people(lfw_people)?
        .into_iter()
        .take(DISTRACTORS)
    {
        let name = format!("{person}_0001.jpg");
        copy_if_changed(
            &lfw_people.join(&person).join(&name),
            &distractors.join(&name),
        )?;
        count += 1;
    }

    copy_if_changed(&samples.join(T1.name), &group.join(T1.name))?;
    count += 1;

    let labels = serde_json::json!({ "people": people });
    let mut text = serde_json::to_string_pretty(&labels)?;
    text.push('\n');
    if fs::read_to_string(event.join("labels.json"))
        .ok()
        .as_deref()
        != Some(text.as_str())
    {
        fs::write(event.join("labels.json"), text)?;
    }
    Ok(count)
}

/// LFW people (sorted by folder name, byte order) whose folder holds exactly one file.
fn single_image_people(lfw_people: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(lfw_people).with_context(|| lfw_people.display().to_string())? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let files = fs::read_dir(entry.path())?.count();
        if files == 1 {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    if names.len() < DISTRACTORS {
        bail!(
            "{}: only {} single-image people, need {DISTRACTORS}",
            lfw_people.display(),
            names.len()
        );
    }
    Ok(names)
}

/// Copies `src` to `dst` unless `dst` already exists with the same length.
fn copy_if_changed(src: &Path, dst: &Path) -> Result<()> {
    let src_len = fs::metadata(src)
        .with_context(|| format!("missing {}", src.display()))?
        .len();
    if fs::metadata(dst).is_ok_and(|m| m.len() == src_len) {
        return Ok(());
    }
    fs::copy(src, dst)
        .with_context(|| format!("copying {} -> {}", src.display(), dst.display()))?;
    Ok(())
}
