//! Finding (or downloading) the `cloudflared` executable.
//!
//! An operator-installed `cloudflared` on `PATH` always wins. Otherwise Keepsake keeps its own
//! copy at `<bin_dir>/cloudflared[.exe]`: a pinned release, chosen by OS and CPU, whose SHA-256
//! is checked both after download and every time a cached copy is reused.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use pf_core::Result;
use pf_core::models::RemoteFile;
use sha2::{Digest, Sha256};

/// The pinned cloudflared release. Bump it together with every hash and size below; they come
/// from the "SHA256 Checksums" list in that release's notes on GitHub.
macro_rules! cloudflared_version {
    () => {
        "2026.12.0"
    };
}

/// The cloudflared release Keepsake downloads.
pub const CLOUDFLARED_VERSION: &str = cloudflared_version!();

/// `cloudflared.exe` on Windows, `cloudflared` elsewhere.
const EXE_NAME: &str = if cfg!(windows) {
    "cloudflared.exe"
} else {
    "cloudflared"
};

/// What a download is saved as before it is renamed to [`EXE_NAME`]. Carries the version so a
/// half-finished `.part` from another release is never resumed into this one.
const DOWNLOAD_NAME: &str = concat!("cloudflared-", cloudflared_version!(), ".download");

/// A pinned release asset: its name on the release page, SHA-256 and size in bytes.
macro_rules! pinned_asset {
    ($asset:literal, $sha256:literal, $size:literal) => {
        RemoteFile {
            name: DOWNLOAD_NAME,
            url: concat!(
                "https://github.com/cloudflare/cloudflared/releases/download/",
                cloudflared_version!(),
                "/",
                $asset
            ),
            sha256: Some($sha256),
            size: Some($size),
        }
    };
}

const WINDOWS_AMD64: RemoteFile = pinned_asset!(
    "cloudflared-windows-amd64.exe",
    "d0e5ea55d46d0d28e5b55029f5a960b08751594634eb75e43652aeeb0082bcba",
    55_584_112
);
const LINUX_AMD64: RemoteFile = pinned_asset!(
    "cloudflared-linux-amd64",
    "55a73f40dfac9bee4a3bde83d8e8ff9364ba35816c4921adca949dc4fb9ba3ef",
    40_420_102
);
const LINUX_ARM64: RemoteFile = pinned_asset!(
    "cloudflared-linux-arm64",
    "113022beb797eb4bb1fa4a32f451aac7ea013dbfad1a55ee22b59c424bf2d373",
    37_846_263
);

/// The pinned cloudflared download for `os`/`arch` (values of `std::env::consts::{OS, ARCH}`),
/// or `None` when Keepsake has none and the operator has to install cloudflared on `PATH`.
pub fn cloudflared_download_for(os: &str, arch: &str) -> Option<RemoteFile> {
    match (os, arch) {
        ("windows", "x86_64") => Some(WINDOWS_AMD64),
        // cloudflared publishes no Windows Arm build; Windows 11 on Arm runs the x64 one.
        ("windows", "aarch64") => Some(WINDOWS_AMD64),
        ("linux", "x86_64") => Some(LINUX_AMD64),
        ("linux", "aarch64") => Some(LINUX_ARM64),
        // macOS builds ship as .tgz archives; Homebrew is the simpler route there.
        _ => None,
    }
}

/// The pinned cloudflared download for the platform this binary was compiled for.
pub fn cloudflared_download() -> Option<RemoteFile> {
    cloudflared_download_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// The error shown when there is no pinned download for `os`/`arch`.
pub fn unsupported_platform_message(os: &str, arch: &str) -> String {
    let how = if os == "macos" {
        "install it with `brew install cloudflared`"
    } else {
        "install it from https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/"
    };
    format!(
        "Keepsake cannot download cloudflared for {os}/{arch}; {how} and make sure it is on PATH, \
         then start the public link again"
    )
}

/// `cloudflared` from `PATH`, if the operator installed one.
pub fn cloudflared_on_path() -> Option<PathBuf> {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|dir| dir.join(EXE_NAME))
        .find(|p| p.is_file())
}

