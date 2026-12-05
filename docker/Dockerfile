# PhotoFinder: CPU-only Linux image (for a VPS or any Docker host).
#
# Build from the repository root:
#   docker build -f docker/Dockerfile -t photofinder:dev .
#
# Run (dashboard on this machine only, guest pages on port 8471):
#   docker run -d --name photofinder -p 127.0.0.1:8470:8470 -p 127.0.0.1:8471:8471 \
#     -v "$PWD/photos:/photos:ro" -v "$PWD/data:/data" photofinder:dev
#
# The app runs as user 1000:1000, so the host folder mounted at /data must be writable by
# that user (`sudo chown -R 1000:1000 data`). See README.md, "Running on a VPS with Docker".

# ---- Stage 1: the two web front ends (guest + admin) -------------------------------------
# Node 22 LTS (the web toolchain supports ^20.19 || >=22.12; Node 20 is end-of-life).
FROM node:22-slim AS web
WORKDIR /src/web
# Manifests first so the dependency layer is cached until they change.
COPY web/package.json web/package-lock.json ./
COPY web/shared/package.json shared/
COPY web/guest/package.json guest/
COPY web/admin/package.json admin/
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# ---- Stage 2: the photofinder binary (release, CPU only) ---------------------------------
# The `directml` feature of ONNX Runtime is gated to Windows in pf-inference's manifest, so this
# is a plain CPU build. ONNX Runtime is linked statically (ort downloads the prebuilt library
# at build time, so this stage needs network access).
#
# rust-toolchain.toml is deliberately not copied: it names the "stable" channel plus
# rustfmt/clippy, which would make rustup download a second toolchain on top of the one the
# image already has (the current stable, which meets the ort MSRV and edition 2024).
FROM rust:1-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY crates crates
# rust-embed compiles these folders into the binary.
COPY --from=web /src/web/guest/dist web/guest/dist
COPY --from=web /src/web/admin/dist web/admin/dist
# Cache mounts keep crates, build artefacts and the ONNX Runtime download between builds.
# The binary is copied out in the same step because cache mounts are not part of the image.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/root/.cache/ort.pyke.io \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p photofinder \
    && install -m 0755 target/release/photofinder /usr/local/bin/photofinder

# ---- Stage 3: runtime -------------------------------------------------------------------
# Same Debian release as the build stage, so the glibc and libstdc++ the binary was linked
# against are present (ONNX Runtime is C++ and needs libstdc++6, which the slim image has).
# ca-certificates: HTTPS for the first-run model download and the cloudflared download.
FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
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

ENV PHOTOFINDER_DATA_DIR=/data \
    PHOTOFINDER_BIND=0.0.0.0
USER photofinder
WORKDIR /data
VOLUME ["/data", "/photos"]
# 8470: dashboard + guest pages. 8471: guest pages only (the port cloudflared or a reverse
# proxy points at).
EXPOSE 8470 8471
# The server shuts down cleanly (stops the tunnel, finishes requests) on Ctrl+C, i.e. SIGINT.
STOPSIGNAL SIGINT
ENTRYPOINT ["photofinder", "--no-open"]
