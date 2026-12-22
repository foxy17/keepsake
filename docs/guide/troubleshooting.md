# Troubleshooting

[All guides](../index.md) · [Guest help](guest.md) · [Server and network checks](vps-diagnostics.md)

## The dashboard will not open

1. Look for the Keepsake icon near the Windows clock, including hidden icons. Choose **Open dashboard**. A console window can disappear while the server keeps running.
2. On the same computer, try <http://localhost:8470/admin/>. If you changed the port, use that port instead.
3. If the icon is missing, open PowerShell in the extracted ZIP folder and run `.\Keepsake.exe --no-open`. Read the startup message. A missing DLL usually means the ZIP was only partly extracted.

If the dashboard unexpectedly asks you to create a new password, check the [data folder](windows.md#find-the-data-folder) before continuing.

## Port already in use

First check for another running copy. Keepsake needs two consecutive ports, one for the dashboard and one for guests. To use 8480 and 8481 for this run, open PowerShell in the ZIP folder:

```powershell
.\Keepsake.exe --port 8480
```

Open <http://localhost:8480/admin/>. When a launch option or environment variable sets the port, you cannot change it in the dashboard. Docker users should change the [Compose port mappings](docker-and-vps.md#operations).

Without an override, use **App settings → Port**. Choose two free ports and stop any temporary public link first. The dashboard follows the change when opened directly on the host. Update SSH forwarding, direct links or reverse proxies that still use the old ports.

## Indexing is slow on Windows

**App settings → Face recognition** shows whether Keepsake is using DirectML or the CPU. If the graphics driver cannot run the models, Keepsake falls back to the CPU.

- Install the current driver for your graphics card. On laptops, check which adapter drives the main display.
- If graphics acceleration causes errors, turn off **Use the graphics card (DirectML)**.
- If the PC runs low on memory, reduce **Photos indexed at once (CPU threads)**. Wait for a current job to finish before switching models on a low-memory computer.

New jobs use the updated settings. During a switch, old and new models can briefly occupy memory together. If the replacement fails, the previous settings stay active.

## The Indexing tab is missing

Check the dashboard for **Gallery-only mode**. That mode serves already processed photos. To add more, use the [processing computer](docker-and-vps.md#index-on-your-pc-serve-from-the-vps). To process photos on a capable VPS instead, set `KEEPSAKE_GALLERY_ONLY=false` in `.env` and run `keepsake restart`.

## iPhone HEIC photos

**Host indexing:** A build with HEIC support creates a full-size JPEG copy under `cache/<event>/full/` in the data folder. Guests receive that JPEG. The original stays in its folder. Allow extra disk space for the copies.

**Guest uploads:** Choose a JPEG or PNG copy. Changing the file extension does not convert the photo.

For a skipped image, open **Indexing** and read the file error. Run `.\Keepsake.exe formats` in the Windows ZIP folder to check decoder support. Camera RAW and AVIF files are skipped.

## Face recognition will not start

The first model download is about 280 MB. Check the progress and error message in the dashboard. Confirm that the host can reach the internet and write to its data folder. After a failed download, choose **App settings → Retry face recognition**.

## The camera is unavailable

Open the HTTPS invitation in your phone's browser. Allow camera access if you want to take a selfie. You can also choose **Upload a photo instead** or **Choose photo**. Use a clear picture with one face. [Guest instructions](guest.md).

## The invitation stopped working

| What you see | What to check |
| --- | --- |
| Nobody can open the page | Check that the host is awake, online and running Keepsake. If the temporary tunnel restarted, copy a new link from **Sharing**. |
| The page opens but says the album is locked or closed | Check **Event settings** for status and **Link works until**. Locked events let existing guests stay. |
| Only one person cannot open their collection | Check the personal link under **People**. It may have been revoked. Verify that **Person links allowed** is on. |
| The album opens but download buttons are gone | Check **Downloads close at** and the event's download mode. |
| A ZIP is already running | Wait for it to finish or cancel it in the browser before starting another. |
| A custom domain works locally but fails elsewhere | Run the [VPS checks](vps-diagnostics.md) from another network. |

## I forgot the admin password

If you are still signed in and know the current password, change it under **App settings**. A guest password cannot unlock the dashboard.

On a Linux server, run `keepsake password`. For the sign-in the browser asks for before the dashboard, run `keepsake password outer`.

On Windows, leave Keepsake running. Open PowerShell in the extracted Windows package and run `./reset-admin.ps1`. From a source checkout, run `./scripts/reset-admin.ps1`. Enter a new password of at least eight characters when prompted, then sign in again. This signs out all admins and keeps your events, guests and photos.

If you changed the dashboard port or data folder, pass `-Port 8470` or `-DataDir 'D:\Keepsake'` with your own values. Older versions without the recovery endpoint need an update first. Keep the same data folder.

The script writes a one-time code to the data folder and sends it in the `X-Keepsake-Reset` header with a JSON `password` field to `POST /admin/api/reset-password`. Recovery requires a loopback binding and a direct connection to the local dashboard. The public server has no reset route. Restrict write access to the data folder to trusted administrators.

## Server setup or an update stopped

| What you see | What to do |
| --- | --- |
| Setup was closed or the connection dropped | Run the install line again. It continues with your earlier answers. |
| `keepsake: command not found` | Run `~/keepsake/keepsake setup`. It adds the command. |
| Cannot use Docker | Log out of SSH and in again, then repeat the command. |
| An update did not start | The previous version is running again. Nightly updates skip that release. The reason is in `~/keepsake/.keepsake/failed-<version>.log`. |
| Sending a gallery stopped | Run the same `send` line again. Only the missing files are sent. |
| Anything else | Run `keepsake doctor` and follow the [server checks](vps-diagnostics.md). |

## Report a problem

Include the Keepsake version, operating system, install type, the action you took, the exact error and what you expected. Remove guest names, passwords, invitation tokens, private file paths and photos from screenshots or logs. [Search existing issues](https://github.com/foxy17/keepsake/issues) before opening a new one.
