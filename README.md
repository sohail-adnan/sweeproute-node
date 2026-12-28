# sweeproute-node (Public / Proprietary Commercial EULA — Draft)

All-in-one self-hosted container for unified **Merchant + Operator** nodes (`Rust API + embedded SPA + PostgreSQL`).

## One-Click Launch
```bash
cp .env.example .env
# Edit .env:
#   - Set SETUP_TOKEN (openssl rand -hex 24)
#   - Set SESSION_SECRET (openssl rand -hex 32)
#   - Set at least one real deployed SweepFactory address (BASE_FACTORY, BSC_FACTORY, etc.)
#   - Set RPC URLs (BASE_RPC_URL, BSC_RPC_URL, etc.) for deposit watching & receipt checks.
#     Each may be a comma-separated list of up to four trusted endpoints for outage-only failover.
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
- **Invoice-Bound CREATE2 Salt:** core `derive_invoice_order_id(merchant_id, invoice_scope_id, order_id)` guarantees two invoice scopes never derive the same deposit address (stored tenant/project ids bind with the identical byte layout).
- **v1 Token Scope:** Base Mainnet (`8453`) / Base Sepolia (`84532`) USDC (`6` dec), BSC Mainnet (`56`) Binance-Peg USDT (`18` dec), BSC Testnet (`97`) env-pinned USDT.
- **Auth & Secret Hardening:** `SETUP_TOKEN` + 12-char passwords; fixed-window rate limiting (`429`); `HttpOnly; SameSite=Strict` session cookies (no `localStorage`); TOTP 2FA with replay protection and current-code requirement to disable/replace; TOTP and webhook secret values in the file secret provider (`SECRET_DIR`, `0600` files); the database stores only `secret://file/<name>` references plus SHA-256 fingerprints, and legacy sealed values are moved out and wiped at startup.
- **Reorg & Watcher Safety:** Block-height confirmations (`eth_blockNumber`), `removed: true` handling, reorg-absence helper, round-robin fair scheduling, unique `(chain_id, tx_hash, log_index)` ledger.
- **SSRF / DNS Rebinding Guard:** Blocks private/loopback/link-local/CGNAT/NAT64/6to4/Teredo/IPv4-compatible/IPv4-mapped/discard/metadata URLs, trailing-dot internal hostnames, and shorthand/hex/octal IPv4; resolves DNS once, pins connections via a bounded client cache, preserves TLS SNI, and disables redirects.
- **Breaking Change (Webhook HTTPS Default):** Plain `http://` webhook URLs are now refused by default. Existing operators using cleartext HTTP webhooks (local dev/testnet only) must set `ALLOW_INSECURE_HTTP_WEBHOOKS=true` or migrate endpoints to `https://`.
- **Container Hardening:** `tini` PID 1, random persisted `/data/.pg_password` & `/data/.session_secret` (`0600 root:root`), `scram-sha-256` Postgres auth, unprivileged `sweeproute` user via `setpriv`, `no-new-privileges:true`, loopback port bind, `HEALTHCHECK`, `docker/backup.sh`, `docker/restore.sh`.

## Shared Core Standard (C21)
- Money/security logic (fee math, salt/CREATE2/hash pin, SSRF policy, webhook signing, rate-limit policy, state vocabulary) exists exactly once in `sweeproute-core`; this node consumes the same pinned git rev as cloud (`bf3ae91dcc56a7e398f45e8f833721ed43a81538`). A rev bump is one reviewed change on both sides with golden vectors green in both CIs.
- One vocabulary in new code/docs: **merchant** (receives net), **invoice** (one payment obligation / deposit address), **operator** (optional fee collector). Stored tenant/project/payment names and wire strings are frozen; renaming them is deferred to a database migration and must not change bytes.
- Native-library matrix: core logic uses only `thiserror`/`subtle`/`sha2`/`hmac`/`tiny-keccak`/`hex` plus optional `serde`/`url`. Node-direct `hmac`/`sha2`/`subtle`/`hex`/`serde` remain only for session/sealing/JSON adapters, never money rules. WASM waiver: this node is a native container binary consuming core default features (`std` for the `url` validator, `serde`); core WASM-safety is proven in core CI.
- Duplication gate: CI (`ci_core_duplication_gate`, ratchet zero) fails if core functions/types/constants are redefined in node. Platform adapters (Axum/Postgres, DNS pinning, JSON envelope) may differ from cloud; adapters never contain money rules.

## Contents
- `src/` — Rust backend (`axum`, `sqlx` Postgres, Argon2id, RFC 6238 TOTP 2FA, encrypted secrets, rate limiter, CREATE2 salt parity, block watcher, `sweepMany()` batcher + relayer client + receipt verifier, HMAC webhook worker).
- `web/` — Embedded static SPA baked into the binary via `rust-embed` (zero Node.js runtime, zero inline scripts, zero `localStorage`).
- `migrations/` — PostgreSQL schema (`0001_init.sql`, `0002_stage4.sql`, `0003_audit_fixes.sql`, `0004_p0_1_exact_sweep_confirm.sql`, `0005_p0_2_idempotent_sweep.sql`, `0006_webhook_lease.sql`, `0007_secret_refs.sql`, `0008_refresh_token_families.sql`, `0009_totp_pending_secret_ref.sql`).
- `Dockerfile`, `docker-compose.yml`, `docker/entrypoint.sh`, `docker/backup.sh`, `docker/restore.sh`.
- `CONTRACTS.md`, `scripts/verify_contracts.py`, `scripts/smoke_test.py`, `deny.toml`, `THIRD_PARTY_NOTICES.md`.
- `docs/OPERATOR-TEST2-PROOF-CHECKLIST.md` — Operator test2 proof preparation checklist (preparation only, not proof).

## Verify Locally
```bash
# DB-backed clause tests (C9 reorg proof) need a scratch PostgreSQL;
# they fail closed without it. CI provides a Postgres service.
export SWEEPROUTE_TEST_DATABASE_URL=postgres://postgres@localhost:5432/sweeproute_test
cargo test --features encrypted-file-secrets
cargo deny check licenses
python3 scripts/verify_contracts.py
```

Note: Some security-related tests require the `encrypted-file-secrets` feature to be enabled.
To run all tests, including those that require this feature, use the `--features encrypted-file-secrets` flag.
