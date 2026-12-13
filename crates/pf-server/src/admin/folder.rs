use axum::{Extension, Json};

use crate::auth::AdminSession;
use crate::config::Surface;
use crate::error::{ApiError, ApiResult};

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
                    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
                    $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
                    $dialog.Description = 'Choose a photo folder for Keepsake'
                    $dialog.ShowNewFolderButton = $false
                    $owner = New-Object System.Windows.Forms.Form
                    $owner.TopMost = $true
                    if ($dialog.ShowDialog($owner) -eq 'OK') {
                        [Console]::Write($dialog.SelectedPath)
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
