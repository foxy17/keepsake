# Command-line options

[All guides](../index.md)

On Windows, extract the ZIP and open PowerShell in the folder containing `Keepsake.exe`.
Run `.\Keepsake.exe --help` to see all options. Double-clicking uses the defaults.

| Task | PowerShell command |
| --- | --- |
| Check which formats work | `.\Keepsake.exe formats` |
| Start on ports 8480 and 8481 | `.\Keepsake.exe --port 8480` |
| Use a data folder on another drive for this run | `.\Keepsake.exe --data-dir "D:\KeepsakeData"` |
| Prepare a gallery for Linux | `.\Keepsake.exe export-vps "D:\KeepsakeExport"` |

Send a gallery to a server with `.\Keepsake.exe send user@server "D:\KeepsakeExport"`. On the server itself, use the [`keepsake` command](docker-and-vps.md#everyday-commands).

Quit the running app before exporting. The destination must be new. See [Backups](backup.md) for the difference between a backup and a server export.

## Options and environment variables

| Option | What it does |
|---|---|
| `--port N` (`PHOTOFINDER_PORT`) | Sets the dashboard port to N and the guest port to N + 1 for this run. Omit to use the saved port (default 8470) and allow live changes in App settings. |
| `--data-dir DIR` (`PHOTOFINDER_DATA_DIR`) | Where the database, models and thumbnails go. Windows defaults to `%LOCALAPPDATA%\Keepsake` unless an existing database is beside the program in `data`. Other platforms use `data` beside the program. |
| `--models-dir DIR` (`PHOTOFINDER_MODELS_DIR`) | Where the face models are. Default: `<data dir>\models`. |
| `--bind IP` (`PHOTOFINDER_BIND`) | Network address to listen on. Default `127.0.0.1` (this computer only). |
| `--gallery-only` (`PHOTOFINDER_GALLERY_ONLY=true`) | Serve precomputed galleries headlessly without model loading, indexing, analysis or selfie search. Compose uses `KEEPSAKE_GALLERY_ONLY=true`. |
| `export-vps DEST` | [Export an offline snapshot](docker-and-vps.md#index-on-your-pc-serve-from-the-vps) for Linux Docker. Stop the app first and use a new destination. |
| `send USER@HOST FOLDER` | [Send a gallery to your server](docker-and-vps.md#send-a-gallery-from-your-pc). Run it again to continue. `-p` sets the SSH port and `--replace` replaces the gallery there. |
| `reset-password` | Set a new dashboard password, read from standard input. On a server use `keepsake password`. |
| `--trust-private-proxy` (`PHOTOFINDER_TRUST_PRIVATE_PROXY=1`) | Accept forwarded guest addresses from private network peers. [Check the proxy setup](sharing-links.md#existing-reverse-proxy) first. |
| `--no-open` | Run without the browser or tray icon. Press Ctrl+C to stop. |
| `--version`, `--help` | Show the version or all options. |
| `formats` | Show which photo formats this copy can read, for example `HEIC: yes (libheif 1.23.5, decoder libde265)`, then exit. |
