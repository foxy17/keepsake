# PhotoFinder

PhotoFinder lets guests find their own photos from an event by taking a selfie.

You run it on your own computer and point it at a folder of event photos. It finds every face
in those photos, then gives you a link and a password to share. A guest opens the link on
their phone, takes a selfie, and sees every photo they appear in. They can also browse all
the photos and download the ones they want.

- Free and self-hosted. Your photos stay on your computer. No cloud AI, no subscription.
- The face recognition runs on your own machine, on the graphics card if it can.
- The link works from anywhere in the world, with no router or network setup.
- The link only works while PhotoFinder is running. Close it and the gallery goes offline.
- A dashboard on your computer shows who signed in, who is looking right now, and what they
  searched for and downloaded.

Supported photos: JPEG and PNG. HEIC (iPhone) and RAW files are skipped; see
[Troubleshooting](#troubleshooting).

---

## Quick start on Windows

You need Windows 10 or 11 (64-bit) and an internet connection the first time.

1. **Download** `photofinder-windows-x64.zip`.
2. **Unzip it** into a folder you own, such as `Documents\PhotoFinder`. (Right-click the
   zip, choose **Extract All**.) Don't run it from inside the zip, and don't put it in
   `Program Files`: PhotoFinder saves its data in a `data` folder next to itself.
   Keep all the files together: `photofinder.exe` needs the `.dll` files beside it.
3. **Double-click `photofinder.exe`.**
   - If Windows says "Windows protected your PC", click **More info**, then **Run anyway**.
     This appears because the app isn't signed by a big publisher.
   - A black window opens. **Leave it open.** That window is PhotoFinder; closing it stops
     the app and takes the link offline.
   - Your web browser opens the dashboard. If it doesn't, go to
     <http://localhost:8470/admin/>.
4. **Choose an admin password.** This protects the dashboard. Guests never see it.
5. **Wait for the face models.** The first time, PhotoFinder downloads its face recognition
   models (about 280 MB). The dashboard shows the progress. You can carry on meanwhile.
6. **Create an event.** Under **Events**, fill in:
   - **Event name**, for example "Priya & Sam's engagement".
   - **Photo folder on this computer**, for example `D:\Photos\Engagement`. Subfolders are
     included. PhotoFinder only reads your photos; it never changes, moves or deletes them.
   - **Guest password**: what guests type to get in.
7. **Index the photos.** Open the event and click **Start indexing** on the Indexing tab.
   This finds the faces in every photo. It can take a while for thousands of photos, but
   guests can already search the photos that are done.
8. **Share the link.** Open the **Sharing** tab and click **Start public link**. After a few
   seconds a link appears. Click **Copy link** or **Copy invite message** and send it to your
   guests, or print the **QR code**.

That's it. Keep PhotoFinder running for as long as you want guests to have access.

To start it again later, double-click `photofinder.exe` again. Your events, settings and
indexed faces are kept in the `data` folder.

---

## Sharing with the public link

**Start public link** uses a free Cloudflare "quick tunnel". It needs no account and no
router setup, and the link uses HTTPS. The first time, PhotoFinder downloads the small
Cloudflare connector (`cloudflared`) into its `data` folder.

Things to know:

- **The link changes every time PhotoFinder restarts** (or you stop and start the link).
  The address looks like `https://some-random-words.trycloudflare.com/e/your-event/`. When it
  changes, the Sharing tab shows "Your public link changed since you last shared it". Send
  the new link to your guests.
- **The link only works while the black PhotoFinder window is open** and your computer is
  awake and online. Turn off sleep while guests are using it
  (Settings > System > Power & battery > Screen and sleep).
- **Guests still need the event password.** Each event has its own password, and one
  event's password never opens another. If you type the password in the Sharing tab, the QR
  code and invite message include it, so guests get in with one tap.
- **Downloads use your home upload speed.** If photos load slowly for guests, open the event's
  **Settings** tab and set downloads to smaller copies. **Live now** shows how much upload
  speed is in use.
- The dashboard is not reachable through the public link unless you turn that on under
  **Settings > Security** (it still asks for the admin password).

## A permanent link (optional, manual)

If you want a link that never changes, for example `https://photos.yourname.com`, you need a
domain name. PhotoFinder doesn't set this up for you; pick one of these. Either way, point it
at the **guest port, 8471** (the dashboard port, 8470, should stay private), and don't also
use **Start public link**.

### Option 1: a Cloudflare named tunnel

Works from your home PC or a server, with no open ports. You need a free Cloudflare account
with your domain added to it.

1. Install `cloudflared` ([Cloudflare's instructions](https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/)).
2. In a terminal:

   ```
   cloudflared tunnel login
   cloudflared tunnel create photofinder
   cloudflared tunnel route dns photofinder photos.yourname.com
   cloudflared tunnel run --url http://127.0.0.1:8471 photofinder
   ```

3. Guests use `https://photos.yourname.com/e/<event link>/`. The event link is the last
   part of the link shown in the Sharing tab.

Keep `cloudflared tunnel run` running alongside PhotoFinder, or install it as a service
(`cloudflared service install`).

### Option 2: a reverse proxy on a server

On a server with a domain pointed at it, run a web server such as Caddy or nginx in front of
port 8471. **Important:** port 8471 takes the visitor's IP address from the
`Cf-Connecting-Ip` and `X-Forwarded-For` headers, because that is how Cloudflare passes it
on. Your proxy must overwrite those headers. Otherwise a visitor can fake their IP address in
your access log and get around the limits on password guesses.

Caddy (gets an HTTPS certificate automatically):

```
photos.yourname.com {
    reverse_proxy 127.0.0.1:8471 {
        header_up Cf-Connecting-Ip {remote_host}
        header_up -Cf-Ipcountry
    }
}
```

nginx (inside your HTTPS `server { … }` block):

```
location / {
    proxy_pass http://127.0.0.1:8471;
    proxy_set_header Host $host;
    proxy_set_header Cf-Connecting-Ip $remote_addr;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Cf-Ipcountry "";
    client_max_body_size 12m;   # selfies can be up to 10 MB
    proxy_buffering off;        # stream zip downloads instead of buffering them
}
```

---

## Running on a VPS with Docker

The same app runs on a Linux server with Docker. It uses the CPU only there (no graphics
card), which is fine for serving guests. Indexing thousands of photos on a small VPS is slow,
so you may prefer to [index on your PC and serve from the VPS](#index-on-your-pc-serve-from-the-vps).

1. Copy this project folder to the server (you need `docker-compose.yml` and the source code
   to build the image).
2. Create the photo and data folders and let the app's user (ID 1000) write to `data`:

   ```sh
   mkdir -p photos data
   sudo chown -R 1000:1000 data
   ```

3. Put your event photos in `photos/` (one subfolder per event if you have several).
4. Build and start it:

   ```sh
   docker compose up -d --build
   docker compose logs -f        # Ctrl+C stops watching the log, not the app
   ```

5. Open the dashboard. It is only reachable from the server itself, so connect from your own
   computer with an SSH tunnel:

   ```sh
   ssh -L 8470:localhost:8470 you@your-server
   ```

   Then open <http://localhost:8470/admin/> on your computer and set the admin password.
6. Create an event with the photo folder `/photos` (or `/photos/<subfolder>`). That is the
   `photos/` folder as the app sees it inside Docker.
7. Share it with **Start public link**, exactly as on Windows, or set up a
   [permanent link](#a-permanent-link-optional-manual) with a reverse proxy pointed at
   `127.0.0.1:8471`.

What the Docker setup does:

- Photos are mounted read-only. PhotoFinder can't change them even by mistake.
- Both ports are published on `127.0.0.1` only, so nothing is open to the internet. The
  public link connects out from inside the container, so it needs no open ports.
  Only publish port 8471 to the outside (`"8471:8471"` in `docker-compose.yml`) if a proxy
  on another machine must reach it, and read the header warning in
  [Option 2](#option-2-a-reverse-proxy-on-a-server) first: anyone who can reach port 8471
  directly can fake their IP address.
- `docker compose down` stops it; `docker compose up -d` starts it again. Everything is kept
  in `data/`.

Without Compose:

```sh
docker build -f docker/Dockerfile -t photofinder:dev .
docker run -d --name photofinder --restart unless-stopped \
  -p 127.0.0.1:8470:8470 -p 127.0.0.1:8471:8471 \
  -v "$PWD/photos:/photos:ro" -v "$PWD/data:/data" photofinder:dev
```

## Index on your PC, serve from the VPS

Indexing is much faster on a desktop PC with a graphics card. You can index at home and then
move everything to the server:

1. On the PC, create the event and index it as usual. Then **close PhotoFinder** so its
   database is saved completely.
2. Copy two things to the server, next to `docker-compose.yml`:
   - **the photos**: the contents of the event's photo folder go into `photos/` on the
     server (or into `photos/<subfolder>/`). Keep the folders inside it exactly as they are.
   - **the `data` folder** that sits next to `photofinder.exe` becomes `data/` on the
     server. It holds the events, the indexed faces, thumbnails and the face models.

   Use a tool that keeps file dates, such as WinSCP or `rsync -a`. If the dates change, a
   later **Rescan folder** would index every photo again.
3. On the server: `sudo chown -R 1000:1000 data`, then `docker compose up -d --build`.
4. Open the dashboard through the SSH tunnel and log in with the **same admin password** as
   on your PC.
5. Open the event, go to its **Settings** tab, change **Photo folder** to `/photos` (or
   `/photos/<subfolder>`) and save. The photos are found under the new folder; nothing is
   indexed again.
6. Start the public link on the server. Remember that the link is new, so send it again.

---

## Tuning the matching

Each event has a **Matching strictness** slider (event **Settings** tab). Move it left if
guests miss photos they are in; move it right if they see photos of other people. Guests can
also nudge it a little themselves with "show more / fewer".

To pick a value from evidence instead of guessing, run the built-in check on your own
photos. It measures, for a range of strictness values, how many of each person's photos are
found and how many wrong photos come back.

1. Pick a few people (5 or more is good). For each one, put a selfie in a folder and list
   the photos they really appear in, in a file called `labels.json`:

   ```json
   {
     "people": [
       { "name": "Priya", "selfie": "selfies/priya.jpg",
         "photos": ["ceremony/IMG_0012.jpg", "party/IMG_0450.jpg"] },
       { "name": "Sam", "selfie": "selfies/sam.jpg",
         "photos": ["ceremony/IMG_0013.jpg"] }
     ]
   }
   ```

   Selfie paths are relative to the folder `labels.json` is in. Photo paths are relative to
   the photo folder.
2. Open a terminal in the PhotoFinder folder (type `cmd` in the File Explorer address bar)
   and run (PhotoFinder must have downloaded its models once):

   ```
   photofinder.exe eval folder --photos "D:\Photos\Engagement" --labels "D:\Eval\labels.json"
   ```

   Options: `--thresholds 0.20:0.60:0.02` (the values to try), `--provider cpu|directml|both`
   (which engine to time, default both), `--out results.json` (also save the numbers).
3. Read the table. `recall+exp` is the share of each person's photos that guests actually
   get (1.000 = all of them); `false (+exp)` is how many wrong photos come back per person.
   Choose the highest threshold that still has a recall you are happy with, and set the
   slider to it. Missing photos annoys guests more than a few extra ones.

`photofinder.exe eval lfw …` runs the same check on the public LFW face dataset; it is a
sanity check for developers.

---

## Model licence

PhotoFinder uses the InsightFace **SCRFD** face detector and **ArcFace (glintr100)** face
recogniser from the `antelopev2` model pack. The app downloads them on first run.

**These model weights are licensed for non-commercial use only.** That covers personal events
such as your own engagement or a family wedding. Using PhotoFinder for paid work (for
example, as a photographer delivering client galleries) needs a different pair of models
with a commercial-friendly licence, such as **YuNet + SFace** from the OpenCV Zoo. That swap
isn't built in.

PhotoFinder's Windows build also includes Microsoft's `DirectML.dll` and the Visual C++
runtime files (`MSVCP140*.dll`, `VCRUNTIME140*.dll`), which Microsoft allows applications to
ship.

---

## Troubleshooting

**The black window flashes and closes straight away.**
Something stopped PhotoFinder from starting, and the window closed before you could read why.
Open the PhotoFinder folder, click the address bar, type `cmd` and press Enter. In the window
that opens, type `photofinder.exe` and press Enter. The message stays on screen.
If Windows instead says a `.dll` file was not found, the files were separated: unzip the
whole download again and keep every file in the same folder as `photofinder.exe`.

**"Port 8470 is already in use".**
Another program (or a second copy of PhotoFinder) is using the port. Close the other copy, or
start PhotoFinder on different ports from a terminal in its folder:

```
photofinder.exe --port 8480
```

The dashboard is then at <http://localhost:8480/admin/> and guests use port 8481. To make it
permanent, change **Port** under **Settings** and restart PhotoFinder. PhotoFinder always
uses two ports next to each other: the dashboard port and that number plus one.

**Indexing is slow / the graphics card isn't used (DirectML falls back to CPU).**
On Windows, PhotoFinder tries the graphics card first (DirectML). If the card or its driver
can't run the models, PhotoFinder quietly switches to the CPU. Everything still works; it is
just slower. **Settings > Face recognition** shows what it is currently running on.
To fix it:
- Update your graphics driver from AMD, NVIDIA or Intel.
- On a laptop with two graphics chips, PhotoFinder uses the main display adapter, which may
  be the slower built-in one.
- If the graphics card causes problems, turn off **Use the graphics card (DirectML)** and
  restart PhotoFinder to always use the CPU.

**Some photos are missing (HEIC is not supported).**
PhotoFinder reads JPEG and PNG. iPhone HEIC/HEIF photos and camera RAW files are skipped.
Convert them to JPEG into a separate folder first: for example, open them in the Windows
Photos app and use **Save as** JPEG, or use a batch converter such as IrfanView. To make an
iPhone shoot JPEG from now on: Settings > Camera > Formats > **Most Compatible**.
Photos that can't be read (damaged files) are listed under the event's Indexing tab.

**"Face models are still loading" for a long time.**
The first run downloads about 280 MB. Check the internet connection; the dashboard shows the
progress and any error. Restart PhotoFinder to try again.

**The public link won't start.**
Check the internet connection. Some company or school networks block Cloudflare tunnels; try
another network. Antivirus software sometimes blocks the downloaded `cloudflared.exe`
(in `data\bin`).

**Guests say the page is closed or locked.** Check the event status in the event's
**Settings** tab.

**I forgot the admin password.** Close PhotoFinder, move `data\photofinder.db` somewhere safe
and start again. This starts from scratch: you set a new password and recreate the events
(the photos themselves are not affected, and indexing has to run again).

---

## Command-line options

Double-clicking needs none of these. They also work as environment variables (shown in
brackets), which is how the Docker image sets them.

| Option | What it does |
|---|---|
| `--port N` (`PHOTOFINDER_PORT`) | Dashboard port; guests use N + 1. Default: the saved setting, else 8470. |
| `--data-dir DIR` (`PHOTOFINDER_DATA_DIR`) | Where the database, models and thumbnails go. Default: `data` next to the program. |
| `--models-dir DIR` (`PHOTOFINDER_MODELS_DIR`) | Where the face models are. Default: `<data dir>\models`. |
| `--bind IP` (`PHOTOFINDER_BIND`) | Network address to listen on. Default `127.0.0.1` (this computer only). |
| `--no-open` | Don't open the dashboard in a browser on start. |
| `--version`, `--help` | Show the version or all options. |

## Building from source

Needs Rust (stable, via rustup, with the MSVC build tools on Windows) and Node.js 22
(or 20.19+).

```powershell
pwsh scripts/build.ps1      # web front ends, then target\release\photofinder.exe
pwsh scripts/package.ps1    # build.ps1, then dist\photofinder-windows-x64\ and a .zip of it
```

The web front ends are compiled into the program, so build the web part first (the scripts
do). The Docker image builds everything itself: `docker build -f docker/Dockerfile -t
photofinder:dev .`
