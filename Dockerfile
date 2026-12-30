# All-in-one self-hosted SweepRoute Node (Rust API + Embedded SPA + PostgreSQL)
# Frontend build: the dashboard is a Vite/React app (web/). Its output
# (web/dist) is embedded into the Rust binary by rust-embed, so it must
# exist before the application-layer cargo build below. The final
# image gains nothing at runtime — the assets are inside the binary.
FROM node:24-alpine AS webbuild
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM rust:alpine AS builder
RUN apk add --no-cache musl-dev git ca-certificates curl
RUN rustup toolchain install 1.101.0 --profile minimal && rustup default 1.101.0 && rustup target add x86_64-unknown-linux-musl
WORKDIR /src
# Optional deploy-time feature selection. Empty (the default) builds
# exactly the default feature set, unchanged. A deployment may pass a
# comma-separated feature list (for example the testnet deployment
# passes blacklist-monitor,onramp-embed,offramp) through the build
# argument; Coolify injects build-time environment variables as build
# arguments, so the selection lives in the deployment configuration,
# never in source defaults.
ARG SWEEPROUTE_FEATURES=""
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
    && if [ -n "$SWEEPROUTE_FEATURES" ]; then FEATURE_ARGS="--features $SWEEPROUTE_FEATURES"; else FEATURE_ARGS=""; fi \
    && RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --package sweeproute-node $FEATURE_ARGS --target x86_64-unknown-linux-musl
# Application layer: real sources replace the dummy entry points. The
# touch forces Cargo to rebuild the local crates (its fingerprint check
# is timestamp based) while reusing the dependency artifacts baked into
# the dependency layer above.
COPY migrations ./migrations
COPY --from=webbuild /web/dist ./web/dist
COPY src ./src
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    touch src/main.rs crates/sweeproute-modules/src/lib.rs \
    && if [ -n "$SWEEPROUTE_FEATURES" ]; then FEATURE_ARGS="--features $SWEEPROUTE_FEATURES"; else FEATURE_ARGS=""; fi \
    && RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --package sweeproute-node $FEATURE_ARGS --target x86_64-unknown-linux-musl \
    && cp target/x86_64-unknown-linux-musl/release/sweeproute-node /sweeproute-node

FROM debian:bookworm-slim
ENV DEBIAN_FRONTEND=noninteractive

# Runtime attack-surface trim (2026-12-30 dedup and
# surface audit): procps STAYS — it was removed in the
# first cut of this trim and the hardened smoke probe
# proved it load-bearing: scripts/smoke_test.py runs
# `ps -eo user,comm` inside the container to verify the
# processes run as non-root (exit 127 without it). Nothing
# else in the image calls a procps tool, but that one
# security probe is reason enough to keep the package.
# Of the PostgreSQL tool set only the seven binaries
# actually called are kept (initdb, pg_ctl, postgres,
# psql, pg_dump, createdb from the entrypoint, backup and
# restore scripts, plus dropdb, which the smoke test's
# backup/restore drill runs inside the container — its
# absence failed that drill in CI, the same way ps did);
# the rest (pg_restore, pg_basebackup, vacuumdb and
# friends) are deleted in this same layer so they never
# persist in the image. libllvm14 is removed: it is
# present only as PostgreSQL's JIT dependency, the
# entrypoint forces jit = off at every boot, and without
# the plugin an accidental jit = on fails closed instead
# of loading it. The throwaway-instance proof for this
# trim (dashboard, money path, backup, restore, forced
# JIT attempt) is recorded in the audit report.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates openssl procps tini postgresql \
    && rm -rf /var/lib/apt/lists/* \
    && for tool in /usr/lib/postgresql/*/bin/*; do \
         case "$(basename "$tool")" in \
           initdb|pg_ctl|postgres|psql|pg_dump|createdb|dropdb) ;; \
           *) rm -f "$tool" ;; \
         esac; \
       done \
    && dpkg --remove --force-depends libllvm14 \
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
