# Back up or move a gallery

[All guides](../index.md) · [Windows storage](windows.md#find-the-data-folder) · [Linux deployment](docker-and-vps.md)

## Choose the right copy

| Goal | What to copy |
| --- | --- |
| Recover from a lost drive or failed upgrade | The entire data folder and every event's original photo folder |
| Move the data folder to another drive | The entire data folder. Leave the originals in place if their paths still work. |
| Serve a prepared gallery on a new Linux server | Use [export-vps](docker-and-vps.md#index-on-your-pc-serve-from-the-vps). It leaves out admin credentials, global settings, guest sessions, logs and pending uploads. |
| Save just the photos guests contributed | Use [Export guest uploads](hosting-an-event.md#letting-guests-add-photos). This gives you approved files only. |

## Make a backup

On a Linux server set up with the `keepsake` command, run `keepsake backup --photos` and copy the file to another computer. `keepsake restore FILE` brings it back. The steps below are for Windows and installations made by hand.

1. In **App settings**, note the data folder and version. Record each event's photo folder. If you use a custom model folder, note that too.
2. Wait for Drive imports, uploads and indexing to finish. Choose **Quit Keepsake** in the tray or run `docker compose stop`. Closing a browser tab leaves the server running.
3. Copy the entire data folder to a new, private backup location. Include the database and any files beside it, the cache and the uploads directory. On Docker, also keep your Compose files, protected `.env` and proxy configuration.
4. Copy the original photo folders separately. Preserve the names and subfolders. The database stores references to those files.
5. Start the original installation again if you still need it. A temporary public link will change.

If you use [Google Drive](google-drive.md), include the hidden `.sources` folder. Protect `connectors` as carefully as a password. It can contain private keys and a Google refresh token.

The backup contains sensitive data, including face information, session keys and guest details. Restrict access. Keep it outside the photo tree and outside any publicly served directory.

## Test a restore

Restore to an empty folder. Keep the backup unchanged. Use the same app version first and keep the test gallery private.

For example, if you restored the data to `D:\Restored\Data`, open PowerShell in the extracted Windows ZIP folder and run the following with the other instance stopped.

```powershell
.\Keepsake.exe --data-dir "D:\Restored\Data" --no-open
```

Open the dashboard address printed in the terminal. If a full backup asks you to set a new admin password, stop and check the data path. A fresh VPS export does ask for a new password.

Before rescanning, confirm that each event points to the correct originals. If a path has changed, open **Event settings**, update the folder and choose **Save details**. Check a thumbnail, a full-size download, a previously hidden photo and a personal link. A preview can still work when the original is missing.

## Change the Windows data folder permanently

After testing the copy, stop Keepsake. Set the Windows user environment variable `PHOTOFINDER_DATA_DIR` to the new data path. Start Keepsake from a new session and check **App settings → Data folder**. You can also pass `--data-dir` each time. Keep the old copy until you have verified the new one.
