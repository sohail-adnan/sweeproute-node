# sweeproute-node (Public / Proprietary Commercial EULA — Draft)

All-in-one self-hosted container for unified **Merchant + Operator** nodes (`Rust API + embedded SPA + PostgreSQL + Redis/Valkey`).

## One-Click Launch
```bash
cp .env.example .env
# Edit .env:
#   - Set SETUP_TOKEN (openssl rand -hex 24)
#   - Set SESSION_SECRET (openssl rand -hex 32)
#   - Set at least one real deployed SweepFactory address (BASE_FACTORY, BSC_FACTORY, etc.)
#   - Set RPC URLs (BASE_RPC_URL, BSC_RPC_URL, etc.) for deposit watching & receipt checks
#   - Optionally set RELAYER_URL for automated gas-only sweepMany() submission
docker compose up -d --build
```

`docker-compose.yml` binds strictly to `127.0.0.1:8080`. Put a TLS-terminating reverse proxy such as **Caddy** in front of it (and set `COOKIE_SECURE=true`):
```caddyfile
pay.example.com {
  reverse_proxy 127.0.0.1:8080
}
```

## Security & Operational Model
- **Zero Custody / Zero Signing Keys Inside Node:** The node never stores hot-wallet private keys. Confirmed deposits are queued into unsigned `sweepMany()` batches with non-zero `min_net_amount` (`MAX_BATCH_SIZE = 50`), optionally auto-submitted to an external gas-only relayer (`RELAYER_URL`), and **cannot** be marked `confirmed` without a 32-byte `txHash` AND verified on-chain receipt (`eth_getTransactionReceipt` `status == 0x1`).
- **Project-Bound CREATE2 Salt:** `derive_project_order_id(tenant_id, project_id, order_id)` guarantees two projects never derive the same deposit address.
- **v1 Token Scope:** Base Mainnet (`8453`) / Base Sepolia (`84532`) USDC (`6` dec), BSC Mainnet (`56`) Binance-Peg USDT (`18` dec), BSC Testnet (`97`) env-pinned USDT.
- **Auth & Secret Hardening:** `SETUP_TOKEN` + 12-char passwords; fixed-window rate limiting (`429`); `HttpOnly; SameSite=Strict` session cookies (no `localStorage`); TOTP 2FA with replay protection and current-code requirement to disable/replace; TOTP and webhook secret values in the file secret provider (`SECRET_DIR`, `0600` files); the database stores only `secret://file/<name>` references plus SHA-256 fingerprints, and legacy sealed values are moved out and wiped at startup.
- **Reorg & Watcher Safety:** Block-height confirmations (`eth_blockNumber`), `removed: true` handling, reorg-absence helper, round-robin fair scheduling, unique `(chain_id, tx_hash, log_index)` ledger.
- **SSRF / DNS Rebinding Guard:** Blocks private/loopback/link-local/CGNAT/NAT64/6to4/Teredo/IPv4-compatible/IPv4-mapped/discard/metadata URLs, trailing-dot internal hostnames, and shorthand/hex/octal IPv4; resolves DNS once, pins connections via a bounded client cache, preserves TLS SNI, and disables redirects.
- **Breaking Change (Webhook HTTPS Default):** Plain `http://` webhook URLs are now refused by default. Existing operators using cleartext HTTP webhooks (local dev/testnet only) must set `ALLOW_INSECURE_HTTP_WEBHOOKS=true` or migrate endpoints to `https://`.
- **Container Hardening:** `tini` PID 1, random persisted `/data/.pg_password` & `/data/.session_secret` (`0600 root:root`), `scram-sha-256` Postgres auth, unprivileged `sweeproute` user via `setpriv`, `no-new-privileges:true`, loopback port bind, `HEALTHCHECK`, `docker/backup.sh`, `docker/restore.sh`.

## Contents
- `src/` — Rust backend (`axum`, `sqlx` Postgres, `redis`, Argon2id, RFC 6238 TOTP 2FA, encrypted secrets, rate limiter, CREATE2 salt parity, block watcher, `sweepMany()` batcher + relayer client + receipt verifier, HMAC webhook worker).
- `web/` — Embedded static SPA baked into the binary via `rust-embed` (zero Node.js runtime, zero inline scripts, zero `localStorage`).
- `migrations/` — PostgreSQL schema (`0001_init.sql`, `0002_stage4.sql`, `0003_audit_fixes.sql`, `0004_p0_1_exact_sweep_confirm.sql`, `0005_p0_2_idempotent_sweep.sql`, `0006_webhook_lease.sql`, `0007_secret_refs.sql`, `0008_refresh_token_families.sql`, `0009_totp_pending_secret_ref.sql`).
- `Dockerfile`, `docker-compose.yml`, `docker/entrypoint.sh`, `docker/backup.sh`, `docker/restore.sh`.
- `CONTRACTS.md`, `scripts/verify_contracts.py`, `scripts/smoke_test.py`, `deny.toml`, `THIRD_PARTY_NOTICES.md`.

## Verify Locally
```bash
cargo test
cargo deny check licenses
python3 scripts/verify_contracts.py
```
