# syntax=docker/dockerfile:1
# Keepsake (binary: photofinder): CPU-only Linux image for a VPS or any Docker host.
#
# The usual way to build and run it is Compose, from the repository root:
#   docker compose up -d --build --wait
#
# Plain Docker, from the repository root:
#   docker build -f docker/Dockerfile -t photofinder:dev .
#   docker run -d --name photofinder -p 127.0.0.1:8470:8470 -p 127.0.0.1:8471:8471 \
#     -v "$PWD/photos:/photos:ro" -v "$PWD/data:/data" photofinder:dev
#
# The app runs as user 1000:1000, so a host folder mounted at /data must be writable by that
# user (`sudo chown -R 1000:1000 data`). See README.md, "Running on a VPS with Docker".
#
# Multi-platform: `docker buildx build --platform linux/amd64,linux/arm64 ...` builds the web
# bundles once on the build machine and the Rust binary once per target platform (natively or
# under emulation). linux/amd64 is the tested platform.

# ---- Stage 1: the two web front ends (guest + admin) -------------------------------------
# The bundles are plain JS/CSS, the same for every platform, so this stage always runs on the
# build machine's own platform (no emulation, one build for a multi-platform image).
# Node 22 LTS (the web toolchain supports ^20.19 || >=22.12; Node 20 is end-of-life).
FROM --platform=$BUILDPLATFORM node:22-slim AS web
WORKDIR /src/web
# Manifests first so the dependency layer is cached until they change. Every workspace listed
# in web/package.json is copied (e2e included), so `npm ci` sees the same workspace graph as
# on a developer machine and the lockfile check matches.
COPY web/package.json web/package-lock.json ./
COPY web/shared/package.json shared/
COPY web/guest/package.json guest/
COPY web/admin/package.json admin/
COPY web/e2e/package.json e2e/
RUN --mount=type=cache,id=keepsake-npm,target=/root/.npm \
    npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# ---- Stage 2: the photofinder binary (release, CPU only) ---------------------------------
# The `directml` feature of ONNX Runtime is gated to Windows in pf-inference's manifest, so this
# is a plain CPU build. ONNX Runtime is linked statically (ort downloads the prebuilt library
# for the target at build time, so this stage needs network access).
#
# rust-toolchain.toml is deliberately not copied: it names the "stable" channel plus
# rustfmt/clippy, which would make rustup download a second toolchain on top of the one the
# image already has (the current stable, which meets the ort MSRV and edition 2024).
FROM rust:1-trixie AS build
# libheif for the default `heic` feature, found through pkg-config. libheif-dev pulls in
# libheif1 and its libde265 decoder plugin, never the x265 encoder (a Recommends).
RUN apt-get update \
    && apt-get install -y --no-install-recommends libheif-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
# Set by BuildKit, e.g. linux/amd64. The cache mounts below are kept per platform: build
# artefacts and the ONNX Runtime download are platform-specific, and Cargo's registry lock
# lives outside the mounted folders, so two platforms must not write to one shared cache.
ARG TARGETPLATFORM
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY crates crates
# rust-embed compiles these folders into the binary.
COPY --from=web /src/web/guest/dist web/guest/dist
COPY --from=web /src/web/admin/dist web/admin/dist
# Cache mounts keep crates, build artefacts and the ONNX Runtime download between builds.
# The binary is copied out in the same step because cache mounts are not part of the image.
RUN --mount=type=cache,id=keepsake-cargo-registry-$TARGETPLATFORM,target=/usr/local/cargo/registry \
    --mount=type=cache,id=keepsake-cargo-git-$TARGETPLATFORM,target=/usr/local/cargo/git \
    --mount=type=cache,id=keepsake-ort-$TARGETPLATFORM,target=/root/.cache/ort.pyke.io \
    --mount=type=cache,id=keepsake-target-$TARGETPLATFORM,target=/src/target \
    cargo build --release --locked -p photofinder \
    && install -m 0755 target/release/photofinder /usr/local/bin/photofinder

