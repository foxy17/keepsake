<p align="center">
  <img src="docs/images/keepsake-banner.png" alt="Keepsake" width="100%">
</p>

# Keepsake

[![Tests on main](https://img.shields.io/github/actions/workflow/status/foxy17/keepsake/ci.yml?branch=main&label=tests)](https://github.com/foxy17/keepsake/actions/workflows/ci.yml)
[![Rust line coverage 92.37%](https://img.shields.io/badge/Rust_lines-92.37%25-28754e)](docs/guide/building-from-source.md#tests-and-coverage)
[![Web line coverage 89.80%](https://img.shields.io/badge/web_lines-89.80%25-28754e)](docs/guide/building-from-source.md#tests-and-coverage)

Event photos, shared with every guest.

You point Keepsake at the folder of photos from your wedding or engagement on your own PC. It gives
you a link and a password to send to your guests. Each guest opens the link on their phone and gets
the photos they are in, picked out for them; they find them with one quick selfie. They can also
browse the whole album if you allow it, and download single photos or a zip.

You decide what is shared: mark any photo, or a whole folder, as "Not shared" and no guest can see
or download it.

I built it for my own engagement because Kwikpic and similar apps charge per event. With
Keepsake you pay nothing and the photos never leave your computer.

| | |
|---|---|
| **Guests** | Their own photos, picked out by a selfie. Password page, "show more / fewer", full album, pick photos and download one or a zip |
| **You** | Dashboard with events, passwords, choose which photos are shared, live viewers, access log (CSV export), revoke a guest, view-only mode |
| **Matching** | SCRFD face detector + ArcFace (glintr100), run locally on your graphics card (DirectML) or CPU |
| **People** | Faces grouped into people for you to correct and name, person and family links, family views for guests, similar shots stacked |
| **Sharing** | One click starts a Cloudflare quick tunnel. No router setup, no account, HTTPS link |
| **Size** | One Rust program with the web app built in. Windows exe or Docker |

Rough numbers from my PC: 10,000 photos at 24 MP index in about 10 minutes on the graphics
card, or about an hour on the CPU alone. The link stays up only while the program runs; close
it and the gallery goes offline.

Supported photos: JPEG, PNG and HEIC/HEIF (iPhone). Camera RAW files are skipped. See
[iPhone (HEIC) photos](docs/guide/troubleshooting.md#iphone-heic-photos) for what Keepsake does
with HEIC files.

**Licence note:** the face models allow non-commercial use only. Fine for your own wedding,
not for paid photography work. See [Model licence](docs/guide/model-licence.md).

---

## Quick start on Windows

You need Windows 10 or 11 (64-bit) and an internet connection the first time.

1. **Download** `keepsake-vX.Y.Z-windows-x64.exe` (X.Y.Z is the version) from the
   [Releases](../../releases) page, or [build it yourself](docs/guide/building-from-source.md).
   The same page has `SHA256SUMS.txt`, with which you can check the download.
2. **Save the EXE anywhere.** It unpacks its runtime into `%LOCALAPPDATA%\Keepsake\runtime`
   on first launch. The ZIP is an alternative for command-line use. Extract it and keep
   the DLLs with `Keepsake.exe`.
   New installations store the database, models and previews in `%LOCALAPPDATA%\Keepsake`.
   To choose another drive, use `Keepsake.exe --data-dir "D:\KeepsakeData"` or set
   the user environment variable `PHOTOFINDER_DATA_DIR` for double-click launches.
   Keep data outside synced folders and the photos being indexed. When upgrading, Keepsake
   still uses an existing `data\photofinder.db` beside the exe. If extracting to a new
   location, point it at the old data directory before starting.
3. **Double-click the downloaded EXE.**
   - If Windows says "Windows protected your PC", click **More info**, then **Run anyway**.
     This appears because the app isn't signed by a big publisher.
   - Keepsake runs in the Windows notification area. Closing the browser leaves the gallery
     online. Click the Keepsake icon near the clock (check hidden icons) and choose
     **Open dashboard** to return or **Quit Keepsake** to stop sharing.
   - Your web browser opens the dashboard. If it doesn't, go to
     <http://localhost:8470/admin/>.
4. **Choose an admin password.** This protects the dashboard. Guests never see it.
5. **Wait for the face models.** The first time, Keepsake downloads its face recognition
   models (about 280 MB). The dashboard shows the progress. You can carry on meanwhile.
6. **Create an event.** Under **Events**, fill in:
   - **Event name**, for example "Priya & Sam's engagement".
   - **Photo folder on this computer**. Use **Browse folders…** in the local dashboard or paste a path such as `D:\Photos\Engagement`. Subfolders are
     included. Keepsake only reads your photos; it never changes, moves or deletes them.
   - **Guest password (optional)**. Leave it blank to allow anyone with the link to enter.
7. **Index the photos.** Open the event and click **Start indexing** on the Indexing tab.
   This finds the faces in every photo. It can take a while for thousands of photos, but
   guests can already search the photos that are done.
8. **Share the link.** Open the **Sharing** tab and click **Start public link**. After a few
   seconds a link appears. Click **Copy link** or **Copy invite message** and send it to your
   guests. Use **Share QR image** on supported devices or **Download QR image** to save a PNG.
   To let anyone with the same link enter without a password, choose **Event settings → Clear password**.
   For printed invitations, set up a [permanent domain](docs/guide/sharing-links.md#a-permanent-link-optional-manual) first. Quick Tunnel links change after restart.

Use **Rename event** to change the displayed name without changing existing links.
The **Photos** tab shows up to 200 photos per page. Select one shared photo and choose
**Set as event banner**. Anyone with the link sees this photo before signing in.

The guest theme is saved per event. **Settings → Dashboard appearance** changes only this browser.

That's it. Leave Keepsake running for as long as you want guests to have access.

To start it again later, double-click the same EXE. Your events, settings and
indexed faces are kept in your data folder.

## Quick start with Docker

For a small VPS, [export an indexed gallery from your PC](docs/guide/docker-and-vps.md).
Gallery-only mode skips model downloads and selfie search. Guests use All photos or
personal links. [VPS diagnostics](docs/guide/vps-diagnostics.md) covers Docker, AWS, Oracle
Cloud, firewalls and TLS.

The full image runs on Linux AMD64 and ARM64. On the server:

```sh
mkdir -p photos data
sudo chown -R 1000:1000 data
docker run -d --name photofinder --restart unless-stopped \
  -p 127.0.0.1:8470:8470 -p 127.0.0.1:8471:8471 \
  -v "$PWD/photos:/photos:ro" -v "$PWD/data:/data" ghcr.io/foxy17/keepsake:latest
```

Put your event photos in `photos/`, open the dashboard through an SSH tunnel
(`ssh -L 8470:localhost:8470 you@your-server`, then <http://localhost:8470/admin/>) and create
an event with the photo folder `/photos`. Compose, building the image yourself, arm64 servers
and moving an event indexed on your PC are in [Docker and a VPS](docs/guide/docker-and-vps.md).

---

## Documentation

[Guide index](docs/index.md) · [Roadmap](docs/roadmap.md) · [Community research](docs/research.md) · [Plain-text index](docs/llms.txt)

- [Hosting an event](docs/guide/hosting-an-event.md): what to do before and on the day,
  choosing what guests see, closing the link on a date, letting guests add photos.
- [People and families](docs/guide/people-and-families.md): correcting and naming the people
  Keepsake found, person and family links, family views and **Not me** for guests.
- [Photo analysis and cleanup](docs/guide/photo-cleanup.md): bursts, sharpness and closed
  eyes, and stacking or hiding similar and bad shots.
- [Sharing links](docs/guide/sharing-links.md): the free public link and its limits, and a
  permanent link with a Cloudflare named tunnel or a reverse proxy.
- [Docker and a VPS](docs/guide/docker-and-vps.md): running Keepsake on a Linux server, and
  indexing on your PC before serving from the server.
- [Tuning the matching](docs/guide/tuning-matching.md): the strictness slider, and checking
  the matching on your own photos before the event.
- [Troubleshooting](docs/guide/troubleshooting.md): the window closing at once, ports in use,
  slow indexing, HEIC photos, a forgotten admin password and more.
- [Command-line options](docs/guide/command-line.md): options and environment variables.
- [Building from source](docs/guide/building-from-source.md): Rust, Node.js and the HEIC
  libraries.
- [Model licence](docs/guide/model-licence.md): what the face models and the optional
  analysis models allow, and the third-party libraries.