/// Makes `<bin_dir>/cloudflared[.exe]` the build `remote` describes and returns its path.
/// Blocking.
///
/// Reuses the cached file when its SHA-256 matches `remote.sha256`. Otherwise (missing, another
/// version, damaged) deletes it, calls `downloading`, downloads `remote` with
/// [`pf_core::fetch::download_verified`] (which checks size and hash) and moves it into place.
pub fn install_cloudflared(
    bin_dir: &Path,
    remote: &RemoteFile,
    downloading: &mut dyn FnMut(),
) -> Result<PathBuf> {
    let dest = bin_dir.join(EXE_NAME);
    match (sha256_file(&dest), remote.sha256) {
        (Ok(actual), Some(expected)) if actual.eq_ignore_ascii_case(expected) => {
            return Ok(dest);
        }
        (Ok(_), _) => {
            tracing::info!(path = %dest.display(), "cached cloudflared is not the pinned build; replacing it");
            fs::remove_file(&dest)?;
        }
        (Err(e), _) if e.kind() == ErrorKind::NotFound => {}
        (Err(e), _) => return Err(e.into()),
    }

    downloading();
    fs::create_dir_all(bin_dir)?;
    // A finished download left over from an interrupted earlier run is not trusted blindly:
    // `download_verified` would return it without checking its hash.
    match fs::remove_file(bin_dir.join(remote.name)) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let downloaded = pf_core::fetch::download_verified(remote, bin_dir, &mut |_, _| {})?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&downloaded, fs::Permissions::from_mode(0o755))?;
    }
    fs::rename(&downloaded, &dest)?;
    Ok(dest)
}

