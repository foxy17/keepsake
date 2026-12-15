# Start on Windows

[All guides](../index.md) · [FAQ](faq.md)

Use Windows 10 or 11 on an x64 PC. Before using face recognition, read the [model terms](model-licence.md).

## Start with Windows

The desktop app starts in the system tray when you sign in to Windows. This is on by default after you open Keepsake once. It does not open a browser at sign-in. Use the tray icon near the clock to open the dashboard or quit.

To turn it off, open **App settings → This computer** and clear **Start Keepsake when I sign in to Windows**. This applies to your Windows account. If Windows disables the entry in **Settings → Apps → Startup**, enable it there too. After moving the ZIP installation or downloading a new version, open it once to update the startup path.

Console runs, gallery-only servers and launches with a fixed port leave Windows startup alone. A named Cloudflare tunnel still needs its own connector running.

## Open the dashboard

1. Get the Windows EXE from [Keepsake releases](https://github.com/foxy17/keepsake/releases). Use the ZIP if you want to run commands from a terminal. Extract the entire ZIP and keep the DLLs beside `Keepsake.exe`.
2. Double-click the EXE. The standalone download unpacks its runtime under `%LOCALAPPDATA%\Keepsake\runtime`. Open the dashboard from the Keepsake icon near the clock if the browser does not open.
3. Set your admin password. Keep it private. Guests use a different password if you set one for the event.

The dashboard normally opens at <http://localhost:8470/admin/>. That address works on the PC running Keepsake. Your guests need the link from **Sharing**.

## Make a test event

1. Put a few photos you have permission to share in a new folder, for example `D:\Photos\Test`. Include one clear portrait and a group photo.
2. In **Events**, choose **New event** if you already have an album. Enter a name. Choose **Browse folders…**, open the folder and select **Use this folder**. You can also paste a path from File Explorer. Keepsake includes subfolders.
3. Enter an optional guest password and choose **Create event**. If you leave it blank, anyone with the link can enter an open event.
4. Open **Indexing → Start indexing**. The first model download needs about 280 MB. Wait for indexing to finish, check any skipped files, then open **Photos**.
5. Select a single shared photo and choose **Set as event banner**. Anyone opening the invitation can see this image before entering a password.
6. Follow the [sharing guide](sharing-links.md). Open the invitation on a phone, sign in as a guest and try saving one photo.

To add more pictures later, put them in the same folder and choose **Indexing → Rescan folder**. Check [visibility](hosting-an-event.md#choosing-what-guests-see) again after a rescan.

## Change settings while Keepsake runs

| Change | What happens |
| --- | --- |
| **App settings** → indexing threads, face finder or DirectML | New work uses the new settings. Running work keeps its current models. If a replacement fails to load, the previous settings stay active. |
| **App settings → Port** | Keepsake checks two consecutive ports and moves both listeners. The local dashboard follows. Stop a temporary public link first. A launch override or Docker controls its own ports. |
| **Event settings** → guest theme | Changes what guests see. The dashboard theme belongs to your browser under **App settings**. |
| **Rename event** → **Save details** | Updates the displayed name. The link keeps its original ending. |

## Stop or reopen Keepsake

Closing the browser leaves the gallery online. Click the Keepsake icon in the notification area near the clock. If you cannot see it, open the hidden icons menu. Choose **Open dashboard** to return or **Quit Keepsake** to stop the server. If you used a temporary link, send a new invitation the next time you start it.

## Find the data folder

Check **App settings → Data folder**. New installations normally use `%LOCALAPPDATA%\Keepsake`. An older installation may still use a `data` folder beside the EXE. Keep this folder separate from the photos you index.

[Back up or move the data](backup.md) before changing drives or upgrading.
