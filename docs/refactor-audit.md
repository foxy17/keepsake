# Keepsake refactor audit

Keepsake indexes the owner’s event photos on one machine and serves a private gallery where guests can find their photos with a selfie. This review assumes one host and the design target of 200 or more guests arriving in a short burst. The priority is keeping those galleries available and keeping the owner’s sharing choices reliable. [Design and load assumptions](superpowers/specs/2026-12-06-selfie-photo-finder-design.md#load-my-call)

I reviewed `feat/photofinder` at `4407f57`, which includes the store/search and admin web parts of the exclusion feature. The server portion was still in flight. Locations and physical line counts refer to that snapshot. Rebase the suggested changes onto the completed feature and check its new server tests before starting.

## Must fix

### 1. A saved dashboard port can make a Docker deployment unreachable

- **Location** — `docker-compose.yml:13–26`, `crates/pf-server/src/router.rs:180–200`, `crates/pf-server/src/admin/settings.rs:23–39`, `web/admin/src/screens/Settings.tsx:56–64`.
- **Problem** — Compose forwards to container ports 8470 and 8471. The binary prefers the saved port if there is no CLI or environment override. A port change in the dashboard or a database copied from another host can move both listeners after restart while the mappings stay fixed.
- **Change** — Set `PHOTOFINDER_PORT: "8470"` in Compose and let operators change the two host-side mappings while preserving loopback defaults. Document that Compose controls the listener port. In a follow-up if the setting still causes confusion, expose the override in the settings response and render the port read-only when it is managed externally.
- **Effort / risk / priority** — S / low. Custom installations will need to carry over their host-side mappings. / **Do now**.

### 2. A transient gallery refresh failure can leave withdrawn photos visible

- **Location** — `web/guest/src/screens/Gallery.tsx:163–211` and `:245–254`, `web/guest/src/app.test.tsx:664`.
- **Problem** — The revision effect clears `stale` before `syncShared` succeeds. If `photoIds` fails transiently, later heartbeats with the same revision leave the displayed list, viewer and selection stale. A pending Select All request also applies its result without checking whether the view or revision has changed.
- **Change** — Record the applied revision only after a successful refresh or reconciliation. Retry a transient failure on a subsequent heartbeat or with a bounded backoff, and ignore results tied to superseded view/revision requests. Extend the existing withdrawal test to fail the first refresh, recover at the same revision, and resolve an older Select All request late. Keep the server’s authorization tests as the guarantee for access to withdrawn content.
- **Effort / risk / priority** — M / medium. Changes can regress paging and viewer continuity during a live gallery update. / **Do now**.

### 3. Original-file delivery needs one filesystem containment check

- **Location** — `crates/pf-server/src/guest/mod.rs:178–219`, `crates/pf-server/src/guest/images.rs:130–142`, `crates/pf-server/src/guest/zip.rs:206–318`, `crates/pf-indexer/src/scan.rs`.
- **Problem** — `original_path` checks path components lexically. Single downloads and ZIP generation then open the path and check that the opened object is a regular file. If a link or junction changes in the photo tree after indexing, those checks cannot establish that the opened file remains inside the event’s configured folder.
- **Change** — Use one original-file opener for both routes. Resolve and validate containment against the event root, then stream from the validated handle. For filesystems that permit concurrent untrusted edits, use an open-beneath-root mechanism on supported platforms and test the Windows reparse-point behavior before making the same guarantee there. Preserve a 404 for a missing single original and `MISSING.txt` for missing archive entries. Add a regression test for a linked path resolving outside the folder.
- **Effort / risk / priority** — M / medium. Linked folders and Windows path normalization need explicit coverage. / **Do now**.

### 4. The default tunnel download blocks a complete ARM64 release

- **Location** — `crates/pf-tunnel/src/locate.rs:14–42`, `crates/pf-inference/Cargo.toml:7–16`, `Cargo.toml:42`, `docker/Dockerfile:26–69`.
- **Problem** — The pinned `ort-sys` 2.0.0-rc.15 distribution table lists CPU binaries for `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`. The app’s non-Windows tunnel fallback always downloads Linux AMD64. An ARM64 container could start successfully and then fail when the owner clicks **Start public link**. The fallback also uses an unversioned executable download with neither hash nor size.
- **Change** — Select the download by OS and architecture, pin a known `cloudflared` release and verify its per-platform checksum through `download_verified`. Keep discovery of an operator-installed binary on `PATH`. Build and smoke-test each Linux architecture with the same glibc-based images. Prefer native builders for release compilation. Require real CPU model loading and a working tunnel on native ARM64 before advertising ARM64 support. [Cloudflared release assets and checksums](https://github.com/cloudflare/cloudflared/releases) · [Docker multi-platform builds](https://docs.docker.com/build/building/multi-platform/)
- **Effort / risk / priority** — M / medium. The pinned archive table establishes feasibility. The native build, runtime linkage, model load and tunnel still need verification. / **Do now** before publishing ARM64.

## Should fix

### 5. Give Docker a reliable startup check and a short path to first run

- **Location** — `docker/Dockerfile:14–81`, `docker-compose.yml:1–32`, `.dockerignore:1–14`, `README.md:209–265`, `crates/pf-server/src/admin/auth.rs:112–121`.
- **Problem** — The image runs `--version` at build time and starts unprivileged, but Compose has no HTTP health status. Setup requires a source checkout and a writable UID-1000 bind mount. The JS dependency layer copies three manifests despite there being a fourth workspace, `e2e`. A clean build can therefore install a different workspace set from an ordinary `npm ci`. The build context excludes large standard directories but lacks rules for common local environment files.
- **Change** — Retain the three stages, Debian build/runtime compatibility, locked installs, and Cargo/ORT cache mounts. Include the e2e manifest in the dependency layer so npm sees the same workspace graph. Give the mutable build cache mounts platform-specific identities if architectures share a builder. Add a lightweight HTTP probe with a short timeout against container-local `/admin/api/state`, which works before admin setup and while models are loading. Use a named volume for `/data` in the prebuilt-image recipe. Retain and document the existing bind-mount recipe for users who already have `./data` or move it between hosts. Keep photos read-only and use explicit ignore rules for local env files while preserving tracked `.env.mock` files. Document `docker compose up -d --build --wait` for source users and the equivalent `up -d --wait` in the release Compose recipe.
- **Effort / risk / priority** — M / medium. Replacing an existing mount without migration would make an existing gallery appear empty. Health should report that HTTP and SQLite are responding, with model readiness shown in the dashboard. / **Do now**.

### 6. Add CI and publish an image people can pull

- **Location** — No tracked `.github/workflows/` at the snapshot, `web/package.json:4–12`, `web/e2e/package.json:6–8`, `README.md:215–229`, `crates/pf-server/src/assets.rs`.
- **Problem** — No PR gate runs the Rust and web checks or builds the Linux image. The release binary embeds the frontends, so Cargo can start from tracked placeholder dist folders while a package still lacks a built app. End users also have to run the Rust build and download ONNX Runtime binaries themselves.
- **Change** — On pull requests and main-branch pushes, run locked web install, web build/test, fmt, Clippy and Rust tests. Build the web bundles before the Rust checks that build the binary. Start with Linux and include Windows coverage for DirectML build/link and packaging. Run a Linux image smoke check with disposable data and `--fake-analyzer`. Add a separate tag-triggered GHCR workflow using `GITHUB_TOKEN` with package write permission scoped to publication and pinned action revisions. Publish versioned `ghcr.io/<owner>/keepsake` images and attach a small Compose file that references the released version. Start with AMD64 if ARM64 has yet to meet finding 4. Keep models downloaded on first use under their existing licence terms. [GitHub guidance for publishing images](https://docs.github.com/en/actions/tutorials/publish-packages/publish-docker-images)
- **Effort / risk / priority** — M / medium. Verify anonymous pulls and confirm the claimed architecture variants before announcing the release. / **Do now** for CI and AMD64 packaging.

### 7. Delete the unused browser-launch dependency and clarify the product name

- **Location** — `Cargo.toml:41`, `crates/photofinder/Cargo.toml:14`, `Cargo.lock`, `crates/pf-server/src/router.rs:154–172`, `README.md:1–29`, `docs/images/keepsake-banner.png`.
- **Problem** — No workspace source calls the `open` crate. Browser launch is already implemented in `pf-server`. The README still opens with SelfieSift and refers to a banner path absent from the tracked snapshot. The CLI, package names, database file and environment variables retain PhotoFinder-era identifiers.
- **Change** — Remove both declarations of `open` and refresh `Cargo.lock`. Use Keepsake and the tracked banner in the README. Keep the existing `pf-*` crate names, binary, database filename, `PHOTOFINDER_*` variables and `@photofinder/*` imports. A binary rename would require an alias and coordinated updates to scripts, Compose, tests, release assets and operator automation. Revisit it only with a deliberate packaging transition. A new GHCR image can use the Keepsake name from its first release.
- **Effort / risk / priority** — S / low for dependency and presentation cleanup. M / medium for a binary or package rename. / **Do now** for cleanup and **skip** the internal rename.

### 8. Extract startup and the ZIP encoder at their existing boundaries

- **Location** — `crates/pf-server/src/router.rs` (620 lines), `run` at `:180–264` (85 lines), `crates/pf-server/src/guest/zip.rs` (741 lines), `start` at `:74–177` (104 lines), `produce` at `:206–277` (72 lines), and `writer` at `:343–592` (250 lines).
- **Problem** — Route/layer changes share a file with engine startup, local browser launch, platform signal handling and graceful shutdown. ZIP route policy, file streaming, binary serialization and format tests also share a file. Changing either surface requires reading unrelated code to review it safely.
- **Change** — Move run/listener lifecycle into a private child of `router`, re-exporting `run` from the existing location. Move the ZIP writer and its format tests into `guest/zip/writer.rs`. Keep route authorization, stream cancellation and producer error handling next to the ZIP handler. Extract the archive item planning from `start` only if the containment work leaves a clear, testable step. Preserve the stored ZIP format with known CRC and sizes in the local header for Android readers, ZIP64 compatibility, missing-file reports and abort-on-write-error behavior.
- **Effort / risk / priority** — M / medium. Existing shutdown, public/admin separation, ZIP64 and interrupted-stream tests are the acceptance criteria. / **Later**.

### 9. Make HTTP error policy easy to find and preserve deliberate differences

- **Location** — `crates/pf-server/src/admin/mod.rs:72–117`, `crates/pf-server/src/admin/auth.rs:124–137`, `crates/pf-server/src/guest/enter.rs:25–39`, `crates/pf-server/src/guest/photos.rs:29–42`, `crates/pf-server/src/error.rs:98–125`, `crates/pf-server/src/admin/events.rs:278–298` and `crates/pf-server/src/guest/images.rs:42–74`.
- **Problem** — Common JSON, query and path extractors live under `admin`, while guest routes implement their own mappings. The admin thumbnail path logs unexpected I/O as a 500 and identifies a missing cache file. Guest routes treat most I/O errors as missing, so an operator can lose the distinction between a missing file and a broken cache mount.
- **Change** — Move the reusable extractors to the server error module and reuse rejection-mapping functions at routes that intentionally defer errors until after permission or rate-limit checks. Keep guest-specific wording, HTML errors on direct downloads, and existing status codes unless a regression test specifies the intended change. Log operational I/O failures internally and keep private paths out of guest-facing errors.
- **Effort / risk / priority** — M / medium. Add table-driven assertions for malformed input and preserve the order of setup checks on the public surface. / **Later**.

### 10. Keep the crate graph and separate the indexer’s preparation from publication

- **Location** — `Cargo.toml:10–21`, `crates/pf-core/src/api.rs:47` and `:161` (541 lines), `crates/pf-core/src/testing.rs:5–27`, `crates/pf-indexer/src/manager.rs:188–319` (`run_once`, 132 lines), `crates/pf-indexer/src/worker.rs:131–223` (`process`, 93 lines).
- **Problem** — The index manager combines scanning/planning, deletion order and scheduling in one pass. The worker combines decode/inference and publication to SQLite, cache and the live search index. The changes that replace an indexed photo are hard to review because the consistency rules are spread through the worker body. Separately, `pf-core::testing::assets_dir` is also used by `xtask`, so simply hiding the whole module behind `cfg(test)` would break callers.
- **Change** — Keep `pf-store` for SQLite and `pf-search` for the pure in-memory search layer. Keep `pf-imaging` and `pf-inference` independently testable, `pf-tunnel` responsible for its child process, and `pf-eval` and `xtask` out of the server. `pf-services` currently groups small policy modules and needs no additional split. Within the indexer, extract the publish step with its rollback from `process` and give `run_once` a discrete scan/apply step only where that leaves a clear input and output. Reuse existing imaging/analyzer primitives in the eval path without making eval go through SQLite. Keep the current `pf_core::api` import path and generated TypeScript names if guest/admin DTOs eventually move into child modules. Move `assets_dir` to a neutral module only when changing its callers yields a tangible benefit.
- **Effort / risk / priority** — M / medium for the indexer extraction. Regression coverage should include replace, cache write failure, pause, fresh rescan and live search visibility. / **Later** for indexer work and **skip** crate reshuffling.

### 11. Share HTTP failure parsing and keep screen state close to its feature

- **Location** — `web/admin/src/api.ts:81–149` and `:237–295` (295 lines total), `web/guest/src/api.ts:30–74`, `web/guest/src/screens/Gallery.tsx:70–413` (344-line component, 413-line file), `web/admin/src/components/PhotosPanel.tsx:32–287` (256-line component, 298-line file), `web/admin/src/components/EventSettings.tsx:13–162` (150-line component, 292-line file).
- **Problem** — Admin and guest both define `ApiError` and parse failed responses, but guest also has network/tunnel retry semantics. The gallery already has presentation components and the remaining complexity is asynchronous list, revision, selection and viewer state. The admin Photos panel similarly owns query and selection behavior alongside the grid.
- **Change** — Put the shared `ApiError` fields and tolerant failed-response parser in `web/shared`. Keep admin’s session guard/message mapping and guest’s retry, status-code fallbacks and header interpretation close to their clients. Move the gallery’s paging and revision reconciliation into a feature-local hook after finding 2 is tested. On admin, extract the photo grid or query/selection logic from `PhotosPanel` when the next functional change gives it a stable boundary. Keep the embedded forms in `EventSettings` while they still use its local patch and dialog state.
- **Effort / risk / priority** — M / medium. Verify the guest’s non-JSON 429/503 cases, retry hints, and the admin’s unauthorized callback. / **Later**.

### 12. Give each CSS feature one home

- **Location** — `web/guest/src/styles.css` (937 lines), `.empty` at `:491` and `:716`, gallery at `:464` and viewer at `:799`. `web/admin/src/styles.css` (1,003 lines), photos at `:711` and dialogs at `:888`.
- **Problem** — The two guest `.empty` rules cascade onto the same element. Reading the rule near the gallery header is insufficient to predict the real computed styles. Admin’s new Photos section is already independently sizeable and can be edited without stepping through global layout and forms.
- **Change** — Merge the duplicate guest rule while maintaining its computed values. Keep tokens, resets and common controls in each app’s base CSS, with ordered guest gallery/viewer and admin Photos style files. Keep everything else where it is until it has a similarly clear feature boundary. The two apps use their own layouts and control treatments, so keep separate themes.
- **Effort / risk / priority** — S / low. Check cascade order, mobile viewports and reduced-motion behavior. / **Later**.

### 13. Cut tests that prove nothing and spend integration time on real boundaries

- **Location** — `crates/pf-server/src/admin/tests.rs` (2,741 lines), `crates/pf-server/src/guest/tests.rs` (2,028 lines), `crates/pf-indexer/tests/indexer.rs:651–695` (919-line file), `crates/pf-store/tests/store.rs` (953 lines), `crates/photofinder/tests/real_e2e.rs:111–386` (276-line scenario), `web/e2e/global-setup.ts:46–88`, `web/e2e/playwright.config.ts:13–21`, both `web/*/src/smoke.test.ts`.
- **Problem** — The duplicated Vitest scaffolds only assert arithmetic and a literal typed as `EventPublic`. Rust fixture coverage is broad, but mixed route suites are expensive to navigate and several async tests depend on elapsed wall time. The browser suite is a real release-binary scenario with shared state, so one failure can hide later checks. `npm --prefix web test` omits that suite. Rust real-model and multi-GB ZIP tests are opt-in.
- **Change** — Delete the two scaffold tests. Split the Rust route test suites by auth, indexing/settings and delivery, retaining the current fixture helpers in a test-only sibling. Replace fixed sleeps only where the test can wait for an actual job or synchronization signal. Keep the serial browser journey and real-model Rust check since they cover different boundaries. Add a small separate fresh-container startup check, and add a browser assertion that an already-open gallery and direct delivery reflect an owner withdrawal if the in-flight feature leaves this uncovered. Leave native inference and large ZIP runs opt-in, and document the commands and assets they need.
- **Effort / risk / priority** — M / low for scaffolds and grouping, medium for timing changes. / **Do now** for the release smoke check and any uncovered withdrawal regression, **later** for moving suites.

## Nice to have

### 14. Keep deployment settings and protocol constants distinct

- **Location** — `crates/pf-core/src/config.rs:33–54`, `crates/pf-server/src/guest/selfie.rs:90–106`, `web/guest/src/app.tsx:8`, `web/guest/src/screens/Gallery.tsx:10–11`.
- **Problem** — `HEARTBEAT_SECS` has no Rust callers and mirrors an active TypeScript timer. The browser sends `limit=60` even though the server already defaults to 60. The adjust UI and server currently agree on ±2, and the upload error string repeats the byte limit in words.
- **Change** — Delete the unused Rust heartbeat constant and omit the browser page-size parameter if its client and mock can use the server default. Derive the upload message from `SELFIE_MAX_BYTES`. Keep the adjustment bound stable and covered by a contract test if it changes. Keep size, rate, buffer and ZIP constants as named policy or format values. Expose an operator setting for worker/queue capacity only if a measured small-host bottleneck remains after tuning the existing thread setting.
- **Effort / risk / priority** — S / low. Ensure mock paging and explicit test callers still work. / **Later**.

### 15. Make current operator and contributor docs discoverable

- **Location** — `.gitignore:1–11`, `.gitattributes:1–2`, `scripts/build.ps1:36–50`, `scripts/package.ps1:90–135`, `docs/smoke-test.md`, `docs/eval-baseline.md`, `docs/superpowers/`, `docs/images/generation-report.md`.
- **Problem** — Current manual checks, evaluation evidence and historical plans are present, but some working commands live only in the plan and source comments. `docs/images/candidates/` appears as local noise. The Windows scripts intentionally embed web bundles first and package real DLL contents, including the C++ runtime, so Docker alone cannot replace them.
- **Change** — Put current build, tests, type regeneration and real-asset prerequisites on one contributor page. Keep manual smoke and evaluation docs where they are and keep implementation plans under `docs/superpowers/`. Ignore the local candidate directory and common untracked env files while preserving committed mock config. Clarify which image references in the generation report are historical local files. Keep the Windows packaging verification and generated TS line-ending rule.
- **Effort / risk / priority** — S / low. Preserve intentional tracked art and check the packaging command in Windows CI. / **Later**.

## Audit verification

`cargo fmt --all --check` and `docker compose config -q` passed on the shared checkout. The existing local AMD64 `photofinder:dev` image was 144.6 MB by `docker image inspect`, with a 54.1 MB binary layer by `docker image history`. A disposable offline launch of its shell confirmed UID/GID 1000, resolved C++/glibc libraries and a working `photofinder --version`. The image had no configured healthcheck. Keep the slim Debian base, and measure a release strip change before trading away diagnostics. [Docker build best practices](https://docs.docker.com/build/building/best-practices/)

The audit prioritized request, persistence and deployment boundaries over inference math and dependency-by-dependency reachability. A fresh image build, native ARM64 run, public tunnel, full Clippy/test/build suites and performance profiling remain unverified. Keep the crate boundaries and prioritize predictable Docker startup, verified release artifacts, and the gallery and file-delivery fixes. Deleting the two scaffold tests and the unused declarations removes 25 source and manifest lines and one direct dependency, plus the resulting lockfile changes.

## Ordered refactor plan

Start after the exclusion server routes and tests merge. Each chunk has disjoint write ownership. Use separate worktrees so validation can rebuild the web bundles and regenerate bindings without colliding. Run these commands from the root on each merged wave, after `npm --prefix web ci`. In the table, **Rust** and **Web** refer to these exact checks.

```text
# Web
npm --prefix web run build
npm --prefix web test

# Rust, after the web build for checks that exercise the embedded bundle
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| Wave | Chunk and findings | Write ownership | Verification |
| --- | --- | --- | --- |
| 1 | A. Source Docker install and public branding (1, 5, 7) | `docker/Dockerfile`, `docker-compose.yml`, `.dockerignore`, `README.md` | Web and Rust. `docker compose config -q` and `docker compose build`. Start a disposable instance with `docker compose up -d --wait`, check the two surfaces, test a persisted non-default dashboard setting and verify `/photos` is read-only and `/data` survives recreation. |
| 1 | B. PR checks and dependency cleanup (6, 7) | `.github/workflows/ci.yml`, `Cargo.toml`, `Cargo.lock`, `crates/photofinder/Cargo.toml` | Web and Rust on Linux and Windows. Confirm `cargo tree -p photofinder` contains no `open` and run `pwsh scripts/package.ps1` on Windows. |
| 1 | C. Gallery refresh correctness (2, 11, 14) | `web/guest/src/screens/Gallery.tsx`, `web/guest/src/app.test.tsx`, guest gallery-local hook files | Web. Run the same-revision retry, late selection, session expiry and viewer regressions. Land the correctness patch before extracting the hook. Omitting an explicit page size is optional if it requires adapting both clients or mocks. |
| 1 | D. Original-file delivery and guest route structure (3, 8, 9, 13, 14) | `crates/pf-server/src/guest/` | Rust. `cargo test -p pf-server guest::`, ordinary and Android ZIP readers, and a Windows run covering path behavior. Land the containment fix before moving the ZIP writer or splitting tests. Apply guest extractor reuse once J’s shared functions exist. |
| 1 | E. Native tunnel artifacts (4) | `crates/pf-tunnel/src/locate.rs` and tunnel tests | Rust. `cargo test -p pf-tunnel` and verify target-selected archive/checksum, plus a real ARM64 tunnel check after the native image is built. |
| 2 | F. Release images and operational smoke check (4–6, 13) | `.github/workflows/container.yml`, `docker/compose.release.yml`, new Docker smoke script under `docker/`, `docs/docker-release.md` | Web and Rust. After A and B, build and smoke-test AMD64, inspect the pushed manifest with `docker buildx imagetools inspect`, and verify anonymous pull and the release Compose command. After E, repeat on native ARM64 before adding that variant. Check admin isolation on the guest listener. |
| 2 | G. Index publication (10, 13) | `crates/pf-indexer/src/manager.rs`, `worker.rs`, new indexer-private files and `crates/pf-indexer/tests/indexer.rs` | Rust. `cargo test -p pf-indexer --test indexer` for replace, transient failure, pause, rescan and search consistency. |
| 2 | H. Browser HTTP client and CSS cleanup (11–13) | Both `web/*/src/api.ts`, their API tests and mocks, `web/shared/src/http.ts` and `index.ts`, app CSS and CSS entry imports, both scaffold `smoke.test.ts` files | Web. Inspect admin and guest at desktop and narrow viewport. Verify network failures and retry handling. Run `npm --prefix web/e2e test` with a built release binary, Chromium and test assets if available. Leave `PhotosPanel` extraction for its next feature change. |
| 2 | I. Contributor docs and local ignores (15) | `.gitignore`, `docs/development.md`, `docs/images/generation-report.md` | Verify documented commands from a clean checkout and run `git check-ignore` against local candidates and env paths. |
| 2 | J. Startup, admin extractors and admin tests (8, 9, 13) | `crates/pf-server/src/router.rs`, private router child files, `crates/pf-server/src/error.rs`, `crates/pf-server/src/admin/` | Rust. Run `cargo test -p pf-server router::` and `cargo test -p pf-server admin::`, including malformed setup on the public surface. Keep the existing `router::run` re-export. |
| 2 | K. Remove the unused Rust heartbeat constant and check the guest contract (14) | `crates/pf-core/src/config.rs`, `crates/pf-core/tests/contract.rs` | Rust. Search callers again after the feature merge and run `cargo test -p pf-core`. |
| 2 | L. Browser coverage for owner withdrawal, if still missing (13) | `web/e2e/tests/` | Web and Rust. With the bundled release binary and fixtures, run `npm --prefix web/e2e test` and verify the open gallery and direct delivery after a withdrawal. |

The merger should rerun all five baseline commands on the combined tree. Check generated bindings with `git diff --exit-code -- web/shared/src/generated` after Cargo tests. For the asset-backed checks, use `cargo xtask fetch-assets`, `cargo test -p photofinder --test real_e2e -- --ignored`, and `npm --prefix web/e2e test` after building the release binary and installing Chromium. Run the opt-in tunnel browser test separately when internet access is available.
