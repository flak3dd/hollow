# syntax=docker/dockerfile:1
#
# Hollow Node — Always-on headless execution node for Hollow & Hollow Carry.
# Runs on any Linux mini-PC, NAS (Synology/QNAP/Unraid), Mac Docker VM, or $5 VPS.
#
# Build:
#   docker build -t hollow-node:latest .
#
# Pair your phone (renders a scannable QR code in the terminal):
#   docker exec -it hollow-node hollow-node pair --name "Home Node" --scopes full --mailbox

FROM rust:1.89-bookworm AS builder
WORKDIR /src

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release -p hollow-api --bin hollow-node --bin hollow-mcp

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    chromium \
    curl \
    fonts-liberation \
    fonts-noto-color-emoji \
    tini \
    && rm -rf /var/lib/apt/lists/*

RUN groupadd --gid 10001 hollow \
    && useradd --uid 10001 --gid hollow --create-home --home-dir /home/hollow hollow \
    && mkdir -p /data \
    && chown -R hollow:hollow /data /home/hollow

COPY --from=builder /src/target/release/hollow-node /usr/local/bin/hollow-node
COPY --from=builder /src/target/release/hollow-mcp /usr/local/bin/hollow-mcp

# Chromium is on PATH at /usr/bin/chromium. The engine probes that path
# directly; there is no CHROME_BIN setting.
ENV HOLLOW_DATA_DIR=/data \
    HOLLOW_API_PORT=8787 \
    HOLLOW_NODE_NAME="Hollow Docker Node" \
    RUST_LOG=info

VOLUME ["/data"]
EXPOSE 8787

USER hollow
WORKDIR /home/hollow

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["hollow-node", "status", "--data-dir", "/data", "--json"]

ENTRYPOINT ["/usr/bin/tini", "--", "hollow-node"]
CMD ["run", "--data-dir", "/data", "--port", "8787"]
