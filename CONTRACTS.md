# SweepRoute Node — Rattle Contract Specification

> **Governance rule:** Builders may **not** weaken or delete any clause below to make tests pass. Changes require explicit owner/architect approval and must be called out in the PR/commit message. Every clause maps 1:1 to a machine-checkable Rust test, `scripts/smoke_test.py` probe, or CI static check verified by `scripts/verify_contracts.py` on every push.

---

## C1. Zero Custody / Zero Signing Keys
- **Path:** `Cargo.toml`, `src/`, `Dockerfile`
- **Requires:**
  - `C1.R1`: Zero hot-wallet private key dependencies or signing keys reside in the node container → `ci_static_zero_signing_keys`
- **Ensures:**
  - `C1.E1`: Sweeper produces unsigned `sweepMany()` calldata matching `sweeproute-contracts` byte-for-byte → `golden_calldata_matches_solidity_byte_for_byte`
  - `C1.E2`: Operators control submission externally (`submitted` → `confirmed` | `failed_requeued`) without giving custody keys to the container → `probe_reorg_ledger_and_exact_once_sweep`
- **Forbidden Outcomes:**
  - The node can never sign arbitrary on-chain transactions or redirect deposits via a stored key → `ci_static_zero_signing_keys`

---

## C2. CREATE2 Full-Terms Salt, Token Allowlist & Non-Seizing Invoices
- **Path:** `src/create2.rs`, `src/api.rs` (`create_payment_inner`)
- **Requires:**
  - `C2.R1`: Only server-pinned v1 tokens (Base USDC `6` dec, BSC Binance-Peg USDT `18` dec, env-configured BSC Testnet USDT) are permitted → `golden_vector_matches_solidity_byte_for_byte`
  - `C2.R2`: Invoice creation rejects amounts where `total_fees >= gross_amount` (`sweepable == false`) → `small_deposit_is_never_seized`, `probe_api_key_invoice_and_non_seizing`
  - `C2.R3`: `feePayerMode` must be `merchant_absorbs` or `customer_pays` → `probe_ssrf_and_project_validation`
- **Ensures:**
  - `C2.E1`: `salt` and derived deposit address match `sweeproute-contracts` byte-for-byte (`INIT_CODE_HASH = 0xde355437c7d5e960673f06dfd1f11cddb3d1e384aae87d1fcdcdf08cad7c3d12`) → `golden_vector_matches_solidity_byte_for_byte`
  - `C2.E2`: `customer_pays` gross-up delivers the full requested merchant net amount → `customer_pays_gross_up_delivers_full_net_amount`
  - `C2.E3`: Reusing an existing `orderId` returns `409 Conflict` instead of silently overwriting the deposit row → `probe_duplicate_order_id_conflict`
- **Failure / Rollback:** Invalid token, tiny invoice, bad `feePayerMode`, or duplicate `orderId` returns `400`/`409` with zero row mutation.

---

## C3. Watcher Confirmations, Reorg Ledger & Exact-Once Sweep Lifecycle
- **Path:** `src/watcher.rs`, `src/sweeper.rs`, `src/db.rs`, `migrations/0003_audit_fixes.sql`
- **Requires:**
  - `C3.R1`: Watcher parses ERC-20 `Transfer` logs including the reorg `removed` flag → `parses_erc20_transfer_and_reorg_flag`
  - `C3.R2`: `sweepMany()` batches never exceed `MAX_BATCH_SIZE = 50` → `enforces_max_batch_size`
- **Ensures:**
  - `C3.E1`: Status transitions use real block-height confirmations (`pending` → `scanning` → `confirming` → `complete`) → `computes_status_transitions`
  - `C3.E2`: `deposit_events` enforces `UNIQUE(chain_id, tx_hash, log_index)` so duplicate log replays fail at the database level → `probe_reorg_ledger_and_exact_once_sweep`
  - `C3.E3`: A confirmed payment is locked into a single sweep batch (`queued` → `submitted` → `confirmed`) and cannot be double-queued; a failed batch can be requeued to unlock its payments → `probe_reorg_ledger_and_exact_once_sweep`
- **Forbidden Outcomes:**
  - A confirmed payment can never be swept twice by duplicate batch creation → `probe_reorg_ledger_and_exact_once_sweep`
  - A payment can never be permanently trapped in a failed batch → `probe_reorg_ledger_and_exact_once_sweep`

