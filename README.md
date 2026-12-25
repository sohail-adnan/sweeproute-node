# sweeproute-node (Proprietary Commercial EULA — Draft)

All-in-one self-hosted container for unified **Merchant + Operator** nodes (`Rust API + embedded SPA + PostgreSQL + Valkey/Redis`).

## One-Click Launch
```bash
cp .env.example .env
# Edit .env:
#   - Set SETUP_TOKEN (openssl rand -hex 24)
#   - Set SESSION_SECRET (openssl rand -hex 32)
#   - Set at least one real deployed SweepFactory address (BASE_FACTORY, BSC_FACTORY, etc.)
#   - Set RPC URLs (BASE_RPC_URL, BSC_RPC_URL, etc.) for on-chain deposit watching
docker compose up -d --build
```

`docker-compose.yml` binds strictly to `127.0.0.1:8080`. Put a TLS-terminating reverse proxy such as **Caddy** in front of it:
```caddyfile
pay.example.com {
  reverse_proxy 127.0.0.1:8080
}
```

## Security & Operational Model
- **Zero Custody / Zero Signing Keys:** The node never stores hot-wallet private keys. When confirmed deposits meet sweep thresholds, the sweeper worker queues an unsigned `sweepMany()` batch with ABI-encoded calldata (`MAX_BATCH_SIZE = 50`). Operators copy the calldata (or integrate an external Gas Station / relayer) to sign and broadcast on-chain, then record the lifecycle transition (`submitted` → `confirmed` or `failed_requeued`).
- **Fail-Closed Startup:** Refuses to start without PostgreSQL or at least one non-zero `SweepFactory` address (set `ALLOW_DEV_DEFAULTS=true` solely for isolated local smoke tests).
- **Bootstrap Protection:** `POST /api/auth/setup` requires the configured `SETUP_TOKEN` (constant-time check) and enforces a 12-character minimum password.
- **Database Auth & Privilege Drop:** First boot generates a random PostgreSQL password persisted in `/data/.pg_password` (`0600`), configures `scram-sha-256` authentication on loopback only, and runs `sweeproute-node` as the unprivileged `sweeproute` user via `setpriv`.
- **Browser Hardening:** Strict CSP (`script-src 'self'`), `X-Frame-Options: DENY`, `nosniff`, `no-referrer`, no wildcard CORS, and zero raw `innerHTML` interpolation of untrusted strings.
- **Reorg & Confirmation Safety:** Uses real block-height confirmations (`eth_blockNumber`) and a unique `(chain_id, tx_hash, log_index)` ledger handling `removed: true` logs.
- **SSRF Guard:** Rejects localhost, private RFC1918/link-local/metadata webhook targets and disables HTTP redirects on outbound deliveries.

## Backups & Restore
```bash
# Stream compressed backup to host
docker exec sweeproute-node /usr/local/bin/sweeproute-backup.sh - > backup.sql.gz

# Restore from host
docker exec -i sweeproute-node /usr/local/bin/sweeproute-restore.sh < backup.sql.gz
```

## Contents
- `src/` — Rust backend (`axum`, `sqlx` Postgres, `redis`/Valkey, Argon2id, RFC 6238 TOTP 2FA with replay prevention, full-terms CREATE2 salt parity, block watcher, unsigned `sweepMany()` batcher, HMAC webhook worker).
- `web/` — Embedded static SPA baked into the binary via `rust-embed` (zero Node.js runtime, zero inline scripts).
- `migrations/` — PostgreSQL schema (`0001_init.sql`, `0002_workers.sql`, `0003_audit_fixes.sql`).
- `Dockerfile`, `docker-compose.yml`, `docker/entrypoint.sh`, `docker/backup.sh`, `docker/restore.sh`.
- `deny.toml` & `THIRD_PARTY_NOTICES.md` — Permissive-only dependency license gate and container notices.

## Verify Locally
```bash
cargo test
cargo deny check licenses
```
