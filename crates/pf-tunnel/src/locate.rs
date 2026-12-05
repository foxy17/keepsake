//! Finding (or downloading) the `cloudflared` executable.

use std::path::{Path, PathBuf};

use pf_core::models::RemoteFile;

/// `cloudflared.exe` on Windows, `cloudflared` elsewhere.
const EXE_NAME: &str = if cfg!(windows) {
    "cloudflared.exe"
} else {
    "cloudflared"
};

#[cfg(windows)]
const CLOUDFLARED: RemoteFile = RemoteFile {
    name: EXE_NAME,
    url: "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe",
    sha256: None,
    size: None,
};

#[cfg(not(windows))]
const CLOUDFLARED: RemoteFile = RemoteFile {
    name: EXE_NAME,
    url: "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64",
    sha256: None,
    size: None,
};

/// Where to download `cloudflared` from for this platform (latest release, no hash).
pub fn cloudflared_download() -> RemoteFile {
    CLOUDFLARED
}

/// Looks for `cloudflared` on `PATH` first, then in `bin_dir`.
pub fn locate_cloudflared(bin_dir: &Path) -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|dir| dir.join(EXE_NAME))
        .find(|p| p.is_file());
    on_path.or_else(|| Some(bin_dir.join(EXE_NAME)).filter(|p| p.is_file()))
}
