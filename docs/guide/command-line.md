# Command-line options

[All guides](../index.md)

For terminal output, use the ZIP build. Double-clicking needs none of these. They also work as environment variables (shown in
brackets), which is how the Docker image sets them.

| Option | What it does |
|---|---|
| `--port N` (`PHOTOFINDER_PORT`) | Pins the dashboard to N and guests to N + 1 for this run. Omit to use the saved port (default 8470) and allow live changes in App settings. |
| `--data-dir DIR` (`PHOTOFINDER_DATA_DIR`) | Where the database, models and thumbnails go. Windows defaults to `%LOCALAPPDATA%\Keepsake` unless an existing database is beside the program in `data`. Other platforms use `data` beside the program. |
| `--models-dir DIR` (`PHOTOFINDER_MODELS_DIR`) | Where the face models are. Default: `<data dir>\models`. |
| `--bind IP` (`PHOTOFINDER_BIND`) | Network address to listen on. Default `127.0.0.1` (this computer only). |
| `--gallery-only` (`PHOTOFINDER_GALLERY_ONLY=true`) | Serve precomputed galleries headlessly without model loading, indexing, analysis or selfie search. Compose uses `KEEPSAKE_GALLERY_ONLY=true`. |
| `export-vps DEST` | [Export an offline snapshot](docker-and-vps.md#index-on-your-pc-serve-from-the-vps) for Linux Docker. Stop the app first and use a new destination. |
| `--no-open` | Run without the browser or tray icon. Press Ctrl+C to stop. |
| `--version`, `--help` | Show the version or all options. |
| `formats` | Show which photo formats this copy can read, for example `HEIC: yes (libheif 1.23.5, decoder libde265)`, then exit. |
