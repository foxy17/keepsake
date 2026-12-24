# Building from source

[All guides](../index.md)

Install stable Rust with rustup and Node.js 22.12 or later. Run the commands from the repository root.

## Windows

Install PowerShell 7 and the MSVC C++ build tools. For HEIC support, run `pwsh scripts/setup-libheif.ps1` once. It installs libheif with vcpkg and sets `VCPKG_ROOT` for your user. Open a new PowerShell window afterwards.

Choose a build command based on the files you need.

| Goal | Command | Output |
| --- | --- | --- |
| Build for local development | `pwsh scripts/build.ps1` | `target\release\Keepsake.exe` and its DLLs |
| Package for distribution | `pwsh scripts/package.ps1` | `dist\Keepsake.exe` and the Windows ZIP |

Both scripts build the web apps first. Add `-NoHeic` to skip HEIC support. Check the result with `.\target\release\Keepsake.exe formats`.

## Linux

The [Docker build](docker-and-vps.md#operations) installs its own dependencies. For a native Debian or Ubuntu build, install the HEIC libraries and build the web apps before compiling the server.

```sh
sudo apt-get install --no-install-recommends \
  libheif-dev libheif-plugin-libde265 pkg-config
npm --prefix web ci
npm --prefix web run build
cargo build --release --locked -p photofinder
./target/release/Keepsake formats
```

To build without HEIC support, add `--no-default-features` to the Cargo command. The Rust package name is still `photofinder`.

## Tests and coverage

Builds, formatting, linting and packaging run automatically. To run the test suites, post `@runtest` as the entire text of a new issue or pull request comment. You need write access.

On an issue, the [Tests workflow](https://github.com/foxy17/keepsake/actions/workflows/tests.yml) tests the default branch. On a pull request, it tests the latest commit on the source branch when the request is processed. The run summary shows the commit. Fork branches cannot run through this command. Check the run summary before relying on results after another push.

The following coverage figures are from an earlier Windows x64 run.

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
browser job uses the executable inside the extracted package. The separate `test:tunnel`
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
Download coverage reports from the Tests workflow run.

## Test the server command

`scripts/test-keepsake.sh IMAGE` installs, updates, breaks, backs up and restores a throwaway installation. It needs Docker and runs in CI.

## Publish the guides on GitHub Pages

1. As a repository maintainer, open **Settings → Pages** and choose
   **GitHub Actions** under **Build and deployment → Source**. The repository already
   includes a workflow at `.github/workflows/guides.yml`.
2. Merge the reviewed documentation changes into `main`. Pull requests build the
   site for validation and skip publication.
3. If you enabled Pages after merging, open **Actions → Guides → Run workflow**,
   choose `main`, and run it. Confirm that both **build** and **publish** succeeded.
4. Follow the published URL in the workflow summary. Check the home page and `/keepsake/llms.txt`.

The home page is a small Vite project in `docs-site/home`. The Features and Open source pages are in `docs-site/pages`, with their styles, scripts and pictures in `docs-site/landing`. The guides theme is in `docs-site/theme`. `docs/index.md` is published at `/keepsake/guide/`.

To preview changes locally, install `mkdocs==1.6.1` in a Python virtual environment
and Node.js 22.12 or later. Run `npm ci` and `npm run build` in `docs-site/home`, then
`python -m mkdocs serve` from the repository root.
See [GitHub's publishing source instructions](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site).

## Update the GitHub wiki

Edit the Markdown in `docs/` first. Both the website and wiki use the page list in `mkdocs.yml`.

1. In the MkDocs virtual environment run `python scripts/build-wiki.py` from the repository root. Open `dist/keepsake-wiki.zip` and check `Home.md`, `FAQ.md` and `_Sidebar.md`.
2. If the repository has no wiki pages, create the first page named **Home** in GitHub. Then [clone the wiki repository](https://docs.github.com/en/communities/documenting-your-project-with-wikis/adding-or-editing-wiki-pages) into a separate folder.
3. Extract the Markdown files into that clone. Review changed and new files with `git status` and `git diff`. Preserve any wiki-only edits and check for obsolete pages.
4. When ready to publish, commit the reviewed files in the wiki clone and push its default branch. Open the wiki home and follow a sidebar link to the FAQ.

The Guides workflow prepares a wiki archive for review. It never pushes to the wiki. To check for broken local links before a pull request, run `python -m mkdocs build --strict` and `python scripts/build-wiki.py`.
