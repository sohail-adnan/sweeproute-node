# All-in-one self-hosted SweepRoute Node (Rust API + Embedded SPA + PostgreSQL + Valkey/Redis)
FROM rust:alpine AS builder
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY migrations ./migrations
COPY web ./web
COPY src ./src
RUN RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --target x86_64-unknown-linux-musl \
    && cp target/x86_64-unknown-linux-musl/release/sweeproute-node /sweeproute-node

FROM debian:bookworm-slim
ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates procps tini postgresql \
    && (apt-get install -y --no-install-recommends valkey-server || apt-get install -y --no-install-recommends redis-server) \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /sweeproute-node /usr/local/bin/sweeproute-node
COPY docker/entrypoint.sh /usr/local/bin/sweeproute-entrypoint.sh
RUN chmod +x /usr/local/bin/sweeproute-node /usr/local/bin/sweeproute-entrypoint.sh

ENV PORT=8080 \
    DATA_DIR=/data \
    DATABASE_URL=postgres://sweeproute:sweeproute@127.0.0.1:5432/sweeproute \
    VALKEY_URL=redis://127.0.0.1:6379

VOLUME ["/data"]
EXPOSE 8080
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/sweeproute-entrypoint.sh"]