---

## C4. Authentication, RBAC, Tenant Isolation & TOTP Replay Protection
- **Path:** `src/auth.rs`, `src/api.rs`, `src/db.rs`
- **Requires:**
  - `C4.R1`: Initial root bootstrap requires constant-time `SETUP_TOKEN` and minimum 12-character password → `probe_setup_token_and_password_policy`
  - `C4.R2`: Protected routes (`/api/sweeps`, `/api/watcher/status`) require bearer auth; `/api/v1/invoices` requires valid `X-API-Key`; `viewer` role cannot create invoices (`403`) → `probe_auth_and_viewer_rbac`, `password_and_session_roundtrip`
  - `C4.R3`: Configuring TOTP 2FA requires current password verification → `probe_totp_password_check_and_replay_rejection`
- **Ensures:**
  - `C4.E1`: RFC 6238 SHA-1 TOTP code generation matches the standard test vector → `rfc6238_totp_sha1_vector`
  - `C4.E2`: Reusing a previously accepted 30-second TOTP step is rejected both in unit tests and on live login → `totp_replay_is_rejected`, `probe_totp_password_check_and_replay_rejection`
  - `C4.E3`: `GET /api/sweeps` and `POST /api/sweeps/{id}/*` enforce strict `tenant_id` scoping (cross-tenant access returns `404` / filtered list) → `probe_tenant_isolation_on_sweeps`

---

## C5. Outbound Webhook SSRF Guard & HMAC Signing
- **Path:** `src/webhooks.rs`
- **Requires:**
  - `C5.R1`: Webhook URLs pointing to `localhost`, `.local`, `.internal`, cloud metadata (`169.254.169.254`), loopback, RFC1918, or non-HTTP(S) schemes are blocked → `ssrf_guard_blocks_internal_and_metadata_urls`, `probe_ssrf_and_project_validation`
- **Ensures:**
  - `C5.E1`: Outbound deliveries carry deterministic HMAC-SHA256 timestamped signatures → `signature_header_is_deterministic_and_formatted`

---

## C6. Container Provisioning, Secrets & Fail-Closed Startup
- **Path:** `src/main.rs`, `Dockerfile`, `docker/entrypoint.sh`, `docker/backup.sh`
- **Requires:**
  - `C6.R1`: Startup refuses to boot without `DATABASE_URL` or at least one non-zero `SweepFactory` address (unless `ALLOW_DEV_DEFAULTS=true` for isolated smoke tests) → `probe_fail_closed_without_factory`
- **Ensures:**
  - `C6.E1`: `sweeproute-node` runs as unprivileged `sweeproute` user; PostgreSQL enforces `scram-sha-256` (zero `trust`); `.pg_password` and `.session_secret` are `0600 root:root` → `probe_non_root_scram_secret_perms`
  - `C6.E2`: Backup script streams valid compressed PostgreSQL dumps; `HEALTHCHECK` passes; `SIGTERM` stops all workers and Postgres cleanly → `probe_spa_xss_free_and_backup_sigterm`
  - `C6.E3`: All Rust dependencies pass permissive-only license check (`cargo deny check licenses`) → `ci_cargo_deny_licenses`

---

## C7. UI / Embedded SPA Short Contract
- **Path:** `web/index.html`, `web/app.js`, `src/api.rs`
- **Ensures:**
  - `C7.E1`: Zero `innerHTML`, `outerHTML`, `document.write`, or inline event handlers in `web/` → `ci_static_xss_scan`, `probe_spa_xss_free_and_backup_sigterm`
  - `C7.E2`: Responses carry strict CSP (`script-src 'self'`), `X-Frame-Options: DENY`, `nosniff`, `no-referrer`, and no wildcard CORS → `probe_security_headers_and_cors`

---

## External / Out-of-Scope Pre-Production Gates (Not Claimed Done)
- Live Base Sepolia / BSC Testnet `SweepFactory.sol` deployment & on-chain E2E balance verification.
- External Gas Station / relayer service (kept outside `sweeproute-node` to preserve zero signing keys inside the container).
- Legal counsel review of `LICENSE` (Proprietary Commercial EULA draft) before public distribution.
- Follow-on hardening/UX: rate limiting, image digest pinning, `httpOnly` cookie session option, secrets encryption at rest, checkout QR/wallet button/formatted decimals, and refunds/payouts.
