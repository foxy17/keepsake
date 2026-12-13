# Troubleshooting

[All guides](../index.md)

Contents:

- [The black window flashes and closes straight away](#the-black-window-flashes-and-closes-straight-away)
- ["Port 8470 is already in use"](#port-8470-is-already-in-use)
- [Indexing is slow / the graphics card isn't used](#indexing-is-slow-on-windows)
- [iPhone (HEIC) photos](#iphone-heic-photos)
- ["Face models are still loading" for a long time](#face-models-are-still-loading-for-a-long-time)
- [The public link won't start](#the-public-link-wont-start)
- [Guests say the page is closed or locked](#guests-say-the-page-is-closed-or-locked)
- [A guest sees "Your download is already running"](#a-guest-sees-your-download-is-already-running)
- [I forgot the admin password](#i-forgot-the-admin-password)

## The black window flashes and closes straight away

Check the notification area near the Windows clock first. If the Keepsake icon is there,
choose **Open dashboard**. Closing the browser leaves the server running. Choose **Quit
Keepsake** before starting a different version.

If the app exited, use the ZIP download to read the error in a terminal.
Open the Keepsake folder, click the address bar, type `cmd` and press Enter. In the window
that opens, type `Keepsake.exe` and press Enter. The message stays on screen.
If Windows instead says a `.dll` file was not found, the files were separated: unzip the
whole download again and keep every file in the same folder as `Keepsake.exe`.

## "Port 8470 is already in use"

Another program (or a second copy of Keepsake) is using the port. Close the other copy, or
start Keepsake on different ports from a terminal in its folder:

```
Keepsake.exe --port 8480
```

The dashboard is then at <http://localhost:8480/admin/> and guests use port 8481.
A launch override such as `--port` or `PHOTOFINDER_PORT` controls both ports for that run.
In Docker, change the Compose port mappings.

Without an override, change **App settings → Port** while Keepsake runs. Choose two free
consecutive ports. Stop any temporary public link first. Starting it again generates a new URL.
Keepsake checks both ports before switching. A local dashboard follows the change automatically.
Update any SSH forward, direct guest address or reverse proxy that uses the old ports.

## Indexing is slow on Windows

On Windows, Keepsake tries the graphics card first (DirectML). If the card or its driver
can't run the models, Keepsake quietly switches to the CPU. Everything still works; it is
just slower. **Settings > Face recognition** shows what it is currently running on.
To fix it:
- Update your graphics driver from AMD, NVIDIA or Intel.
- On a laptop with two graphics chips, Keepsake uses the main display adapter, which may
  be the slower built-in one.
- Turn off **Use the graphics card (DirectML)** to switch to CPU. Changes to the face
  finder, graphics acceleration and indexing threads apply to new work. Existing jobs
  finish with their current models. During the switch, both model sets can occupy memory.
  If memory is tight, wait for indexing to finish first. A failed switch keeps the old settings.

## iPhone (HEIC) photos

Keepsake reads HEIC/HEIF photos and makes a full-size JPEG copy of each one while it indexes,
in `data\cache\<event>\full\`. Guests see and download the JPEG, named like `IMG_1234.jpg`.
Keepsake never changes the files in your photo folder. The copies need disk space: plan for
about twice the size of your HEIC files. Marking a HEIC photo "Not shared" works as for any
other photo. Camera RAW files and AVIF photos are still skipped. A HEIC that can't be read
is listed under the event's Indexing tab, like any other damaged file. Some HEIF files from
other cameras (for example Canon .HIF photos shot in HDR) carry no ICC colour profile, so their
JPEG copies can look flatter than they did on the camera.

## "Face models are still loading" for a long time

The first run downloads about 280 MB. Check the internet connection; the dashboard shows the
progress and any error. After a failed download, choose **App settings → Retry face recognition**.

## The public link won't start

Check the internet connection. Some company or school networks block Cloudflare tunnels; try
another network. Antivirus software sometimes blocks the downloaded `cloudflared.exe`
(in `data\bin`).

## Guests say the page is closed or locked

Check the event status in the event's **Settings** tab.

## A guest sees "Your download is already running"

On the free public link each guest can download one zip at a time. They should wait for the
first zip to finish, then try again.

## I forgot the admin password

Close Keepsake, move `photofinder.db` from your data folder (normally `%LOCALAPPDATA%\Keepsake`) somewhere safe and start again. This starts from
scratch: you set a new password and recreate the events (the photos themselves are not
affected, and indexing has to run again).
