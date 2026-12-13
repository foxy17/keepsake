# Command-line options

← Back to [Keepsake](../../README.md)

Double-clicking needs none of these. They also work as environment variables (shown in
brackets), which is how the Docker image sets them.

| Option | What it does |
|---|---|
| `--port N` (`PHOTOFINDER_PORT`) | Dashboard port; guests use N + 1. Default: the saved setting, else 8470. |
| `--data-dir DIR` (`PHOTOFINDER_DATA_DIR`) | Where the database, models and thumbnails go. Windows defaults to `%LOCALAPPDATA%\Keepsake` unless an existing database is beside the program in `data`. Other platforms use `data` beside the program. |
| `--models-dir DIR` (`PHOTOFINDER_MODELS_DIR`) | Where the face models are. Default: `<data dir>\models`. |
| `--bind IP` (`PHOTOFINDER_BIND`) | Network address to listen on. Default `127.0.0.1` (this computer only). |
| `--no-open` | Don't open the dashboard in a browser on start. |
| `--version`, `--help` | Show the version or all options. |
| `formats` | Show which photo formats this copy can read, for example `HEIC: yes (libheif 1.23.5, decoder libde265)`, then exit. |