/// Lower-case hex SHA-256 of the file at `path`.
fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;
    use pf_core::Error;

    // sha256(b"hello")
    const HELLO_SHA: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    fn asset_name(remote: &RemoteFile) -> &str {
        remote.url.rsplit('/').next().unwrap()
    }

    #[test]
    fn picks_the_asset_for_each_supported_target() {
        let cases = [
            ("windows", "x86_64", "cloudflared-windows-amd64.exe"),
            ("windows", "aarch64", "cloudflared-windows-amd64.exe"),
            ("linux", "x86_64", "cloudflared-linux-amd64"),
            ("linux", "aarch64", "cloudflared-linux-arm64"),
        ];
        for (os, arch, asset) in cases {
            let remote = cloudflared_download_for(os, arch)
                .unwrap_or_else(|| panic!("no download for {os}/{arch}"));
            assert_eq!(asset_name(&remote), asset, "{os}/{arch}");
            assert_eq!(
                remote.url,
                format!(
                    "https://github.com/cloudflare/cloudflared/releases/download/{CLOUDFLARED_VERSION}/{asset}"
                )
            );
        }
    }

    #[test]
    fn unsupported_targets_have_no_download() {
        for (os, arch) in [
            ("macos", "x86_64"),
            ("macos", "aarch64"),
            ("linux", "x86"),
            ("linux", "arm"),
            ("windows", "x86"),
            ("freebsd", "x86_64"),
        ] {
            assert_eq!(cloudflared_download_for(os, arch), None, "{os}/{arch}");
        }
    }

    #[test]
    fn unsupported_message_says_to_install_on_path() {
        let mac = unsupported_platform_message("macos", "aarch64");
        assert!(mac.contains("macos/aarch64"), "{mac}");
        assert!(mac.contains("brew install cloudflared"), "{mac}");
        assert!(mac.contains("PATH"), "{mac}");
        let other = unsupported_platform_message("freebsd", "x86_64");
        assert!(other.contains("developers.cloudflare.com"), "{other}");
        assert!(other.contains("PATH"), "{other}");
    }

    #[test]
    fn every_pinned_asset_is_versioned_and_verified() {
        for remote in [WINDOWS_AMD64, LINUX_AMD64, LINUX_ARM64] {
            assert!(
                remote
                    .url
                    .contains(&format!("/download/{CLOUDFLARED_VERSION}/"))
            );
            assert!(!remote.url.contains("/latest/"));
            let sha = remote.sha256.expect("sha256");
            assert_eq!(sha.len(), 64, "{sha}");
            assert!(
                sha.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
            assert!(remote.size.is_some_and(|s| s > 1_000_000));
            assert_eq!(remote.name, DOWNLOAD_NAME);
        }
    }

    #[test]
    fn host_download_matches_compile_target() {
        assert_eq!(
            cloudflared_download(),
            cloudflared_download_for(std::env::consts::OS, std::env::consts::ARCH)
        );
    }

    fn served(server: &MockServer, sha256: &'static str) -> RemoteFile {
        RemoteFile {
            name: DOWNLOAD_NAME,
            url: Box::leak(server.url("/cloudflared").into_boxed_str()),
            sha256: Some(sha256),
            size: Some(5),
        }
    }

    #[test]
    fn downloads_when_nothing_is_cached() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/cloudflared");
            then.status(200).body("hello");
        });
        let dir = tempfile::tempdir().unwrap();
        let mut downloads = 0;

        let path = install_cloudflared(dir.path(), &served(&server, HELLO_SHA), &mut || {
            downloads += 1
        })
        .unwrap();

        assert_eq!(path, dir.path().join(EXE_NAME));
        assert_eq!(fs::read(&path).unwrap(), b"hello");
        assert_eq!((downloads, mock.calls()), (1, 1));
        let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(left.len(), 1, "only the executable is left: {left:?}");
    }

    #[test]
    fn reuses_a_cached_copy_with_the_pinned_hash() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/cloudflared");
            then.status(200).body("hello");
        });
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(EXE_NAME), b"hello").unwrap();
        let mut downloads = 0;

        let path = install_cloudflared(dir.path(), &served(&server, HELLO_SHA), &mut || {
            downloads += 1
        })
        .unwrap();

        assert_eq!(path, dir.path().join(EXE_NAME));
        assert_eq!((downloads, mock.calls()), (0, 0));
    }

    #[test]
    fn replaces_a_cached_copy_of_another_build() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/cloudflared");
            then.status(200).body("hello");
        });
        let dir = tempfile::tempdir().unwrap();
        // e.g. an unpinned "latest" download from an older Keepsake.
        fs::write(dir.path().join(EXE_NAME), b"older cloudflared").unwrap();

        let path =
            install_cloudflared(dir.path(), &served(&server, HELLO_SHA), &mut || {}).unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"hello");
        assert_eq!(mock.calls(), 1);
    }

    #[test]
    fn hash_mismatch_is_an_error_and_installs_nothing() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/cloudflared");
            then.status(200).body("HELLO");
        });
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(EXE_NAME), b"older cloudflared").unwrap();

        let err =
            install_cloudflared(dir.path(), &served(&server, HELLO_SHA), &mut || {}).unwrap_err();

        assert!(
            matches!(&err, Error::Net(m) if m.contains("sha256 mismatch")),
            "got {err:?}"
        );
        let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert!(left.is_empty(), "nothing is left behind: {left:?}");
    }

    #[test]
    fn a_leftover_finished_download_is_fetched_again() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/cloudflared");
            then.status(200).body("hello");
        });
        let dir = tempfile::tempdir().unwrap();
        // Same size as the pinned file, wrong bytes: must not be moved into place unchecked.
        fs::write(dir.path().join(DOWNLOAD_NAME), b"HELLO").unwrap();

        let path =
            install_cloudflared(dir.path(), &served(&server, HELLO_SHA), &mut || {}).unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"hello");
        assert_eq!(mock.calls(), 1);
    }

    /// Downloads the real pinned asset for this host and checks its size and hash.
    /// `cargo test -p pf-tunnel -- --ignored real_pinned_download_verifies`
    #[test]
    #[ignore = "needs internet; downloads ~40-55 MB"]
    fn real_pinned_download_verifies() {
        let remote = cloudflared_download().expect("a pinned download for this host");
        let dir = tempfile::tempdir().unwrap();

        let path = install_cloudflared(dir.path(), &remote, &mut || {}).unwrap();

        assert_eq!(fs::metadata(&path).unwrap().len(), remote.size.unwrap());
        assert_eq!(sha256_file(&path).unwrap(), remote.sha256.unwrap());
        println!(
            "verified {} ({} bytes, sha256 {})",
            remote.url,
            remote.size.unwrap(),
            remote.sha256.unwrap()
        );
    }
}
