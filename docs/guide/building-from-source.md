# Building from source

← Back to [Keepsake](../../README.md)

Needs Rust (stable, via rustup, with the MSVC build tools on Windows) and Node.js 22
(or 20.19+).

```powershell
pwsh scripts/build.ps1      # web front ends, then target\release\photofinder.exe
pwsh scripts/package.ps1    # build.ps1, then dist\photofinder-windows-x64\ and a .zip of it
```

The web front ends are compiled into the program, so build the web part first (the scripts
do). The Docker image builds everything itself: `docker build -f docker/Dockerfile -t
photofinder:dev .`

HEIC support needs libheif and its HEVC decoder, libde265:

- **Windows:** run `pwsh scripts/setup-libheif.ps1` once. It clones vcpkg (tag `2026.10.16`)
  into `%LOCALAPPDATA%\keepsake\vcpkg`, installs `libheif[core]:x64-windows` and sets
  `VCPKG_ROOT` for your user. Open a new shell afterwards. `build.ps1` copies `heif.dll` and
  `libde265.dll` next to the exe, and `package.ps1` puts them in the zip.
- **Debian or Ubuntu:** `sudo apt-get install --no-install-recommends libheif-dev libheif-plugin-libde265 pkg-config`.
- **Without HEIC:** `cargo build --release -p photofinder --no-default-features`, or
  `pwsh scripts/build.ps1 -NoHeic` and `pwsh scripts/package.ps1 -NoHeic`. That build lists
  each HEIC photo under the Indexing tab as unreadable.

`photofinder formats` shows what a build can read.
