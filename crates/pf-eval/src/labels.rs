//! The `labels.json` format written by `cargo xtask fetch-assets`:
//! `{"people":[{"name","selfie","photos":[…]}]}`. Selfie paths are relative to the labels
//! file's folder, photo paths relative to the photos folder.

use std::path::Path;

use pf_core::{Error, Result};
use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct Labels {
    pub people: Vec<Person>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Person {
    pub name: String,
    pub selfie: String,
    #[serde(default)]
    pub photos: Vec<String>,
}

/// Reads and parses a labels file.
pub fn load_labels(path: &Path) -> Result<Labels> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::Invalid(format!("cannot read labels {}: {e}", path.display())))?;
    serde_json::from_str(&text)
        .map_err(|e| Error::Invalid(format!("invalid labels {}: {e}", path.display())))
}

/// A photo path as the key used for matching: forward slashes, no leading `./`.
pub(crate) fn photo_key(rel: &str) -> String {
    let key = rel.replace('\\', "/");
    key.strip_prefix("./").unwrap_or(&key).to_string()
}
