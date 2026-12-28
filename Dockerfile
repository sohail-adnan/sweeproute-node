# All-in-one self-hosted SweepRoute Node (Rust API + Embedded SPA + PostgreSQL)
FROM rust:alpine AS builder
RUN apk add --no-cache musl-dev git ca-certificates curl
RUN rustup toolchain install 1.101.0 --profile minimal && rustup default 1.101.0 && rustup target add x86_64-unknown-linux-musl
WORKDIR /src
# Dependency layer: copy only the Cargo manifests and build every
# dependency against dummy entry points. This layer stays cached when
# only application source changes, so a source-only change rebuilds just
# the two local crates instead of the whole dependency tree.
# NOTE: /src/target is deliberately NOT a cache mount here or below.
# Measured on CI run 52361760888: with the target cache mount, the dummy
# build re-ran in full (2m48s, crates re-downloaded) because the mount
# content was not restored between GitHub Actions runs, while plain
# layers WERE restored (CACHED). Baking the dependency artifacts into
# this layer makes the layer cache itself carry them; a cache mount
# over /src/target would shadow the baked-in artifacts.
COPY Cargo.toml Cargo.lock ./
COPY crates/sweeproute-modules/Cargo.toml crates/sweeproute-modules/Cargo.toml
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    mkdir -p src crates/sweeproute-modules/src \
    && printf 'fn main() {}\n' > src/main.rs \
    && : > crates/sweeproute-modules/src/lib.rs \
    && RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --package sweeproute-node --target x86_64-unknown-linux-musl
# Application layer: real sources replace the dummy entry points. The
# touch forces Cargo to rebuild the local crates (its fingerprint check
# is timestamp based) while reusing the dependency artifacts baked into
# the dependency layer above.
COPY migrations ./migrations
COPY web ./web
COPY src ./src
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    touch src/main.rs crates/sweeproute-modules/src/lib.rs \
    && RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --package sweeproute-node --target x86_64-unknown-linux-musl \
    && cp target/x86_64-unknown-linux-musl/release/sweeproute-node /sweeproute-node

FROM debian:bookworm-slim
ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates openssl procps tini postgresql \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system sweeproute \
    && useradd --system --gid sweeproute --no-create-home --shell /usr/sbin/nologin sweeproute

COPY --from=builder /sweeproute-node /usr/local/bin/sweeproute-node
COPY docker/entrypoint.sh /usr/local/bin/sweeproute-entrypoint.sh
COPY docker/supervision.sh /usr/local/bin/sweeproute-supervision.sh
COPY docker/backup.sh /usr/local/bin/sweeproute-backup.sh
COPY docker/restore.sh /usr/local/bin/sweeproute-restore.sh
RUN chmod 755 /usr/local/bin/sweeproute-node /usr/local/bin/sweeproute-entrypoint.sh /usr/local/bin/sweeproute-supervision.sh \
              /usr/local/bin/sweeproute-backup.sh /usr/local/bin/sweeproute-restore.sh

ENV PORT=8080 \
    DATA_DIR=/data

VOLUME ["/data"]
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/${PORT:-8080} && printf 'GET /health HTTP/1.0\\r\\nHost: 127.0.0.1\\r\\n\\r\\n' >&3 && grep -q '\"status\":\"ok\"' <&3"]

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/sweeproute-entrypoint.sh"]