# ---- Stage 3: runtime -------------------------------------------------------------------
# Same Debian release as the build stage, so the glibc and libstdc++ the binary was linked
# against are present (ONNX Runtime is C++ and needs libstdc++6, which the slim image has).
# ca-certificates: HTTPS for the first-run model download and the cloudflared download.
FROM debian:trixie-slim
# HEIC support: libheif1 is libheif (LGPL-3.0) and libheif-plugin-libde265 its HEVC decoder
# (libde265, LGPL-3.0). libheif1 already depends on the libde265 plugin, and on an AV1 decoder
# plugin (Debian picks libheif-plugin-dav1d, BSD-2-Clause; Keepsake does not read AVIF).
# --no-install-recommends keeps libheif-plugin-x265 (a GPL encoder, only a Recommends) out.
# The licence texts stay in /usr/share/doc/*/copyright.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libheif1 libheif-plugin-libde265 \
    && rm -rf /var/lib/apt/lists/*
RUN groupadd --gid 1000 photofinder \
    && useradd --uid 1000 --gid 1000 --home-dir /data --no-create-home \
       --shell /usr/sbin/nologin photofinder \
    && mkdir -p /data /photos \
    && chown photofinder:photofinder /data
COPY --from=build /usr/local/bin/photofinder /usr/local/bin/photofinder
# Fail the image build (instead of the first `docker run`) if a shared library is missing:
# running the binary at all needs every library it links against. ldd lists them in the log.
RUN set -e; \
    if command -v ldd >/dev/null; then ldd /usr/local/bin/photofinder; fi; \
    photofinder --version
# HEIC must work in the image: fails the build if libheif or the libde265 plugin is missing.
RUN photofinder formats | tee /dev/stderr | grep -q "HEIC: yes"
COPY THIRD-PARTY-NOTICES.md /usr/share/doc/keepsake/THIRD-PARTY-NOTICES.md

# PHOTOFINDER_PORT pins the listeners to 8470 (dashboard) and 8471 (guests), the ports this
# image exposes. Without it the app would use the Port saved in the dashboard, and a change
# there (or a database copied from another machine) would move the listeners away from the
# published ports after a restart. To use other ports, change the host side of the port
# mapping (`-p 127.0.0.1:9000:8470`), not this.
# PHOTOFINDER_TRUST_PRIVATE_PROXY: a reverse proxy on the Docker host reaches the guest port
# from the bridge gateway (a private address), not from loopback, so its Cf-Connecting-Ip and
# X-Forwarded-For headers are trusted from private addresses too. Public addresses never are.
ENV PHOTOFINDER_DATA_DIR=/data \
    PHOTOFINDER_BIND=0.0.0.0 \
    PHOTOFINDER_PORT=8470 \
    PHOTOFINDER_TRUST_PRIVATE_PROXY=1
USER photofinder
WORKDIR /data
VOLUME ["/data", "/photos"]
# 8470: dashboard + guest pages. 8471: guest pages only (the port cloudflared or a reverse
# proxy points at).
EXPOSE 8470 8471

# Healthy = the dashboard listener answers HTTP and can read the database. /admin/api/state
# needs no login, works before the admin password is set and while the face models are still
# downloading or loading (model progress is shown in the dashboard, not here). Plain bash
# (/dev/tcp), so the image needs no curl or wget. Fails on a refused connection, a timeout or
# any status other than 200.
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --start-interval=2s --retries=3 \
    CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/${PHOTOFINDER_PORT:-8470} && printf 'GET /admin/api/state HTTP/1.1\\r\\nHost: localhost\\r\\nConnection: close\\r\\n\\r\\n' >&3 && read -r -t 4 _ status _ <&3 && [ \"$status\" = 200 ]"]

# The server shuts down cleanly (stops the tunnel, finishes requests) on Ctrl+C, i.e. SIGINT.
STOPSIGNAL SIGINT
ENTRYPOINT ["photofinder", "--no-open"]
