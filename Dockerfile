# All-in-one self-hosted SweepRoute Node (Rust API + Embedded SPA + PostgreSQL + Valkey)
FROM rust:1.100-alpine AS builder
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN cargo build --release --target x86_64-unknown-linux-musl

FROM debian:bookworm-slim
ARG S6_OVERLAY_VERSION=3.2.0.2
ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl xz-utils postgresql valkey-server || \
      apt-get install -y --no-install-recommends ca-certificates curl xz-utils postgresql redis-server \
    && rm -rf /var/lib/apt/lists/* \
    && curl -fsSL "https://github.com/just-containers/s6-overlay/releases/download/v${S6_OVERLAY_VERSION}/s6-overlay-noarch.tar.xz" | tar -C / -Jxpf - \
    && curl -fsSL "https://github.com/just-containers/s6-overlay/releases/download/v${S6_OVERLAY_VERSION}/s6-overlay-x86_64.tar.xz" | tar -C / -Jxpf -

COPY --from=builder /src/target/x86_64-unknown-linux-musl/release/sweeproute-node /usr/local/bin/sweeproute-node
COPY docker/entrypoint.sh /usr/local/bin/sweeproute-entrypoint.sh
RUN chmod +x /usr/local/bin/sweeproute-node /usr/local/bin/sweeproute-entrypoint.sh

ENV PORT=8080 \
    DATA_DIR=/data \
    DATABASE_URL=postgres://sweeproute:sweeproute@127.0.0.1:5432/sweeproute \
    VALKEY_URL=redis://127.0.0.1:6379

VOLUME ["/data"]
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/sweeproute-entrypoint.sh"]
