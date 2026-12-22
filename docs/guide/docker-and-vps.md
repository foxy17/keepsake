# Serve a gallery on a Linux VPS

[Guides](../index.md) · [Network checks](vps-diagnostics.md) · [Guest visibility](hosting-an-event.md#choosing-what-guests-see)

## Quick setup

Sign in to the server over SSH and run:

```sh
curl -fsSL https://foxy17.github.io/keepsake/install.sh | sh
```

It asks where you prepare the photos, which address to use and whether to update at night. It installs Docker if needed, after asking. Python is only needed for `keepsake doctor`. Stop at any point and run the same line again to continue. It needs 64-bit x86 or ARM Linux. Docker installs itself on Ubuntu, Debian, Fedora, CentOS, RHEL, Rocky, AlmaLinux and Oracle Linux. On others, such as Amazon Linux, install Docker with Compose first.

| Address | What you get |
| --- | --- |
| Your own domain | HTTPS links that keep working. Add an A record for the server and allow incoming TCP 80 and 443 in your provider's firewall. |
| `free` | An HTTPS address made from the server's IP by [sslip.io](https://sslip.io), for trying it out. It stops working if the IP changes. |
| `none` | No public address. Open the dashboard through SSH with the command setup prints. |

With a public address, the dashboard sits behind a second sign-in. Setup shows its password once. Save it, or make a new one with `keepsake password outer`.

### Send a gallery from your PC

Finish indexing, quit Keepsake from the tray and open PowerShell in the folder of the Windows ZIP.

```powershell
.\Keepsake.exe send user@server "D:\KeepsakeExport"
```

This exports to a new folder, copies it over SSH and starts it on the server. If the connection drops, run the same line again and only the missing files are sent. The server needs a fresh installation. `--replace` puts the new gallery in place of the current one, including changes made on the server, and keeps the old one aside. Add `-p 2222` for another SSH port. See [what an export contains](#index-on-your-pc-serve-from-the-vps).

### Photos on an attached disk

Set `KEEPSAKE_PHOTOS_DIR` in `.env` to a folder inside the disk, such as `/mnt/photos/keepsake`, and run `keepsake setup`. `send` and `restore` swap whole folders, which does not work with the top folder of a disk.

### Everyday commands

The commands need no `sudo`.

| Command | What it does |
| --- | --- |
| `keepsake status` | Version, health, address, free space and last backup |
| `keepsake doctor` | Checks the container, folders, ports, DNS and HTTPS |
| `keepsake logs` | Follows the log |
| `keepsake update` | Installs the newest version. If it does not start, the previous version and database come back. |
| `keepsake auto-update on` or `off` | Does that every night between 4:00 and 4:30 server time |
| `keepsake backup [FOLDER]` | Saves data and settings to one file. Add `--photos` for the originals. The gallery is offline while it copies. |
| `keepsake restore FILE` | Goes back to a backup. On a new server, run setup first. |
| `keepsake cleanup` | Deletes replaced galleries and unfinished uploads, after showing them and asking |
| `keepsake stop` or `start` | Turns the gallery off or on. Nightly updates leave a stopped gallery alone. |
| `keepsake domain HOST` | Changes the public address |
| `keepsake password` | Sets a new dashboard password and signs everyone out of the dashboard |

An update keeps your changes to `docker-compose.yml`, `docker-compose.public.yml` and the `Caddyfile`, and puts the new version beside them as `*.new`. Put your own Compose settings in `docker-compose.override.yml`. An update, backup or restore goes on if your SSH connection drops. After a power cut, the server finishes the interrupted step when it starts. Automatic updates trust the releases of this project on GitHub. The checksum catches a damaged download, not a compromised account.

If you installed by hand in `~/keepsake`, the same install line adds the command to that installation and leaves your data and files in place. It asks you to add `KEEPSAKE_VERSION` to `.env` if that is missing. Make a [backup](backup.md) first.

The rest of this page explains the modes and the steps by hand.

## Pick a mode

| Feature | Gallery-only | Full server |
|---|---|---|
| Suitable for | Small Oracle Cloud or EC2 VMs | Hosts with room for inference |
| Indexing, face grouping and analysis | Prepare on a PC | Run on the server or import |
| Guest access | All photos, Highlights or direct links | Also supports selfie search |
| Models on the VPS | No download or inference | Downloads on first start |
| Changes on the VPS | Access, visibility, banners, links, downloads and uploads | Also processes new photos |

Both modes serve thumbnails, previews and originals. A transferred index contains face data.
Matching a **new** selfie still requires a model to process that selfie. In gallery-only mode,
publish Highlights or send direct links before turning off All photos. Approved uploads need a separate processing pass.

Use Linux x86-64 (AMD or Intel) or ARM64 (Oracle Ampere A1 or AWS Graviton). Check
`uname -m` for `x86_64` or `aarch64`. Docker chooses the native image. Avoid emulation.
On a small VM start with gallery-only. On a larger CPU host start at one indexing thread in
**App settings** and check `docker stats` during the next job before raising it. Photo dimensions, album
size, downloads and concurrent guests all affect memory. Allow space for originals and cached images.

## Running on a VPS with Docker

[Quick setup](#quick-setup) does the following for you.

Install [Docker Engine with Compose](https://docs.docker.com/engine/install/) and Python 3.
Download the server archive from [Releases](https://github.com/foxy17/keepsake/releases). Use a new private directory on the server.

```sh
umask 077
mkdir ~/keepsake && cd ~/keepsake
```

After copying the archive into this directory, run the following in `~/keepsake`.

```sh
tar -xzf keepsake-v0.4.8-server.tar.gz
printf 'KEEPSAKE_VERSION=0.4.8\nKEEPSAKE_GALLERY_ONLY=true\n' > .env
```

For a precomputed library, transfer the snapshot below **before** starting Docker.
For a new full server, create `photos/` and `data/`, place your originals in `photos/`,
set `KEEPSAKE_GALLERY_ONLY=false` in `.env`, then continue at [Start](#start).

## Index on your PC, serve from the VPS

1. Finish indexing and photo analysis. Review sharing, covers and people. Rescan changed photos.
   Quit Keepsake from the tray. Use the Windows ZIP build in PowerShell for command output.
2.  Export to a **new** directory on a private disk outside the library and the data folder.

        .\Keepsake.exe export-vps "D:\KeepsakeExport"

    If using a custom data folder, add `--data-dir "D:\KeepsakeData"` before `export-vps`.
    The export includes **every event**, indexed originals (even hidden ones), thumbnails, previews,
    analysis, face data, guest password hashes and existing person and family links. Indexed uploads
    can include guest names in paths. Keep the whole export private. The export excludes model files,
    admin credentials, global settings, guest sessions, access logs and the pending upload queue.

3.  [`Keepsake.exe send`](#send-a-gallery-from-your-pc) does steps 2 and 3 and can continue after a dropped connection.
   By hand, copy the two directories over SSH. Replace the user and hostname. Check the destination is
   empty. An export is a new installation, not a merge with a live server.

        scp -pr "D:\KeepsakeExport\photos" `
            "D:\KeepsakeExport\data" `
            user@server:keepsake/

Some versions of scp round modification times to seconds. The gallery still works, but
a later full-server rescan may reprocess files. Use `rsync -a` from a compatible shell
if preserving subsecond timestamps matters.

The snapshot maps event folders to `/photos/<event-id>`. Do not rename these directories.
For later updates, back up the whole server first. Export into a separate deployment and
test it before switching the domain. Replacing a live database loses server-side changes.

## Start

In `~/keepsake`, give the container access to **only** the two dedicated directories.
These instructions assume Docker without user namespace remapping.

```sh
sudo chown -R 1000:1000 data photos
sudo chmod -R u+rwX,go-rwx data
sudo chmod -R u+rX,go-rwx photos
docker compose config -q
```

Pull the image for your CPU, start Keepsake and check both ports.

```sh
docker compose pull
docker compose up -d --no-build --pull never --wait
python3 scripts/vps-doctor.py
```

Keep ports 8470 and 8471 on loopback. From your PC run
`ssh -N -L 8470:127.0.0.1:8470 user@server` and open <http://127.0.0.1:8470/admin/>.
Set a new admin password. Check the event and a few previews. For a new full server use
`/photos` or a subfolder in the dashboard. For a transferred event the path is already set.
The dashboard's folder browser sees the container filesystem. Originals are mounted read-only.
Guest uploads and exports go under `/data`.

## One domain for guests and the dashboard

Point one hostname you control, such as `photos.example.org`, at the server.
Route both `/e/<event>/` and `/s/<token>/` to the guest listener. Folder URLs grant access without a password, so keep them out of public logs. The dashboard uses `/admin/` on that same hostname.
Allow inbound TCP 80 and 443 through the cloud and host firewalls.
Keep SSH limited to your own addresses. Leave **Allow opening this dashboard through the public link** off.
Caddy handles certificates and redirects. The dashboard requires a separate outer password.

1. Run `docker run --rm -it caddy:2-alpine caddy hash-password` and enter a strong password
   different from the app password. Copy the resulting bcrypt hash.
2.  Append these lines to `.env`, replacing the hostname and hash. Keep the single
   quotes around the hash so Compose does not expand its dollar signs.

        COMPOSE_FILE=docker-compose.yml:docker-compose.public.yml
        KEEPSAKE_DOMAIN=photos.example.org
        KEEPSAKE_ADMIN_HASH='paste-the-bcrypt-hash-here'

3. Run `docker compose config -q && docker compose up -d --wait`.
   Open `https://photos.example.org/admin/`. Use **owner** and the outer password,
   then your Keepsake login. The first start with the proxy sets the guest link domain if none
   has been configured. Confirm it under **Sharing → Permanent domain for all events**.
   If you change the hostname later, update both Compose and this setting.
   Test a guest link from a phone on mobile data. Only the dashboard should ask for the outer login.
4. If you cannot open inbound web ports, use the [named tunnel instructions](sharing-links.md#named-cloudflare-tunnel)
   with the guest listener and keep dashboard access over SSH.

## Upgrade from v0.4.0

With the `keepsake` command, run `keepsake update`. These are the steps by hand.

1. Stop Keepsake and back up the data and photo directories, your Compose files, Caddy configuration and private environment file. Keep the Caddy volumes.
2.  Extract the new server archive into a separate directory and compare it with your existing configuration. If you use the bundled Caddy setup, update the guest matcher to include share folders.

        @gallery path /e/* /s/* /_g/*

3. Set `KEEPSAKE_VERSION=0.4.8` in `.env`. Run `docker compose pull && docker compose up -d --wait`. If you changed the Caddyfile, run `docker compose restart caddy` to load it.
4. Check an existing invitation and a folder link. Albums with All photos turned off keep their saved highlights hidden until you explicitly enable them. To roll back, restore the database backup along with the previous image.

The Windows tray and sign-in setting are desktop features. The Windows password recovery script requires a direct loopback connection and cannot run through the VPS proxy.

## Operations

- For custom mounts set `KEEPSAKE_DATA_DIR` and `KEEPSAKE_PHOTOS_DIR` in `.env`.
  For host ports use `KEEPSAKE_ADMIN_PORT` and `KEEPSAKE_GUEST_PORT`. The container still
  uses 8470 and 8471. Update SSH forwarding if needed. Restart after configuration changes
  with `docker compose up -d --wait`.
- For backups, use `keepsake backup`. By hand, stop with `docker compose stop`, copy the full data and photos directories,
  Caddy configuration and protected `.env`, then `docker compose start`.
  Preserve Caddy volumes. Follow the [upgrade steps](#upgrade-from-v040) before changing versions.
- To build from a source checkout, use `docker compose build` on the target architecture.
  Build on a larger machine if the VM runs out of RAM.
