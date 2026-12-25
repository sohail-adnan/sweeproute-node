# sweeproute-node (Commercial EULA / ELv2)

All-in-one self-hosted container for unified **Merchant + Operator** nodes (`Rust API + embedded SPA + PostgreSQL + Valkey`).

## One-Click Launch
```bash
cp .env.example .env
# edit SESSION_SECRET with: openssl rand -hex 32
docker compose up -d --build
# Open http://localhost:8080
```

## Contents
- `src/` — Rust backend (`axum`, `sqlx` Postgres, `redis`/Valkey, Argon2id, RFC 6238 TOTP 2FA, CREATE2 & gross-up fee math, multi-cloud failover client).
- `web/` — Embedded static SPA baked into the binary via `rust-embed` (zero Node.js runtime, zero source maps).
- `migrations/0001_init.sql` — Unified Merchant + Operator PostgreSQL schema.
- `Dockerfile` & `docker/entrypoint.sh` — Single container managing PostgreSQL, Valkey, and `sweeproute-node` with graceful `SIGTERM` shutdown and persistent `/data` volume.
- `deny.toml` — Permissive-only third-party dependency license gate (`cargo deny check licenses`).

## Verify Locally
```bash
cargo test
cargo deny check licenses
```
