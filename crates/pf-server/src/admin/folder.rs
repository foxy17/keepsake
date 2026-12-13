use axum::{Extension, Json};
use std::path::PathBuf;

use crate::auth::AdminSession;
use crate::config::Surface;
use crate::error::{ApiError, ApiResult};

#[derive(serde::Deserialize)]
pub(super) struct Browse {
    path: Option<PathBuf>,
}

#[derive(serde::Serialize)]
pub(super) struct Listing {
    path: PathBuf,
    parent: Option<PathBuf>,
    folders: Vec<PathBuf>,
    drives: Vec<String>,
}

#[cfg(windows)]
fn drives() -> Vec<String> {
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
    // SAFETY: no arguments or pointers. The mask avoids probing disconnected drives.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(index, _)| mask & (1 << index) != 0)
        .map(|(_, letter)| format!("{letter}:\\"))
        .collect()
}

fn browsable(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return false;
    }
    path.is_absolute() && path.to_str().is_some()
}

pub(super) async fn list(
    _: AdminSession,
    Extension(surface): Extension<Surface>,
    super::ApiJson(request): super::ApiJson<Browse>,
) -> ApiResult<Json<Listing>> {
    if surface != Surface::Local {
        return Err(ApiError::not_found());
    }
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        let drives = drives();
        #[cfg(not(windows))]
        let drives = vec!["/".to_string()];
        let candidates = match request.path {
            Some(path) => vec![path],
            None => std::env::home_dir()
                .into_iter()
                .chain(drives.iter().map(PathBuf::from))
                .collect(),
        };
        let (path, entries) = candidates
            .into_iter()
            .filter(|path| browsable(path))
            .find_map(|path| std::fs::read_dir(&path).ok().map(|entries| (path, entries)))
            .ok_or_else(|| {
                super::invalid(
                    "Cannot open this folder. Check the path and permissions or choose Home.",
                )
            })?;
        let mut folders: Vec<_> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .filter(|p| p.to_str().is_some())
            .collect();
        folders.sort_by_cached_key(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
        });
        Ok(Json(Listing {
            parent: path.parent().map(PathBuf::from),
            path,
            folders,
            drives,
        }))
    })
    .await
    .map_err(ApiError::internal)?
}

pub(super) async fn pick(
    _: AdminSession,
    Extension(surface): Extension<Surface>,
) -> ApiResult<Json<Option<String>>> {
    if surface != Surface::Local {
        return Err(ApiError::not_found());
    }
    #[cfg(not(windows))]
    {
        Err(super::invalid("Paste the folder path on this computer."))
    }
    #[cfg(windows)]
    {
        use tokio::process::Command;
        use tokio::sync::Mutex;
        use tokio::time::{Duration, timeout};

        static DIALOG: Mutex<()> = Mutex::const_new(());
        let _guard = DIALOG
            .try_lock()
            .map_err(|_| super::invalid("A folder picker is already open."))?;
        let failed =
            || super::invalid("Could not open the Windows folder picker. Paste the path instead.");
        let shell = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(failed)?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let output = timeout(
            Duration::from_secs(300),
            Command::new(shell)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-STA",
                    "-Command",
                    r#"
                    $ErrorActionPreference = 'Stop'
                    Add-Type -AssemblyName System.Windows.Forms
                    $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
                    $dialog.Description = 'Choose a photo folder for Keepsake'
                    $dialog.ShowNewFolderButton = $false
                    $owner = New-Object System.Windows.Forms.Form
                    $owner.TopMost = $true
                    if ($dialog.ShowDialog($owner) -eq 'OK') {
                        $bytes = [Text.Encoding]::UTF8.GetBytes($dialog.SelectedPath)
                        [Console]::OpenStandardOutput().Write($bytes, 0, $bytes.Length)
                    }
                "#,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| super::invalid("Folder selection timed out. Try again."))?
        .map_err(|_| failed())?;
        if !output.status.success() {
            return Err(failed());
        }
        let path = String::from_utf8(output.stdout).map_err(|_| failed())?;
        Ok(Json((!path.is_empty()).then_some(path)))
    }
}
