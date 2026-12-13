# Building from source

[All guides](../index.md)

Needs Rust (stable, via rustup, with the MSVC build tools on Windows) and Node.js 22
(or 20.19+).

```powershell
pwsh scripts/build.ps1      # web front ends, then target\release\Keepsake.exe
pwsh scripts/package.ps1    # build.ps1, then dist\Keepsake.exe and the Windows ZIP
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

`Keepsake.exe formats` shows what a build can read.

## Tests and coverage

The v0.4.0 review build passed these checks on Windows x64.

| Suite | Passed | Lines covered |
|---|---:|---:|
| Rust workspace unit and integration tests | 930 | 25,069 of 27,140 (92.37%) |
| Dashboard, guest and shared UI tests | 495 | 3,286 of 3,659 (89.80%) |
| Chromium end-to-end tests against the Windows package | 46 | Measured separately from line coverage |

Run these from the repository root after building. The first command runs Rust unit
and integration tests. Vitest covers the dashboard, guest gallery and shared UI.

```sh
cargo test --workspace --release --locked
npm --prefix web run coverage
```

For the browser suite, install Chromium and prepare the sample event and models.
The asset download is large. Playwright uses a fresh database and ports 8480 and 8481.

```sh
cargo run --release --locked -p xtask -- fetch-assets
cd web
npx playwright install chromium
npm run test -w e2e
cd ..
```

Set `PF_E2E_EXE` to an absolute executable path to test a specific build. The Windows
CI job uses the executable inside the extracted package. The separate `test:tunnel`
suite opens a public Cloudflare tunnel and is excluded from local and CI runs by default.

For Rust line coverage, install the LLVM tools for the project's Rust toolchain.

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked --version 0.9.4
cargo llvm-cov --workspace --locked --html
```

Open `target/llvm-cov/html/index.html` and `web/coverage/index.html` for file-level
reports. The README's CI badge tracks the main branch. Coverage badges are measured
snapshots. Rust uses the default workspace tests and includes inline test modules in its line counts. Web coverage uses V8 and excludes
generated types, mocks, test files and setup code. Browser runs are counted separately.
Run CI manually on GitHub to collect both coverage artifacts.

## Publish the guides on GitHub Pages

1. In [Settings → Pages](https://github.com/foxy17/keepsake/settings/pages), choose
   **GitHub Actions** under **Build and deployment → Source**. The repository already
   includes a [Guides workflow](https://github.com/foxy17/keepsake/actions/workflows/guides.yml).
2. Merge the reviewed documentation changes into `main`. Pull requests build the
   site for validation and skip publication.
3. If you enabled Pages after merging, open **Actions → Guides → Run workflow**,
   choose `main`, and run it. Confirm that both **build** and **publish** succeeded.
4. Open [the guide home](https://foxy17.github.io/keepsake/) and
   [the agent index](https://foxy17.github.io/keepsake/llms.txt).

To preview changes locally, install `mkdocs==1.6.1` in a Python virtual environment
and run `python -m mkdocs serve` from the repository root.
See [GitHub's publishing source instructions](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site).
