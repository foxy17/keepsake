# Docker and a VPS

← Back to [Keepsake](../../README.md)

Contents:

- [Running on a VPS with Docker](#running-on-a-vps-with-docker)
- [Index on your PC, serve from the VPS](#index-on-your-pc-serve-from-the-vps)

## Running on a VPS with Docker

The same app runs on a Linux server with Docker. It uses the CPU only there (no graphics
card), which is fine for serving guests. Indexing thousands of photos on a small VPS is slow,
so you may prefer to [index on your PC and serve from the VPS](#index-on-your-pc-serve-from-the-vps).

A free server can be enough. Oracle Cloud's free Ampere A1 shape (2 OCPU and 12 GB of memory,
as of mid-2026) can serve an event if you index on your PC and copy the `data` folder across.
The free 1 GB AMD Micro shape is too small. The A1 is an arm64 machine, and the Docker setup
has not been confirmed to work on arm64 yet: the built-in public link downloads the x86-64
Cloudflare connector, and a fix for that is pending.

A prebuilt image is published as `ghcr.io/foxy17/keepsake`, tagged `latest` and with each
version (for example `ghcr.io/foxy17/keepsake:0.1.0`). It is built for linux/amd64 only, so
on an arm64 server you have to build the image yourself (see step 4).

1. Copy `docker-compose.yml` from this project to a folder on the server. To build the image
   yourself instead, copy the whole project folder (you need the source code to build it).
2. In that folder, create the photo and data folders and let the app's user (ID 1000) write
   to `data`:

   ```sh
   mkdir -p photos data
   sudo chown -R 1000:1000 data
   ```

3. Put your event photos in `photos/` (one subfolder per event if you have several).
4. Download the image and start it:

   ```sh
   docker compose pull
   docker compose up -d --wait
   ```

   To build the image from the source instead, run this in the project folder:

   ```sh
   docker compose up -d --build --wait
   ```

   The first build takes several minutes. `--wait` returns once the dashboard answers inside
   the container (`docker compose ps` shows it as `healthy`). On the first start the face
   models (about 280 MB) still download in the background; the dashboard shows the progress.
   `docker compose logs -f` follows the log (Ctrl+C stops watching the log, not the app).
5. Open the dashboard. It is only reachable from the server itself, so connect from your own
   computer with an SSH tunnel:

   ```sh
   ssh -L 8470:localhost:8470 you@your-server
   ```

   Then open <http://localhost:8470/admin/> on your computer and set the admin password.
6. Create an event with the photo folder `/photos` (or `/photos/<subfolder>`). That is the
   `photos/` folder as the app sees it inside Docker.
7. Share it with **Start public link**, exactly as on Windows, or set up a
   [permanent link](sharing-links.md#a-permanent-link-optional-manual) with a reverse proxy pointed at
   `127.0.0.1:8471`.

What the Docker setup does:

- Photos are mounted read-only. Keepsake can't change them even by mistake.
- Both ports are published on `127.0.0.1` only, so nothing is open to the internet. The
  public link connects out from inside the container, so it needs no open ports.
- A reverse proxy on the server reaches the container from Docker's own network, not from
  `127.0.0.1`, so the image sets `PHOTOFINDER_TRUST_PRIVATE_PROXY=1`: the visitor's address
  is taken from the proxy's headers when they come from a private address (see
  [Option 2](sharing-links.md#option-2-a-reverse-proxy-on-a-server)). Only remove the `127.0.0.1:` from the
  guest port in `docker-compose.yml` if a proxy on another machine must reach it, and read
  the header warning in Option 2 first: anyone on a private network who can reach port 8471
  directly can fake their IP address.
- Everything Keepsake creates (database, face models, thumbnails, the JPEG copies of HEIC
  photos, the downloaded Cloudflare connector) is kept in `data/` on the server. `docker compose down` stops and removes the
  container; `docker compose up -d --wait` starts it again with the same data. Updating to a
  new image (`docker compose pull`, then `docker compose up -d --wait`) or rebuilding after an
  update (`docker compose up -d --build --wait`) keeps it too. To back up or move
  the gallery, stop it and copy `data/`.

**Changing the ports.** In Docker, `docker-compose.yml` decides the ports, not the dashboard:
inside the container Keepsake always listens on 8470 (dashboard) and 8471 (guests), and the
**Port** setting under **Settings** has no effect. To use other ports on the server, change
the host side only, for example with a `.env` file next to `docker-compose.yml`:

```sh
KEEPSAKE_ADMIN_PORT=9000
KEEPSAKE_GUEST_PORT=9001
```

or by editing the left-hand number of each port line (`"127.0.0.1:9000:8470"`). Then run
`docker compose up -d --wait` and point the SSH tunnel and any reverse proxy at the new
ports. The two ports don't have to be next to each other.

**Other folders.** `KEEPSAKE_PHOTOS_DIR` and `KEEPSAKE_DATA_DIR` (in the same `.env` file)
use other host folders instead of `./photos` and `./data`. A different data folder must also
be owned by user 1000.

**Small servers.** By default Keepsake indexes half as many photos at once as the server has
CPU cores (at least one), and each of them holds a full decoded photo in memory. On a small
VPS that is also serving guests, lower **Photos indexed at once (CPU threads)** under
**Settings** and restart (`docker compose restart`). It is a dashboard setting only; there
is no environment variable for it.

Without Compose:

```sh
docker run -d --name photofinder --restart unless-stopped \
  -p 127.0.0.1:8470:8470 -p 127.0.0.1:8471:8471 \
  -v "$PWD/photos:/photos:ro" -v "$PWD/data:/data" ghcr.io/foxy17/keepsake:latest
```

To build the image from the source instead, run this in the project folder and use
`photofinder:dev` in place of `ghcr.io/foxy17/keepsake:latest` above:

```sh
docker build -f docker/Dockerfile -t photofinder:dev .
```

To use other ports here, change the first number of each `-p` (`-p 127.0.0.1:9000:8470`).
The image has the same health check; `docker ps` shows its status.

## Index on your PC, serve from the VPS

Indexing is much faster on a desktop PC with a graphics card. You can index at home and then
move everything to the server:

1. On the PC, create the event and index it as usual. Then **close Keepsake** so its
   database is saved completely.
2. Copy two things to the server, next to `docker-compose.yml`:
   - **the photos**: the contents of the event's photo folder go into `photos/` on the
     server (or into `photos/<subfolder>/`). Keep the folders inside it exactly as they are.
   - **the `data` folder** that sits next to `photofinder.exe` becomes `data/` on the
     server. It holds the events, the indexed faces, thumbnails and the face models. It also
     holds the JPEG copies of any HEIC photos, so the server needs no conversion and serves
     them as they are.

   Use a tool that keeps file dates, such as WinSCP or `rsync -a`. If the dates change, a
   later **Rescan folder** would index every photo again.
3. On the server: `sudo chown -R 1000:1000 data`, then `docker compose pull` and
   `docker compose up -d --wait` (or `docker compose up -d --build --wait` to build the image
   yourself).
   The ports come from `docker-compose.yml`, so a different **Port** saved on your PC does
   not matter.
4. Open the dashboard through the SSH tunnel and log in with the **same admin password** as
   on your PC.
5. Open the event, go to its **Settings** tab, change **Photo folder** to `/photos` (or
   `/photos/<subfolder>`) and save. The photos are found under the new folder; nothing is
   indexed again.
6. Start the public link on the server. Remember that the link is new, so send it again.
