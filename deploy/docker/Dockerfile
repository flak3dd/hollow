# syntax=docker/dockerfile:1.7
#
# hollow-node image (spec §5). Copy to deploy/docker/Dockerfile in the hollow
# repository and build from the repo root:
#
#   docker buildx build --platform linux/amd64,linux/arm64 \
#     -f deploy/docker/Dockerfile -t ghcr.io/<you>/hollow-node:latest --push .
#
# Not built or tested from the iPhone project: check the build-stage packages
# against the workspace's real native dependencies on first build.

############################
# 1. Build
############################
FROM rust:1-bookworm AS build
WORKDIR /src

RUN apt-get update \
 && apt-get install -y --no-install-recommends pkg-config libssl-dev clang cmake \
 && rm -rf /var/lib/apt/lists/*

COPY . .

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p hollow-api \
      --bin hollow-node --bin hollow-api --bin hollow \
 && mkdir -p /out \
 && cp target/release/hollow-node target/release/hollow-api target/release/hollow /out/

############################
# 2. Runtime
############################
FROM debian:bookworm-slim
ARG TARGETARCH
# Pin a release for reproducible images, e.g. --build-arg CLOUDFLARED_VERSION=2025.11.1
ARG CLOUDFLARED_VERSION=latest

# Debian's chromium is used on both arches: Chrome for Testing has no linux-arm64
# build. Engine::discover_system finds /usr/bin/chromium.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      chromium xvfb xauth \
      fonts-liberation fonts-noto-core fonts-noto-cjk fonts-noto-color-emoji \
      ca-certificates curl tini tzdata dbus-x11 \
 && rm -rf /var/lib/apt/lists/*

RUN set -eu; \
    case "$TARGETARCH" in amd64|arm64) ;; *) echo "unsupported arch $TARGETARCH"; exit 1;; esac; \
    if [ "$CLOUDFLARED_VERSION" = "latest" ]; then \
      url="https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-${TARGETARCH}"; \
    else \
      url="https://github.com/cloudflare/cloudflared/releases/download/${CLOUDFLARED_VERSION}/cloudflared-linux-${TARGETARCH}"; \
    fi; \
    curl -fsSL -o /usr/local/bin/cloudflared "$url"; \
    chmod 0755 /usr/local/bin/cloudflared

COPY --from=build /out/ /usr/local/bin/

# Non-root: Chromium keeps its sandbox (no --no-sandbox) using user namespaces.
RUN useradd --create-home --uid 10001 --shell /usr/sbin/nologin hollow \
 && mkdir -p /data \
 && chown hollow:hollow /data

ENV HOLLOW_DATA_DIR=/data \
    HOLLOW_API_PORT=8787 \
    HOLLOW_CLOUDFLARED_BIN=/usr/local/bin/cloudflared \
    HOLLOW_DISPLAY=auto \
    TZ=UTC

VOLUME ["/data"]
USER hollow
WORKDIR /home/hollow

HEALTHCHECK --interval=30s --timeout=10s --start-period=60s --retries=3 \
  CMD ["hollow-node", "status", "--quiet"]

STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/bin/tini", "--", "hollow-node"]
CMD ["run"]
