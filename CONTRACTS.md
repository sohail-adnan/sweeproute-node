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
- **Path:** `sweeproute-core` (pinned git rev, C21), `src/api.rs` (`create_payment_inner`)
- **Requires:**
  - `C2.R1`: Only server-pinned v1 tokens (Base USDC `6` dec, BSC Binance-Peg USDT `18` dec, env-configured BSC Testnet USDT) are permitted → `golden_vector_matches_solidity_byte_for_byte`
  - `C2.R2`: Invoice creation rejects amounts where `total_fees >= gross_amount` (`sweepable == false`) → `small_deposit_is_never_seized`, `probe_api_key_invoice_and_non_seizing`
  - `C2.R3`: `feePayerMode` must be `merchant_absorbs` or `customer_pays` → `probe_ssrf_and_project_validation`
- **Ensures:**
  - `C2.E1`: `salt` and derived deposit address match `sweeproute-contracts` byte-for-byte (`INIT_CODE_HASH` is the single core `VERIFIED_INIT_CODE_HASH` constant, C21.E5; no literal copy in node) → `golden_vector_matches_solidity_byte_for_byte`
  - `C2.E2`: `customer_pays` gross-up delivers the full requested merchant net amount → `customer_pays_gross_up_delivers_full_net_amount`
  - `C2.E3`: Reusing an existing `orderId` returns `409 Conflict` instead of silently overwriting the deposit row → `probe_duplicate_order_id_conflict`
- **Failure / Rollback:** Invalid token, tiny invoice, bad `feePayerMode`, or duplicate `orderId` returns `400`/`409` with zero row mutation. → `probe_c2_failure_rollback_no_row_mutation`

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
  - `C4.E2`: Reusing a previously accepted 30-second TOTP step is rejected both in unit tests and on live login; the step claim is atomic in the database so concurrent presentation of the same code succeeds exactly once → `totp_replay_is_rejected`, `probe_totp_password_check_and_replay_rejection`
  - `C4.E3`: `GET /api/sweeps` and `POST /api/sweeps/{id}/*` enforce strict `tenant_id` scoping (cross-tenant access returns `404` / filtered list) → `probe_tenant_isolation_on_sweeps`

---

## C5. Outbound Webhook SSRF Guard & HMAC Signing
- **Path:** `src/webhooks.rs`, `src/db.rs`, `src/api.rs`, `migrations/0006_webhook_lease.sql`
- **Requires:**
  - `C5.R1`: Webhook URLs pointing to `localhost`, `.local`, `.internal`, cloud metadata (`169.254.169.254`), loopback, RFC1918, or non-HTTP(S) schemes are blocked → `ssrf_guard_blocks_internal_and_metadata_urls`, `probe_ssrf_and_project_validation`
- **Ensures:**
  - `C5.E1`: Outbound deliveries carry deterministic HMAC-SHA256 timestamped signatures → `signature_header_is_deterministic_and_formatted`
  - `C5.E2`: A project admin can set or clear the webhook URL and set or rotate the webhook secret via the API after project creation, tenant-scoped and SSRF-validated, with the secret value in the file provider and only a `secret://` reference in the database (C13), and a rotated secret returned only once → `probe_webhook_config_lease_retry_dead_letter`
  - `C5.E3`: Every delivery attempt of one logical event carries the same stable event id in the `X-SweepRoute-Event-Id` header and the signed payload, and signature verification rejects a tampered body and a stale timestamp, the signed body event always equals the header event type, and payment payloads carry tokenAddress/tokenDecimals so the merchant plugin checks exact amount, coin and network → `test_webhook_signature_verify_rejects_tamper_and_stale`, `test_webhook_envelope_event_id_is_stable`, `test_webhook_envelope_event_matches_header_event_type`, `sr_pay_05_payment_webhook_payload_carries_coin_and_network`
  - `C5.E4`: Claiming a due delivery takes a lease (token plus expiry); a delivery under an unexpired lease is not claimed again, and only the current lease holder can record a result, so a stale worker cannot overwrite a delivered or dead-lettered row → `test_webhook_lease_sql_guards_stale_worker`, `probe_webhook_config_lease_retry_dead_letter`
  - `C5.E5`: A non-2xx or network failure retries the same event id with backoff and attempts are incremented atomically in the database (never from a stale caller count); after the maximum attempts, or on a permanent failure, the delivery dead-letters as visible `failed` with `deadLetteredAt` and does not block other deliveries → `test_webhook_outcome_dead_letters_after_max_attempts`, `test_transient_dns_failures_are_retried_but_ssrf_blocks_are_terminal`, `probe_webhook_config_lease_retry_dead_letter`
  - `C5.E6`: Manual retry is accepted only for a dead-lettered (`failed`) delivery and resets its attempts and lease; retrying a `delivered` or still-`pending` delivery is rejected, never resurrecting or duplicating it → `probe_webhook_config_lease_retry_dead_letter`
  - `C5.E7`: Sweep lifecycle events (`sweep.submitted`, `sweep.confirmed`, `sweep.failed`) enqueue exactly one deduped webhook delivery per project per batch transition, in the same transaction as the transition → `probe_webhook_config_lease_retry_dead_letter`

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
- Follow-on hardening/UX: image digest pinning, secrets encryption at rest, and refunds/payouts. (Rate limiting, `httpOnly` cookie sessions and server-rendered checkout QR are implemented and clause-proven under C10, C10.E3 and C17, so they are no longer listed here.)


---

## Owner Amendment 2026-12-25 (Sohail, via Muse re-audit) — binding

This amendment is owner-approved contract text. It supersedes any earlier clause or
"External Gate" that conflicts with it. Rules:

1. **No weakening by omission.** A known blocker without a clause is a contract
   defect. Every blocker below is now a clause. Moving a clause to External
   Gates, deleting it, or rewording it to match current defective behaviour
   requires explicit owner approval in the commit message.
2. **OPEN clauses block Done.** Each clause below is marked `[OPEN]` until its
   named test/probe exists, asserts the clause (not merely exists by name),
   and passes in CI at the exact commit. Issue #1 cannot close while any
   `[OPEN]` clause remains in this file.
3. **Verifier honesty.** `scripts/verify_contracts.py` must count only real
   tests (`#[test]` in Rust, `function test` in Solidity, named CI steps that
   execute a probe), must fail on an `[OPEN]` clause whose test is missing,
   and must number/map Failure/Rollback lines like every other clause.
   Name-existence alone is not proof.
4. **Contract before code.** For each clause: write/keep the clause first,
   then the failing test, then the fix. Do not edit the clause to fit the fix.

### Supersession
Clause `C1.E2` (manual operator-controlled submission/confirmation as
specified behaviour) is **superseded** by C8 below. Manual unverified
confirmation is a defect, not the design.

### C8. Sweep submission is automated and chain-verified
- **Ensures:** `C8.E1`: a confirmed payment is claimed once and submitted once on-chain by a
  gas-only relayer (cannot redirect funds) with batch `idempotency_key` + optional Bearer `RELAYER_AUTH_TOKEN`, and auto-confirmed by receipt poller
  → `test_sweep_submitted_by_relayer`, `test_p0_2_idempotent_relayer_and_submission_unknown`; live Base Sepolia proof 2026-12-26 in `docs/C8-C9-PROOF-EVIDENCE.md` (real deposit, auto-queued batch, relayer-submitted sweep tx `0x146ab87159ea0a085d002eab864d19f6539e38a12808f608457f7d405b0869b8`, receipt-verified auto-confirm, `BatchSweepCompleted` counts [1,1,0,0,0], exact split legs, no manual trigger/submit/confirm calls)
- **Ensures:** `C8.E2`: `confirmed` requires the batch's exact stored `submitted` tx hash (never `queued`→`confirmed` or reused across batches), verified on-chain with matching `chainId`, pinned `factory` target, exact `sweepMany` calldata, `BatchSweepCompleted` log from that factory whose counts prove every batch item swept (`sweptCount == totalItems == batch item count`, zero empty/skipped/failed — the factory emits this event even when items fail), tx/receipt hash fields equal to the stored hash, `status == 0x1`, and `>= required_confirmations`; confirm-without-tx and UI `{}` payloads are impossible
  → `test_confirm_without_tx_rejected`, `test_p0_1_confirm_verifies_exact_submitted_tx`
- **Ensures:** `C8.E3`: relayer liveness is alerted, not silent: when `RELAYER_ADDRESS` is set, the sweeper checks that gas-only wallet balance on every configured chain each tick through the outage-only failover RPC client and logs an `ALERT` when the balance is below `RELAYER_MIN_GAS_WEI` (default 1000000000000000 wei) or cannot be read; the manual sweep trigger (`POST /api/sweeps/trigger`, manual bypass in `should_trigger_sweep`) stays available when the relayer stalls, and no alert path can move funds
  → `c8_relayer_gas_alert_threshold`, `test_sweep_submitted_by_relayer`
- **Ensures:** `C8.E4`: a stuck `submitted`/`submission_unknown` batch older than `SWEEP_RECONCILE_AFTER_SECS` (default `SWEEP_STUCK_ALERT_SECS`, `SWEEP_RECONCILE=0` disables) is reconciled by on-chain proof only, never by hand: requeued (payments unlocked) only when the recorded tx is unknown on chain or none was recorded AND every deposit still holds at least its gross amount; confirmed as externally swept (payments `swept_at` set, `external_tx_hash` recorded apart from the unique `tx_hash`, exactly one deduped `sweep.confirmed` webhook) only when every deposit balance is zero AND a factory `Swept(forwarder, ...)` log binds factory, deposit, token and gross for each item within `SWEEP_RECONCILE_LOOKBACK_BLOCKS` at confirmation depth; pending tx, partial balance, zero without event, or unreadable RPC keeps payments locked
  → `c8_reconcile_requeues_only_unlanded_tx_and_full_deposits`, `c8_reconcile_confirms_external_sweep_only_with_zero_and_swept_event`, `c8_swept_event_log_parse_binds_factory_deposit_token_and_gross`, `c8_db_backed_reconcile_transitions_are_once_only`
- **Invariants:** `C8.I1`: a payment is swept exactly once; requeue after
  broadcast cannot corrupt accounting → `probe_reorg_ledger_and_exact_once_sweep`, `test_p0_2_idempotent_relayer_and_submission_unknown`, `sweep_claim_and_audit_are_transaction_safe`
- **Forbidden:** batch marked confirmed/swept with zero on-chain activity
  → `test_confirm_without_tx_rejected`
- **Failure/Rollback:** `C8.F1`: definite 4xx rejection on the first recorded attempt (429/408/409 and any rejection after a prior attempt are ambiguous, never unlocking) or verified on-chain revert (`status == 0x0`) returns payments to a
  retryable state with evidence; ambiguous relayer timeout/drop/5xx moves batch to `submission_unknown` (never back to payable queue) and alerts; manual requeue after broadcast is blocked → `probe_reorg_ledger_and_exact_once_sweep`, `test_p0_2_idempotent_relayer_and_submission_unknown`

### C9. Deposit address binds project; reorg safety
- **Invariants:** `C9.I1`: salt binds project/tenant; two projects can never
  derive the same deposit address → `test_salt_binds_project`, `probe_cross_project_same_order_distinct_deposit`
- **Ensures:** `C9.E1`: a deposit (including `complete` unswept payments) removed by chain reorganisation is
  reconciled on rescan, cannot stay `complete` forever, emits a downgrade webhook, and DB/chunk errors never advance `last_processed_block`
  → `test_reorg_absence_reconciles`, `test_p0_4_watcher_catchup_pagination_and_isolation`, `deposit_event_replays_are_canonical_and_identity_preserving`, `confirmation_reconciliation_locks_rows_before_transitioning`, `complete_payment_reorg_is_recorded_as_a_downgrade`, `c9_db_backed_reorg_downgrades_complete_payment_and_never_advances_cursor_on_error` (real PostgreSQL via CI service + `SWEEPROUTE_TEST_DATABASE_URL`, fails closed when unset: complete unswept payment downgraded on rescan absence with `reorged=true` downgrade webhook enqueued, cursor frozen on chunk/RPC error and on DB-layer conflicting-event error)
- **Forbidden:** cross-project credit misattribution → `test_salt_binds_project`, `probe_cross_project_same_order_distinct_deposit`

### C10. Auth hardening
- **Ensures:** `C10.E1`: login and TOTP endpoints allow at most five attempts
  per normalized account/user per 60 seconds; rate limiting on setup and
  API-key routes remains in effect → `test_auth_rate_limit_enforced`,
  `c10_sensitive_auth_rate_limit_is_five_attempts_per_identity_per_minute`,
  `c10_auth_route_rate_limits_are_enforced_over_http`,
  `probe_login_rate_limit`
- **Forbidden:** `C10.E2`: TOTP cannot be disabled/reset without the current
  code; replacing enabled TOTP stages a pending secret (value only in the
  file provider, database holds only `secret://` reference + fingerprint +
  10-minute expiry, C13) and the old secret stays valid until the new code
  verifies and promotion atomically swaps the reference and claims the step;
  expired/wrong pending codes never replace the active secret
  → `test_totp_disable_requires_current_code`,
  `c10_totp_secret_cleanup_removes_pending_secret_from_provider`,
  `probe_totp_password_check_and_replay_rejection`
- **Ensures:** `C10.E3`: session token is httpOnly cookie or equivalent, not
  `localStorage` → `ci_session_storage_probe`, `cookie_headers_are_httponly_strict_and_scoped`, `auth_response_keeps_refresh_token_cookie_only`, `extract_cookie_finds_named_nonempty_value`, `presented_refresh_token_prefers_body_then_cookie`

### C11. Webhook and watcher safety
- **Forbidden:** `C11.E1`: webhook URL resolving (including DNS rebinding)
  to private/loopback/link-local/CGNAT/IPv4-mapped/IPv4-compatible/NAT64/6to4/Teredo/discard/multicast/doc/benchmark/metadata
  addresses (incl. `::ffff:127.0.0.1`, `::127.0.0.1`, `64:ff9b::7f00:1`,
  `64:ff9b:1::1`, `2002:7f00:0001::1`, `2001:0000::1`, `100::1`, `fe80::1`,
  `100.64.0.1`), trailing-dot internal names (`localhost.`), or
  shorthand/hex/octal IPv4 (`127.1`, `0177.0.0.1`, `0x7f000001`, `2130706433`)
  is refused at dispatch; public IPv6-literal HTTPS URLs MUST be accepted;
  dispatch MUST pin connections to the validated IP(s) via bounded cached
  pinned HTTP clients preserving TLS SNI with redirects disabled; HTTPS is
  required by default (breaking change: `http://` only behind explicit
  `ALLOW_INSECURE_HTTP_WEBHOOKS=true`)
  → `test_webhook_dns_rebinding_refused`, `test_p0_7_ip_pinning_and_special_ranges`
- **Ensures:** `C11.E2`: watcher paginates all active/unswept addresses with no 1000-address truncation, catches up outages >200 blocks via bounded spans from persisted cursor/lookback, isolates failing chunks/chains without blocking healthy ones, and cannot starve due payments behind not-due ones
  → `test_watcher_no_starvation`, `test_p0_4_watcher_catchup_pagination_and_isolation`, `sweep_claim_and_audit_are_transaction_safe`
- **Ensures:** `C11.E6`: watcher resume is streamed, never scan-then-reconcile: inside one bounded span each 100-address chunk is fetched, applied and absence-reconciled before the next chunk is fetched, and confirmation reconciliation runs after every span, so a paid invoice in an early chunk is never trapped behind a full 10,000-address scan; a chunk failure still stops the cursor advancing past that span
  → `c11_large_backlog_resume_is_chunk_bounded`, `test_p0_4_watcher_catchup_pagination_and_isolation`
- **Ensures:** `C11.E3`: sweep calldata sets `min_net_amount > 0`
  → `test_min_net_amount_positive`
- **Ensures:** `C11.E4`: spec/docs claim only what exists (Alloy support was
  implemented and its EVM path is now consumed from shared core; no s6-overlay,
  Gas Station, or extra-token claims) → `ci_docs_match_code_probe`
- **Ensures:** `C11.E5`: startup integrity seal fails closed on stale/wrong
  `INIT_CODE_HASH` (with plain-English upgrade error) and golden CREATE2
  prediction vector mismatch; per-chain RPC preflight verifies `eth_chainId`,
  non-empty factory bytecode, AND factory identity getters (`INIT_CODE_HASH()`,
  `pinnedToken()`, `pinnedDecimals()`) — rejecting arbitrary non-factory
  bytecode; transient RPC failures degrade only that chain (`verified: false`,
  never panics); dev mode (`ALLOW_DEV_DEFAULTS=true`) NEVER reports
  `verified: true`; unproven chains refuse invoice creation (503, zero row
  mutation) unless explicitly overridden in dev mode → `test_p0_6_startup_integrity_seal`,
  `unproven_invoice_chain_returns_503_before_database_access`

### C16. Rust baseline is machine-enforced, not advisory
- **Ensures:** `C16.E1`: rustfmt, clippy pedantic-selected with warnings denied, cargo-deny (licences/advisories/bans/sources), cargo-audit, locked dependencies and pinned toolchain/MSRV run in CI on every PR → `ci_rust_quality_gate`, `ci_rustfmt`, `ci_clippy_pedantic`, `ci_cargo_audit`, `ci_coverage_gate`
- **Forbidden:** `C16.E2`: new production `unsafe`, `unwrap`, `expect`, `panic!`, `todo!`, oversized modules or duplicated blocks beyond the frozen ratchet baseline → `ci_rust_quality_gate`
- **Invariants:** `C16.I1`: quality baseline counts and file-line caps only ratchet down; raising them requires explicit owner approval in the commit message → `ci_rust_quality_gate`
- **Ensures:** `C16.E3`: quality baseline counts/caps are diffed against the PR base in CI and any raise fails the gate; a PR cannot raise its own caps → `ci_rust_quality_gate`
- **Failure/Rollback:** `C16.F1`: a quality-gate failure blocks merge; fix code or split modules, never weaken the gate to fit the change → `ci_rust_quality_gate`

<!-- Clause numbering: C14 refresh, C15 health, C16 quality gates (#114, reserved), C17 checkout QR (this, renumbered from C18 absorbing #121), C18 escrow claim (#123), C19 totp-rs, C20 subtle/secrecy. -->

### C17. Server-rendered checkout QR (`qrcode` crate)
- **Ensures:** `C17.E1`: `GET /api/checkout/{id}/qr.svg` renders checkout QR
  codes server-side via the native `qrcode` Rust crate (hand-rolled
  `web/qr.js` deleted), defaulting to EIP-681 Pay URI encoding exact
  `tokenAddress`, `chainId`, `depositAddress`, and **remaining** amount
  (`max(0, expected - received)`); Address-Only is secondary with explicit
  warning; closed/expired/zero-remaining invoices return `409 Conflict`; client shows remaining amount, wallet-pay sends remaining only, and wallet/copy/QR controls disable on closed/expired and at countdown zero (folded from #121, superseded);
  CSP remains strict (`default-src 'self'; img-src 'self' data:`); test
  independently decodes rendered SVG matrices via `rqrr` back to the exact
  URI byte-for-byte → `test_qrcode_svg_decodes_exact_eip681_and_rejects_closed`, `probe_checkout_qr_http_and_csp`
- **Forbidden:** hand-rolled QR encoder retained, wrong amount/chain/token
  encoded, or closed/expired invoice serving a payable QR
  → `test_qrcode_svg_decodes_exact_eip681_and_rejects_closed`

### C18. Escrow claim button (issue #122, owner-approved 2026-12-26)
- **Ensures:** `C18.E1`: dashboard shows `pendingEscrow[beneficiary]` per
  configured chain/factory for tenant beneficiary wallets (project
  recipients + operator collector), read via node-configured RPC `eth_call`
  or shown as unavailable when no RPC is configured, never invented
  → `probe_escrow_claim_dashboard_and_calldata`, `ci_escrow_claim_probe`, `test_escrow_calldata_exact_vectors`, `test_decode_uint256_decimal_exact`
- **Ensures:** `C18.E2`: claim is signed only by the OLD beneficiary wallet
  via EIP-1193 `claimEscrow(to)`; destination defaults to the dashboard
  wallet and is editable; UI warns changing the dashboard wallet alone does
  NOT move escrow and a new wallet receives only if the old wallet claims
  to it; node holds no keys and never signs, user pays gas
  → `probe_escrow_claim_dashboard_and_calldata`, `ci_escrow_claim_probe`
- **Ensures:** `C18.E3`: zero escrow disables the button; wrong chain and
  connected-wallet != beneficiary block the claim; pending/confirmed/failed
  states are shown and the escrow balance refreshes after confirmation
  → `ci_escrow_claim_probe`
- **Forbidden:** `C18.E4`: unsafe DOM sinks in the escrow module; claim
  calldata for any function other than `claimEscrow(address)` to the
  configured factory → `ci_escrow_claim_probe`, `ci_static_xss_scan`
- **Failure/Rollback:** `C18.F1`: a claim to a still-blacklisted destination
  fails (simulation or reverted receipt) and funds stay in escrow,
  claimable again to a clean address; no state is marked claimed on failure
  → `ci_escrow_claim_probe`

### C19. Native `totp-rs` 2FA (`sha1` / hand-rolled TOTP removed)
- **Ensures:** `C19.E1`: RFC 6238 TOTP generation, verification, Base32 secret
  encoding, and `otpauth://` enrollment URIs use the native `totp-rs` crate
  (`sha1` direct dep, `totp_code_at`, and `encode_base32_nopad` deleted);
  DB replay-step prevention (`last_totp_step`) is preserved; RFC 6238 SHA-1
  vectors and `otpauth://` round-trip pass
  → `rfc6238_totp_sha1_vector`, `totp_replay_is_rejected`, `test_totp_rs_enrollment_and_rfc_vectors`
- **Forbidden:** hand-rolled TOTP/HMAC-SHA1/Base32 retained in `src/`
  → `rfc6238_totp_sha1_vector`

### C20. Native `subtle`, `secrecy`, and `zeroize` secret handling
- **Ensures:** `C20.E1`: all secret/HMAC/token comparisons use
  `subtle::ConstantTimeEq` (hand-rolled `constant_time_eq` deleted);
  derived sealing subkeys and keystream blocks (seal and open) use `zeroize::Zeroizing`;
  `open_secret()` returns `secrecy::SecretString` (adopted at call sites, no plaintext `String` copy) whose `Debug`
  never leaks plaintext; production token auth and the core webhook HMAC path
  have HTTP behavior probes and signer/verifier call-site assertions
  → `test_subtle_constant_time_and_zeroize_redaction`,
  `c20_session_signature_is_checked_on_the_http_auth_path`,
  `c20_webhook_hmac_verification_behaves_over_http`
- **Forbidden:** hand-rolled `constant_time_eq` retained or plaintext secret
  present in `Debug` output → `test_subtle_constant_time_and_zeroize_redaction`

## Factory Amendment 2026-12-25 (Sohail) — binding on Muse and Antigravity

- This file and every user story in this repository are contractually
  binding on both builders, Muse and Antigravity. Neither may weaken a
  clause, a checker, or a gate to make work pass, including by omission.
- Factory lanes: synchronous line (`lane:sync`) carries ready work in merge
  order; asynchronous line (`lane:async`) carries blockers and never stops
  the synchronous line; a synchronous blocker that cannot be fixed moves to
  dead letter (`lane:dead-letter`); a remediation agent
  (`lane:remediation`, including Antigravity via
  `antigravity-remediation`) repairs it; if remediation cannot fix it, the
  code is discarded, feedback is recorded on the issue, and the user story
  is rebuilt fresh.
- Every story: contract clause first, failing production-path test second,
  fix third, one pull request per issue, independent re-audit before merge,
  testnet only, no open-marker removal without proof at the exact head.
- Gates are machine-enforced in CI (formatting, Clippy, cargo deny/audit,
  quality ratchet, contract checker). A red gate blocks Done; claimed fixed
  is not fixed.

### C12. Shared core EVM replaces hand-rolled CREATE2/EIP-55/ABI (supersedes the Alloy crate, C21.E5)
- **Path:** `sweeproute-core` (pinned git rev), `src/sweeper.rs`, `src/api.rs`, `tests/alloy_golden.rs`
- **Ensures:**
  - `C12.E1`: CREATE2 salt from `sweeproute-core` matches the pre-migration golden vector byte-for-byte and the deposit address matches the contracts golden vector under the final core hash pin (C21.E5) → `alloy_create2_golden_vector_identical`
  - `C12.E2`: `sweepMany()` calldata from `sweeproute-core` matches the pre-migration golden calldata byte-for-byte, selector included; encoding is pure and the core dispatch guard refuses any item with `min_net_amount == 0` (C11.E3) → `alloy_sweep_many_calldata_golden_identical`
  - `C12.E3`: mixed-case addresses with a bad EIP-55 checksum and malformed addresses/bytes32 are rejected; valid checksummed, all-lower and all-upper addresses parse → `alloy_address_checksum_validation`
  - `C12.E4`: no hand-rolled keccak/CREATE2/EIP-55/ABI word-packing and no `sweeproute-evm`/Alloy dependency remains in node; that logic exists exactly once in `sweeproute-core` at the pinned rev (C21) → `ci_no_hand_rolled_evm`

### C13. No credential values in the database; secret references only
- **Path:** `src/secrets.rs`, `src/secrets/tests.rs`, `src/api/account.rs`, `src/api/webhook_config.rs`, `src/webhooks.rs`, `src/db.rs`, `src/db/webhook_secrets.rs`, `migrations/0007_secret_refs.sql`, `migrations/0010_drop_legacy_secret_columns.sql`, `tests/secret_inventory_gate.rs`, `docs/SECRET-MANAGER.md`
- **Ensures:**
  - `C13.E1`: TOTP and webhook secrets are written only to the encrypted file secret provider (XChaCha20-Poly1305, owner-only `0600` ciphertext files in a `0700` directory, name bound as associated data, values held as `secrecy::SecretString`, master key from `SECRET_MASTER_KEY_FILE`/`SECRET_MASTER_KEY` and startup fails closed without one); the database stores only a `secret://file/<name>` reference plus a SHA-256 fingerprint, never the value or a sealed copy → `secret_ref_file_provider_roundtrip_owner_only`, `db_stores_secret_ref_and_fingerprint_only`, `webhook_secret_rotation_is_tenant_scoped_and_returns_old_reference`
  - `C13.E2`: startup migration moves legacy sealed TOTP/webhook values from the database into the provider, verifies read-back by fingerprint, then wipes the database copies; legacy columns are dropped in a follow-up contract migration after one release on references, and that follow-up is now migration 0010, which fails closed and destroys nothing if unmigrated values remain so the operator runs the previous release first; legacy plaintext provider files are re-encrypted in place at startup and a canary proves the provider end to end → `legacy_sealed_secret_migrates_to_provider_and_wipes`, `secret_inventory_no_legacy_value_columns_in_code`, `plaintext_files_migrate_to_encrypted_and_value_rotation`, `master_key_rotation_and_canary_proof`
  - `C13.E3`: a missing or unreadable secret fails closed, and the error names the reference only, never a secret value → `missing_secret_fails_closed_naming_ref_not_value`, `invalid_secret_reference_error_does_not_echo_input`, `encrypted_provider_wrong_master_tamper_and_swap_fail_closed`
  - `C13.E4`: secret references reject path traversal and any name outside `[A-Za-z0-9._-]` → `secret_ref_rejects_traversal`
  - `C13.E6`: every secret-bearing environment variable is inventoried and classified, and database/session/setup/relayer/RPC/operator-key configuration resolves through `secret://` references (`<VAR>_REF` or a reference value; plain values are a tracked one-time import path only); the one-time setup token is burned from the provider after first setup → `secret_inventory_every_secret_env_is_classified`, `secret_inventory_provider_is_encrypted_with_rotation`, `config_secret_reference_resolution`
  - `C13.E7`: stored secrets carry authenticated created/expiry metadata inside the ciphertext; reading an expired secret fails closed, startup warns by name only about values older than `SECRET_ROTATION_MAX_AGE_DAYS` (unknown-age legacy entries count as due), and one corrupt/tampered/symlinked entry is isolated by name in migration, master-key rotation, rotation-due reporting and backup without blocking readable secrets or printing values → `secret_expiry_metadata_enforced_and_rotation_due`, `bad_secret_isolated_in_rotate_migrate_and_backup`
  - `C13.E8`: the secret directory is a real `0700` directory and secret/master-key/passphrase files are regular owner-only files opened without following symlinks (world-readable or symlinked files and directories are refused, writes are atomic temp+rename); the encrypted backup archive seals the master key plus entry ciphertexts under an operator passphrase (Argon2id + XChaCha20-Poly1305, `0600`, never overwritten, no plain value or plain master key) and restore re-encrypts under the current master preserving metadata, while database backups never contain values or the master key → `secret_permissions_and_symlink_attacks_fail_closed`, `encrypted_backup_roundtrip_includes_master_never_plain`
  - `C13.E9`: the provider is the `encrypted-file-secrets` Cargo feature (on by default, crypto dependency removed when off) and `SECRET_PROVIDER` may only name the compiled-in `encrypted-file` provider, so runtime configuration can never enable an absent/plaintext provider; the secret inventory stays in sync across code, `.env.example`, the operator guide, container scripts and tools, and no tool names a dropped legacy value column → `provider_flag_runtime_cannot_enable_absent_or_plaintext`, `secret_inventory_syncs_env_docs_scripts_and_provider_flag`
- **Ensures:** `C13.E5`: the repository is public and no secret value exists in code, git history, env examples, prompts or logs; secrets live only in the GitHub native vault (Actions/Dependabot/environment secrets) or the platform secret store (Cloudflare secrets), env examples carry placeholders only, and a pinned checksum-verified gitleaks gate with redacted output scans full HEAD history in CI (classified false positives only via the documented `.gitleaks.toml` allowlist (C22)); any secret that ever touched code or logs is rotated
  → `ci_secret_scan_gitleaks`, `ci_env_example_placeholders`


### C14. Refresh-token rotation with replay revocation (issue #30)
- **Ensures:** `C14.E1`: login/setup issue a short-lived access token plus an
  opaque, single-use refresh token; only the refresh token's SHA-256 hash is
  stored, the refresh token itself is delivered only in the HttpOnly cookie (never in a JSON body), and normal rotation returns a new access+refresh pair in the same
  session family → `probe_refresh_rotation_replay_revokes_family`
- **Ensures:** `C14.E2`: presenting an already-rotated refresh token is replay:
  the whole session family is revoked (current refresh token and every access
  token issued for that family stop working) and an
  `auth.refresh_replay_revoked` audit row is written
  → `probe_refresh_rotation_replay_revokes_family`, `test_refresh_replay_family_claim_required`
- **Failure/Rollback:** `C14.F1`: an unknown refresh token returns `401` and
  revokes nothing; logout revokes the caller's session family
  → `probe_refresh_rotation_replay_revokes_family`


### C15. Health disclosure
- **Ensures:** `C15.E1`: unauthenticated `GET /health` returns exactly
  `{"status":"ok"}` when healthy (minimal `{"status":"unavailable"}` with
  `503` when not) — no service, version, worker, database, cache, custody,
  chain, or internal-URL detail
  → `test_health_unauthenticated_body_is_minimal`, `probe_health_minimal_unauthenticated`
- **Ensures:** `C15.E2`: component detail is returned only with a valid
  session; supplied-but-invalid credentials are rejected `401` rather than
  downgraded, and internal cloud endpoint URLs (`GET /api/cloud/status`)
  require authentication
  → `test_health_detail_requires_valid_session`, `probe_health_minimal_unauthenticated`
- **Forbidden:** public health/status responses disclosing internal
  topology (component names, chain ids, endpoint URLs)
  → `probe_health_minimal_unauthenticated`

### C21. Shared core consumption (`C-CORE-*`)
- **Path:** `Cargo.toml`, `src/auth.rs`, `src/api.rs`, `src/main.rs`, `src/webhooks.rs`, `src/db.rs`, `src/sweeper.rs`, `src/integrity.rs`, `src/escrow.rs`, `src/watcher.rs`, `tests/alloy_golden.rs`
- **Ensures:** `C21.E1` (`C-CORE-RATE`, core `CORE-8`): the fixed-window per-key `RateLimiter` (caller-supplied clock, stale-bucket eviction at most once per window, new keys refused fail-closed at 10,000 tracked keys while existing keys still count) is consumed from `sweeproute-core` pinned at git rev `a76a76957439df2d693f5c216ccf2b53a6d6baf5` (previously `bf3ae91dcc56a7e398f45e8f833721ed43a81538`, before that `d16c732435c3d237abff9c838d54ad27505642f1`, before that `93b3fd824fae051dcf7ff8d5a2d660b9bf984011`, before that `dd1706a9197ff4fc12a17537076bd577720315e2`, before that `53dabb4bf34e63d4b0dbe0be48e70ced2e2d06ec`, `ed8ff9cf2060b2e491ac1adf41b412d7008647bf`, `4bd2e5e58d844e5e774d5f4e640a256bab314b49`, `cc2d87caf95ee239d817da146a20d73dc539a291`); the node-local copy in `src/auth.rs` is deleted (core issue #2 cap tightening at this pin)
  → `test_auth_rate_limit_enforced`
- **Ensures:** `C21.E2` (`C-CORE-WEBHOOK`, core `CORE-4`): webhook HMAC sign/verify (`t=<unix>,v1=<hex>` over `<timestamp>.<raw body>`, constant-time, 300s tolerance), delivery outcome classification, retry backoff (30/120/600/3600/21600s) and `MAX_WEBHOOK_ATTEMPTS=6` are consumed from `sweeproute-core`; the node copies are deleted, the golden HMAC vector is asserted byte-for-byte, and the JSON delivery envelope (stable event id) stays node-owned because core has no JSON envelope
  → `signature_header_is_deterministic_and_formatted`, `test_webhook_signature_verify_rejects_tamper_and_stale`, `test_webhook_envelope_event_id_is_stable`, `test_webhook_outcome_dead_letters_after_max_attempts`
- **Ensures:** `C21.E3` (`C-CORE-SSRF`, core `CORE-3`): the pure SSRF guard (`is_safe_ip`, `validate_webhook_url_with_policy`, `validate_resolved_ips`, `normalize_webhook_host`) is consumed from `sweeproute-core`; node copies are deleted, the DNS-resolution/IP-pinning reqwest adapter stays node-owned, the dead `resolve_and_validate_webhook_url` wrapper is deleted, and the documented stricter core policy now also blocks IPv4-mapped/compatible public addresses, single-label and internal-TLD hosts, underscore hosts, IETF-special `2001::/23`, documentation `3fff::/20` and `192.88.99.0/24`
  → `ssrf_guard_blocks_internal_and_metadata_urls`, `test_webhook_dns_rebinding_refused`, `test_p0_7_ip_pinning_and_special_ranges`, `c_core_ssrf_stricter_than_pre_core_node_copy`
- **Ensures:** `C21.E4` (`C-CORE-FEE`, core `CORE-1`): fee quotes are consumed from `sweeproute-core` `quote_split`; documented core fixes apply — bps/flat fees use Solidity ceiling rounding (+1 smallest unit on a remainder versus the pre-core floor copy), zero-fee terms (including an operator collector present with 0 operator bps) are unsweepable, and invoice creation therefore commits a zero operator collector when `operatorFeeBps=0` so a created invoice stays sweepable, while a legacy sweep candidate with a collector and 0 bps is refused instead of swept for a wrong net; `customer_pays` gross-up still nets the full requested amount; at this pin core also computes the flat fee exactly up to 36 token decimals without intermediate overflow, saturates `ceil_bps_fee` instead of wrapping/panicking on adversarial bps, and returns the zero quote for a zero-amount `customer_pays` request (core issue #2)
  → `small_deposit_is_never_seized`, `customer_pays_gross_up_delivers_full_net_amount`, `c_core_fee_ceil_and_zero_fee_unsweepable`, `c_core_zero_operator_bps_zeroes_collector`
- **Ensures:** `C21.E5` (`C-CORE-EVM`, core `CORE-2`/`CORE-7`): EVM derivation/encoding, deposit terms, sweep items, address/bytes32 parsing, EIP-55 formatting, chain/token pins and fee caps are consumed from `sweeproute-core`; the node-local `crates/sweeproute-evm` crate is deleted, the init-code hash pin comes only from core `VERIFIED_INIT_CODE_HASH` (superseding the stale pre-core pin and PR #124; the literal appears in node only in the golden assertion in `tests/alloy_golden.rs` and in the verbatim `docs/STANDARD.md`, never in node code, CI, env example or other docs), the golden salt and `sweepMany` calldata are unchanged, the golden deposit under the final pin is `0xd236E1DC5e7Af453357ba92711b7f58C319b909E`, calldata encoding is pure and the node dispatch guard (`validate_sweep_batch`) refuses empty/over-50 batches and any `min_net_amount == 0`
  → `alloy_create2_golden_vector_identical`, `golden_vector_matches_solidity_byte_for_byte`, `alloy_sweep_many_calldata_golden_identical`, `alloy_address_checksum_validation`, `test_salt_binds_project`, `enforces_max_batch_size`, `test_min_net_amount_positive`, `golden_calldata_matches_solidity_byte_for_byte`, `test_p0_6_startup_integrity_seal`
- **Ensures:** `C21.E6` (`C-CORE-STANDARD`, core `CORE-1`..`CORE-10`): money/security logic (fee math, salt/CREATE2/hash pin, SSRF policy, webhook signing, rate-limit policy, state vocabulary) exists exactly once in `sweeproute-core` and node consumes the same pinned git rev as cloud (`a76a76957439df2d693f5c216ccf2b53a6d6baf5`, previously `bf3ae91dcc56a7e398f45e8f833721ed43a81538`, before that `d16c732435c3d237abff9c838d54ad27505642f1`, before that `93b3fd824fae051dcf7ff8d5a2d660b9bf984011`, before that `dd1706a9197ff4fc12a17537076bd577720315e2`, before that `53dabb4bf34e63d4b0dbe0be48e70ced2e2d06ec`, `ed8ff9cf2060b2e491ac1adf41b412d7008647bf`, `4bd2e5e58d844e5e774d5f4e640a256bab314b49`, `cc2d87caf95ee239d817da146a20d73dc539a291`); a rev bump is one reviewed change on both sides with golden vectors green in both CIs, never a node-local fork. One vocabulary everywhere in new code and docs — **merchant** (receives net), **invoice** (one payment obligation / deposit address), **operator** (optional fee collector); stored tenant/project/payment names and wire strings are frozen, their rename is deferred to a database migration and must not change bytes. Native-library matrix: core logic uses only `thiserror`/`subtle`/`sha2`/`hmac`/`tiny-keccak`/`hex` plus optional `serde`/`url`; node direct `hmac`/`sha2`/`subtle`/`hex`/`serde` remain only for session/sealing/JSON adapters, never money rules. WASM waiver: node is a native container binary and consumes core default features (`std` for the `url` validator, `serde`); core WASM-safety itself is proven in core CI, and a cloud feature difference is not a logic fork. Quality gates are aligned across repos (contracts checker, duplication gate, cargo-deny, tests; fmt/clippy/audit/coverage ratchet via the #114 quality lane, now on main in CI (STD-9))
  → `ci_core_duplication_gate`, `ci_no_hand_rolled_evm`
- **Forbidden:** `C21.E7` (`C-CORE-DUP-GATE`): reimplementing core money/security logic in node — defining `derive_salt`, `derive_deposit_address`, `encode_sweep_many_calldata`, `quote_split`, `ceil_bps_fee`, `compute_flat_fee`, `is_safe_ip`, `validate_webhook_url*`, `validate_resolved_ips`, `normalize_webhook_host`, `sign_webhook`, `verify_webhook`, `classify_delivery_outcome`, `next_retry_delay_secs`, `ct_eq`, `keccak256`, `parse_address`, `format_eip55`, a `RateLimiter` type, or re-declaring `VERIFIED_INIT_CODE_HASH`/`MAX_WEBHOOK_ATTEMPTS` outside `sweeproute-core` — is a red build, ratchet zero, same as clause weakening; platform adapters (Axum/Postgres, DNS pinning, JSON envelope) may differ but never contain money rules
  → `ci_core_duplication_gate`
- **Ensures:** `C21.E8` (`C-CORE-PIN-DRIFT`): core pin drift is a red
  build, never silent: `scripts/check_core_pin_drift.py`
  (`ci_core_pin_drift`) runs on every PR/push and daily on `main`
  (`core-pin-drift.yml`), reads core `main` head, and fails when the
  pinned rev is behind it or Cargo.lock disagrees with the Cargo.toml
  pin; network failure fails closed and there is no CI override
  flag. Golden vectors run as the named `ci_golden_vectors` step in
  both consumer CIs
  → `ci_core_pin_drift`, `ci_golden_vectors`

### STD. Cross-repo standard adoption (STD-1..STD-10, contracts#30, node#129)
- **Path:** `docs/STANDARD.md` (verbatim), `Cargo.toml`, `.github/workflows/ci.yml`, `scripts/verify_contracts.py`
- **Ensures:** `STD-1`: node consumes `sweeproute-core` as a git dependency pinned to the exact revision `a76a76957439df2d693f5c216ccf2b53a6d6baf5` (previously `bf3ae91dcc56a7e398f45e8f833721ed43a81538`, before that `d16c732435c3d237abff9c838d54ad27505642f1`, before that `93b3fd824fae051dcf7ff8d5a2d660b9bf984011`, before that `dd1706a9197ff4fc12a17537076bd577720315e2`, before that `53dabb4bf34e63d4b0dbe0be48e70ced2e2d06ec`, `ed8ff9cf2060b2e491ac1adf41b412d7008647bf`, `4bd2e5e58d844e5e774d5f4e640a256bab314b49`, `cc2d87caf95ee239d817da146a20d73dc539a291`), the same rev cloud pins; adapters contain no money/salt/SSRF/webhook/rate-limit/state rules (C21)
  → `ci_core_duplication_gate`
- **Ensures:** `STD-2`: constants and the init-code hash pin come only from core mirroring contracts; node re-declares none, no pin literal appears in node code, CI, env example or docs except the golden assertion in `tests/alloy_golden.rs` and the verbatim `docs/STANDARD.md`, and the stale pin literal appears nowhere in the repo
  → `ci_no_hand_rolled_evm`, `ci_docs_match_code_probe`, `alloy_create2_golden_vector_identical`
- **Ensures:** `STD-3`: the golden salt, deposit under the final pin, and `sweepMany` calldata match contracts/core exactly from the node production path; pure encoding plus separate dispatch guard
  → `golden_vector_matches_solidity_byte_for_byte`, `alloy_sweep_many_calldata_golden_identical`, `test_min_net_amount_positive`
- **Ensures:** `STD-4`: Solidity ceiling fees, never-seize zero-fee terms, operator-collector guard, `customer_pays` gross-up, exact `u128` math, and the core state vocabulary are consumed from core
  → `c_core_fee_ceil_and_zero_fee_unsweepable`, `customer_pays_gross_up_delivers_full_net_amount`, `c_core_state_vocabulary_round_trips`
- **Ensures:** `STD-5`: native libraries only, one choice per concern per the matrix in `docs/STANDARD.md`; node is WASM-exempt as a native container (standing waiver) and still consumes the WASM-safe core. Remaining non-conformance, stated plainly: node still uses `chrono` where the matrix target is `time`
  → `ci_no_hand_rolled_evm`
- **Ensures:** `STD-6`: merchant/invoice/operator vocabulary in new code, clauses and docs; tenant/project/payment only where stored schema or wire names already exist, with the mapping stated in C21.E6 and README; stored strings unchanged
  → `ci_core_duplication_gate`
- **Ensures:** `STD-7`: duplication gate ratchet zero for core money/security logic in node (C21.E7); duplicate-window/file-size/unwrap-count ratchet is the #114 quality lane, not yet on main when this clause was written and on main now as `ci_rust_quality_gate` with base-ref diffing (C16)
  → `ci_core_duplication_gate`
- **Ensures:** `STD-8`: `docs/STANDARD.md` is byte-identical to the contracts#30 text, local clauses cite repo-scoped ids and core `CORE-*` ids, every clause including STD maps to a real test/CI probe enforced by the clause verifier, and parity claims name the checked core rev
  → `ci_verify_contract_clauses`, `ci_core_duplication_gate`
- **Ensures:** `STD-9`: quality gates at the aligned minimum, all on main and green in CI at the exact head. Remaining non-conformance, stated plainly: none remains open; the pinned toolchain, fmt/clippy pedantic, cargo-audit and full cargo-deny in CI that were the #114 quality lane and were not yet on main are on main now, and this PR runs tests, cargo-deny licenses plus advisories, bans and sources, duplication and clause gates alongside `ci_rustfmt`, `ci_clippy_pedantic`, `ci_cargo_audit` and `ci_coverage_gate`; the pinned toolchain is `rust-toolchain.toml` channel 1.101.0 (superseding 1.95.0) with rustfmt and clippy components, warnings are denied, and a red gate blocks merge and is never weakened to fit a change
  → `ci_cargo_test`, `ci_cargo_deny_licenses`, `ci_rustfmt`, `ci_clippy_pedantic`, `ci_cargo_audit`, `ci_coverage_gate`
- **Ensures:** `STD-10`: revision bumps follow contracts → core → node/cloud paired consumption PRs at the same rev with independent review at the exact head; this PR records the paired bump core `cc2d87c` → `4bd2e5e` (core PRs #10-#14: standard parity, BSC testnet USDT pin, modular feature registry; default features keep the same API and no golden salt/calldata/deposit value moved) with the matching cloud PR at the identical rev (previous paired bump core `6973276` to `cc2d87c`, core PRs #5-#9: secrets/verifier gates, issue #2 fee/rate-limit fixes, invariant tests, toolchain/audit/deny pins); this PR records the paired bump core `4bd2e5e` to `ed8ff9c` (core PRs #15 to #17: u128 boundary test, native-library evaluation, shared-verifier plan, vocabulary and CORE-16 signedconfig; no golden value moved) with the matching cloud PR at the identical rev, and adds the drift gate (C21.E8)
  → `ci_core_duplication_gate`, `ci_core_pin_drift`

### C22. Secrets standard: vault only, scan gate (STD secrets, core CORE-11)
- **Path:** `docs/SECRETS.md` (verbatim in all four repos), `.gitleaks.toml`, `.github/workflows/ci.yml`
- **Ensures:** `C22.E1`: every secret value lives only in a platform vault (GitHub Actions secrets / GitHub Environments for deploy, Cloudflare secrets for the Worker, operator secret manager for a self-hosted node); no secret value appears in code, config, docs, tests, prompts, or logs, `.env.example`/`wrangler.toml` carry placeholders only, missing secrets fail closed, and errors/logs name the reference only, never the value (full text `docs/SECRETS.md`) → `ci_secret_scan_gitleaks`
- **Ensures:** `C22.E2`: CI step `ci_secret_scan_gitleaks` runs pinned, checksum-verified gitleaks v8.30.1 over full history and the working tree with `--redact=100` and fails on any finding; the identical `.gitleaks.toml` allowlist holds only the documented false positives in `docs/SECRETS.md`, matched by narrow line shape, never a whole path → `ci_secret_scan_gitleaks`
- **Forbidden:** `C22.E3`: disabling GitHub secret scanning or push protection, weakening the scan gate, or adding an undocumented allowlist entry; a secret that ever touches the repo or a log is rotated/revoked first and only then removed, reported redacted by location and type only → `ci_secret_scan_gitleaks`
- **Failure/Rollback:** `C22.F1`: a scan finding blocks merge; rotate the exposed value, remove it, and never weaken the gate or allowlist to make the finding pass → `ci_secret_scan_gitleaks`

### C23. Verifier gate split: PR gate green-able, Done gate red while OPEN (Sohail, 2026-12-26)
- **Ensures:** `C23.E1`: the required PR check runs the verifier in PR-gate mode, which reports OPEN clauses without failing on them, so a pull request can go green while clauses remain open; clause weakening (deletion or rename, dropped proof refs, normative text shrink), orphan clauses (unmapped or missing/trivial proof) and regressions (a closed clause or section reopening) still fail the PR gate against the PR base; same-size semantic rewording is not machine-proven and remains independent-review territory, never claimed as verifier proof
  → `ci_verify_contract_clauses`
- **Ensures:** `C23.E2`: a separate Done-gate workflow runs the verifier in done-gate mode on pushes to main, on a daily schedule and on manual dispatch, never on pull requests and never as a required merge check; it is red while any OPEN clause remains and green only when no OPEN clause remains, so Done and issue closure stay blocked without blocking merges
  → `ci_verify_contract_clauses`
- **Ensures:** `C23.E3`: the verifier self-test fixtures prove the split at the exact head: PR gate passes with an OPEN clause present, Done gate fails with an OPEN clause present, and weakening, regression and orphan fixtures fail; the verifier also fails if the PR workflow stops running PR-gate mode or the Done-gate workflow is deleted, weakened or given a pull-request trigger
  → `ci_verify_contract_clauses`
- **Failure/Rollback:** `C23.F1`: weakening either gate, deleting the Done-gate workflow, or removing an OPEN marker without proof at the exact head to make a check pass is a contract failure; restore the gate and the marker, and only an explicit owner-approved removal or weakening marker naming the clause exempts it
  → `ci_verify_contract_clauses`

### C24. Tracked artefact guard (issue #107)
- **Path:** `.gitignore`, `scripts/quality_gate.py`, `.github/workflows/ci.yml`
- **Ensures:** `C24.E1`: `.gitignore` ignores `__pycache__/`, `*.pyc`, `/target`, and `.env` (except `.env.example`), and `scripts/quality_gate.py` (run in `ci_rust_quality_gate` with `--self-test`) fails on any git-tracked `__pycache__`, `*.pyc`, `target/`, or `.env` (except `.env.example`), proven by self-test fixtures on both tracked artefacts and a clean tree → `ci_rust_quality_gate`

### C25. Backup/restore drill and observability (lane D, owner-approved 2026-12-26)
- **Ensures:** `C25.E1`: PostgreSQL backup is atomic (temp file + rename, never a partial file at the final path), `gzip -t` integrity-checked, `0600`, with a `.sha256` sidecar and retention pruning only its own `sweeproute-*.sql.gz` pattern (`BACKUP_RETENTION_DAYS`, default 14); every file backup also archives the node secret manager as `<backup>.secrets.tar.gz` (`0600`, sha256 sidecar, flat provider files only, missing secret directory fails closed) because the database holds only `secret://` references (C13), and streaming backup warns it is database-only → `ci_backup_restore_observability_probe`, `probe_backup_restore_drill`
- **Ensures:** `C25.E2`: live restore refuses without `SWEEPROUTE_RESTORE_CONFIRM=restore`, verifies gzip + sha256 sidecar (and secret-archive sidecar) and secret-archive entry safety (flat regular provider files only; traversal, absolute, subdirectory, symlink and device entries rejected) before touching data, takes a `pre-restore-*.sql.gz` snapshot plus `.secrets.tar.gz` secret snapshot of database and current secrets first, stages extracted secrets before database mutation and swaps them in owner-only (`0700`/`0600`) only after the database restore succeeds; restore into a scratch database (`SWEEPROUTE_RESTORE_DB`) needs no confirm, verifies the secret archive without extracting it over live secrets, and is the CI/operator drill path; a backup with no secret archive warns references may dangle → `ci_backup_restore_observability_probe`, `probe_backup_restore_drill`
- **Ensures:** `C25.E3`: operator events are one structured JSON log line (event/result/identifiers only, never secret values); free-MVP health/alert/backup-age rules are documented in `docs/OBSERVABILITY.md` with no paid service required → `ci_backup_restore_observability_probe`
- **Ensures:** `C25.E4`: the backup module verifies the newest backup in the binary (gzip magic plus SHA-256 sidecar, age against `BACKUP_MAX_AGE_SECS`), serves authenticated `/api/backup/status`, and logs an ALERT when a backup is missing, stale or corrupt; the alerts module evaluates chain-integrity and backup alerts at authenticated `/api/alerts` and never blocks settlement → `backup_status_verified_fresh_tamper_and_missing`, `alerts_evaluate_integrity_gas_stuck_and_backup`, `modular_backup_and_alerts_are_real_modules`
- **Failure/Rollback:** `C25.F1`: a failed/interrupted backup leaves no partial final file and exits non-zero (alertable); a corrupt archive is rejected before restore mutates anything → `ci_backup_restore_observability_probe`

### C26. No ping-only cache process (Valkey/Redis dead weight removed)
- **Path:** `Cargo.toml`, `Cargo.lock`, `src/api.rs`, `src/health.rs`, `src/main.rs`, `Dockerfile`, `docker/entrypoint.sh`, `web/app.js`, `scripts/smoke_test.py`, `.github/workflows/ci.yml`
- **Ensures:** `C26.E1`: the node runs no Valkey/Redis process and links no `redis` crate: no cache package in the image, no cache process or data directory in the entrypoint, no `VALKEY_URL` configuration, and persistence is PostgreSQL only with rate limiting in-process from `sweeproute-core`; a health `PING` is not a real job and does not justify a root-run daemon, its attack surface, or its dependency tree → `ci_no_valkey_dead_weight`
- **Ensures:** `C26.E2`: authenticated health detail reports only real components (`status`, `postgres`, `custody`, `chains`) with no `valkey` field, and public health stays exactly the C15 minimal body → `test_health_detail_has_no_valkey_component`, `probe_health_minimal_unauthenticated`
- **Forbidden:** `C26.E3`: re-adding a cache crate, cache process, or cache health field for ping-only or speculative use; a cache returns only with a new clause naming its real job, its failure mode when down, and a test that fails without it → `ci_no_valkey_dead_weight`
- **Failure/Rollback:** `C26.F1`: a `ci_no_valkey_dead_weight` failure blocks merge; remove the re-added dead weight, never weaken or narrow the grep to make it pass → `ci_no_valkey_dead_weight`

### C27. Operator autonomy: strict typed RPC, outage-only failover, chain proof refresh
- **Path:** `src/rpc.rs`, `src/watcher.rs`, `src/sweeper.rs`, `src/integrity.rs`, `src/escrow.rs`, `src/api.rs`, `src/main.rs`, `.env.example`
- **Ensures:** `C27.E1`: every node JSON-RPC read (watcher, sweeper receipt proof, factory integrity, escrow) goes through the single typed client in `src/rpc.rs`; the four hand-rolled copies are deleted, no new dependency is added, and a response with a non-success HTTP status, a `jsonrpc` version other than `2.0`, a mismatched response `id`, an `error` object, malformed JSON, or a missing `result` key fails closed with a typed `RpcError`, while an explicit `result: null` stays valid so a not-yet-mined transaction is never confused with a malformed answer → `c27_rpc_strict_envelope_fails_closed`, `c27_rpc_explicit_null_result_is_valid`
- **Ensures:** `C27.E2`: each chain RPC environment variable accepts a comma-separated endpoint list (a single URL keeps working unchanged, duplicates are dropped, at most four endpoints are kept so failover latency stays bounded), and failover to the next endpoint happens only on availability failures (transport error, timeout, HTTP 408, HTTP 429, or HTTP 5xx); a semantic answer (RPC `error` object, malformed envelope, wrong response id or version, wrong chain, or factory identity mismatch) is terminal and is never shopped to another endpoint for a different answer, and before a failover endpoint serves a non-`eth_chainId` call its `eth_chainId` must prove the expected chain → `c27_rpc_failover_only_on_availability`, `c27_rpc_semantic_answer_never_fails_over`, `c27_rpc_failover_endpoint_must_prove_chain`, `c27_parse_rpc_urls_back_compat`
- **Ensures:** `C27.E3`: multi-call proofs stay pinned to one endpoint (factory identity getters in C11.E5, sweep receipt proof in C8.E2, and one watcher sync cycle in C11.E2 never mix answers from two endpoints); a whole pinned sequence is retried on the next endpoint only when it failed on availability, so a lagging or lying second endpoint can never be mixed into a half-finished proof → `c27_rpc_failover_only_on_availability`, `test_p0_6_startup_integrity_seal`, `test_p0_1_confirm_verifies_exact_submitted_tx`
- **Ensures:** `C27.E4`: chain integrity proof is refreshed in the background (`CHAIN_PROOF_REFRESH_SECS`, default 300, clamped 30 to 3600, and at most 30 seconds while any chain is unproven) so a transient RPC outage at startup no longer blocks invoice creation until a manual restart; an unproven chain that now verifies becomes proven without a restart, a proven chain keeps its last verified proof through a pure availability outage, a proven chain is downgraded to unproven on a semantic identity mismatch, and dev mode never refreshes to verified → `c27_chain_proof_refresh_recovers_and_downgrades`, `c27_chain_proof_refresh_delay_is_bounded`
- **Failure/Rollback:** `C27.F1`: when every endpoint is unavailable the operation fails with the last typed availability error and no state advances (watcher cursor, sweep confirmation, and invoice proof all stay exactly as they were); rolling back this change restores single-URL behaviour because a one-URL configuration is byte-identical to the old configuration → `c27_rpc_failover_only_on_availability`, `c27_chain_proof_refresh_recovers_and_downgrades`
### C28. Modular feature flags: off means no routes, no worker, never enable absent (issues #88, #90, #92, #94)
- **Path:** `crates/sweeproute-modules/src/lib.rs`, `Cargo.toml`, `src/main.rs`, `src/api.rs`, `src/api/dashboard.rs`, `src/api/sweep.rs`, `src/api/webhook_config.rs`, `src/db/sweeps.rs`, `docs/MODULES.md`, `.github/workflows/ci.yml`
- **Ensures:** `C28.E1`: every optional module (merchant-api, invoice, watcher, sweeper, webhook, dashboard, escrow, backup, alerts, config-sync) has one Cargo feature of the same name in the node and in the `sweeproute-modules` registry crate, the registry is the single place that names each module's routes, worker and owned migrations, and the default build enables every module so existing behaviour is unchanged → `c28_all_and_minimal_module_sets`, `ci_feature_matrix`
- **Ensures:** `C28.E2`: a disabled module mounts no routes and spawns no worker, so its paths answer 404 and its background loop never starts; health, authentication and project records are core and always mount → `c28_disabled_module_has_no_routes_or_worker`, `c28_disabled_modules_answer_404_and_core_stays_mounted`, `ci_feature_matrix`
- **Ensures:** `C28.E3`: runtime configuration (`SWEEPROUTE_DISABLED_MODULES`, `SWEEPROUTE_ENABLED_MODULES`) may disable a compiled module and may never enable a module that was not compiled into the binary; an unknown name, a contradiction, or an enable request for an absent module fails startup closed → `c28_runtime_disable_never_enables_absent`
- **Ensures:** `C28.E4`: the cloud control plane is only the config-sync module, so a cloud outage or a disabled config-sync module never disables the local merchant API, invoice creation, watcher, sweeper or webhook queue, because settlement is on chain and the operator node is the single point of contact for its merchants; the dashboard overview reports standalone instead of probing the cloud when config-sync is off → `c28_cloud_outage_keeps_local_modules`
- **Ensures:** `C28.E5`: turning dashboard or invoice off at compile time removes its dependencies from the binary (dashboard removes the embedded web assets and mime guessing, invoice removes the QR encoder), the minimal build with no optional module compiles, and CI checks the default, all-features, minimal and each-single-module builds; shared schema migrations still all run on every build because skipping one on an existing database is not safe, and the registry records which module owns each migration for a future split → `ci_feature_matrix`
- **Forbidden:** `C28.E6`: a runtime switch, environment variable or cloud response enabling a module that is absent from the binary, a disabled module keeping a mounted route or a running worker, or the merchant API depending on cloud availability → `c28_runtime_disable_never_enables_absent`, `c28_disabled_module_has_no_routes_or_worker`, `c28_cloud_outage_keeps_local_modules`
- **Ensures:** `C28.E7`: the cloud-outage proof harness (`scripts/cloud_outage_proof.py`, runbook `docs/CLOUD-OUTAGE-PROOF.md`) is testnet-only (Base Sepolia `84532` or BSC testnet `97`, mainnet refused), holds no private key and never pays, defaults to a dry run that creates nothing, and sequences block-cloud, operator-only invoice, external exact payment, watcher, exact split, sweep once, webhook once, restore catch-up with no duplicates, and cloud merchant routes all `410 Gone`; preparation only until it passes after the operator test2 proof → `ci_cloud_outage_proof_self_test`
- **Ensures:** `C28.E8`: turning watcher, sweeper or webhook off at compile time removes its worker, routes, handlers and database layer from the binary (shared chain config, payment status and webhook URL policy live in core modules), and backup/alerts are real modules with workers and authenticated routes, not registry stubs → `modular_watcher_sweeper_webhook_code_is_feature_gated`, `modular_backup_and_alerts_are_real_modules`, `ci_feature_matrix`
- **Failure/Rollback:** `C28.F1`: a feature-matrix failure blocks merge; fix the module boundary, never weaken the matrix or re-enable a module by default to make the build pass, and rollback is reverting the merge commit → `ci_feature_matrix`

### C29. Signed config licence gate: pinned cloud key, cached enforcement, revocation pauses only new invoices (EXT-01, core CORE-16)
- **Path:** `Cargo.toml`, `src/signed_config/`, `src/main.rs`, `src/api.rs`, `src/api/merchant.rs`, `.env.example`, `.github/workflows/ci.yml`
- **Ensures:** `C29.E1`: the node explicitly enables the `sweeproute-core` `signedconfig-serde` feature (which includes `signedconfig`) at the pinned rev `a76a769` (previously `bf3ae91`, before that `d16c732`, before that `93b3fd8`); all verification, epoch, licence-state, revocation-mode and fee-policy logic stays in core, and the wire JSON shape stays in core too, and the node adapter owns only environment pin parsing, the file cache and the sync loop → `ci_no_hand_rolled_evm`, `ci_core_duplication_gate`, `ci_core_pin_drift`
- **Ensures:** `C29.E2`: the pin is `OPERATOR_ID` + `CLOUD_CONFIG_KEY_ID` + `CLOUD_CONFIG_PUBLIC_KEY_HEX` (Ed25519 public key only, never a signing key); all three absent means standalone with behaviour unchanged, a partial or invalid pin fails startup closed, and with a pin set but no verified config cached new invoices pause fail-closed (`no_licence`) → `c29_disabled_allows_and_no_config_pauses`, `c29_partial_env_config_error`
- **Ensures:** `C29.E3`: a presented config is accepted only with a valid signature from the pinned key for this operator at a strictly newer epoch; tampered, unsigned, wrong-operator, unknown-key and old-epoch (rollback) configs are rejected and leave the previous verified cache and cache file untouched → `c29_tamper_rejected_previous_cache_intact`, `c29_unsigned_rejected`, `c29_old_epoch_rollback_rejected`, `c29_wrong_operator_and_unknown_key_rejected`
- **Ensures:** `C29.E4`: the last verified config is persisted atomically (`0600`, temp file + rename) and re-verified against the pin on startup; a corrupt or tampered cache file is ignored fail-closed, never trusted → `c29_cache_persists_and_reloads`, `c29_tampered_cache_file_ignored`
- **Ensures:** `C29.E5`: signed immediate revocation pauses new invoice creation on receipt, signed grace revocation pauses at the signed effective time (`revoked_at` + grace days), and expiry pauses after the signed grace; the gate sits at the single invoice-creation choke point for both invoice routes → `c29_immediate_revocation_pauses_new_invoices`, `c29_grace_revocation_allows_until_effective`
- **Ensures:** `C29.E6`: a cloud or Cloudflare outage never revokes: sync failure leaves the cached verified policy enforced exactly as it was, and watcher, sweeper, manual sweep and webhooks never consult the gate, so existing paid deposits always sweep in every licence state → `c29_outage_keeps_cached_policy_and_settle_always_true`, `c29_outage_after_revocation_keeps_revoked_and_settle_always_true`, `c29_cached_grace_and_expiry_enforced_after_restart`, `c29_immediate_revocation_pauses_new_invoices`
- **Ensures:** `C29.E7`: sync calls the shadow control plane route `GET /operator/config` (never the retired `/api/operator/signed-config`) with `X-Operator-Key-Id` plus `Authorization: Bearer` from an operator key carrying the `config-read` scope; the key value lives only in the node secret manager and configuration carries only `OPERATOR_KEY_ID` plus `OPERATOR_KEY_SECRET_REF=secret://file/<name>` (plaintext refused, never echoed), a pin with sync enabled and cloud URLs but without the key fails startup closed while config-sync off or no cloud URLs keeps cached policy and settlement running even if the configured secret is missing or broken, the secret is fetched per sync so same-id secret-file replacement needs no restart (a new key id still needs environment change and restart), the credential is sent only over HTTPS except explicit loopback with redirects refused and malformed endpoints (userinfo, query, fragment, whitespace, empty host) or header-unsafe key ids refused, the `{epoch, config, signatureHex}` envelope is unwrapped before core verification, and renewal and signed revocation arriving over this route update the cached policy while an outage keeps the last verified cache and existing paid deposits always settle → `c29_sync_uses_operator_config_path_and_config_read_key`, `c29_sync_revocation_arrival_pauses_new_old_deposits_settle`, `c29_operator_key_must_be_secret_manager_reference`, `c29_sync_endpoint_and_key_id_hardening`
- **Ensures:** `C29.E8`: the signed fee policy is consumed at invoice creation, not only parsed: core `lock_fee_terms` resolves merchant override, then operator override, then weekly settled-volume tier (complete payments, last 7 days, USD micros), then default from the cached verified config, and the locked platform flat/bps plus operator markup are copied into the deposit terms so a newer config never reprices an old deposit; standalone keeps platform default plus project operator fee, and a pin with no verified config pauses instead of falling back → `c29_signed_fee_terms_locked_from_cached_config`, `c29_signed_fee_policy_overrides_invoice_fee_terms`
- **Failure/Rollback:** `C29.F1`: removing the pin variables returns the node to standalone behaviour; a rejected config, failed sync or corrupt cache never advances state, and rollback is reverting the merge commit → `c29_disabled_allows_and_no_config_pauses`, `c29_tampered_cache_file_ignored`

### C30. Platform fee collector change: signed, second approval, notice, veto, new invoices only (core CORE-18)
- **Path:** `Cargo.toml`, `src/signed_config/collector.rs`, `src/signed_config/mod.rs`, `src/main.rs`, `src/api/merchant.rs`, `src/db.rs`, `src/db/ledger.rs`, `src/db/sweeps.rs`, `migrations/0011_platform_collector_lock.sql`, `.env.example`
- **Ensures:** `C30.E1`: all collector-change verification, notice, cap, veto and locking logic stays in `sweeproute-core` CORE-18 at the pinned rev; the wire JSON shape stays in core too and the node adapter owns only environment pins and limits, persisted policy state and the append-only audit file, and the wire document matches the core canonical-bytes golden vector exactly → `c30_collector_change_new_invoices_only_and_audit`, `ci_core_duplication_gate`
- **Ensures:** `C30.E2`: a signed change with a distinct second approver enters the operator notice period and applies to new invoices only at its effective time; each invoice locks its factory/collector pair into the CREATE2 salt and the deposit row (`factory_address`, `platform_collector`), sweep batches claim only deposits locked to their factory (legacy NULL rows keep the pinned factory), and existing deposits are never repriced or redirected → `c30_collector_change_new_invoices_only_and_audit`, `c30_new_factory_deposit_blocked_until_sweeper_claims_it`
- **Ensures:** `C30.E3`: tampered, unsigned, replayed and otherwise invalid changes are rejected fail-closed with the current pair unchanged, the operator may veto during notice and a vetoed epoch can never be replayed, proposed/vetoed/activated events append to the audit file with the signing key named only by its `secret://` reference, and persisted state is written atomically (temp file + rename) and survives restart so replay and veto stay rejected, a disk failure rolls memory and disk back together, the main config signature is verified before any collector change is consumed, and exact re-delivery of an accepted change is idempotent while a tampered repeat is rejected → `c30_collector_tamper_unsigned_replay_veto_fail_closed`, `c30_persisted_state_survives_restart`, `c30_apply_wire_verifies_main_config_before_collector`
- **Ensures:** `C30.E4`: the change surface rides the `config-sync` module flag; with the feature off there is no collector surface, changes are refused fail-closed and invoice creation keeps the pinned factory, and a chain without a `PLATFORM_COLLECTOR_<chainId>` pin likewise refuses every change → `c30_collector_change_new_invoices_only_and_audit`, `ci_feature_matrix`
- **Ensures:** `C30.E5`: a new invoice whose locked factory differs from the operator's pinned factory is refused fail-closed (503, no deposit row) because the sweeper worker and manual sweep trigger queue batches only for the pinned factory and the claim SQL filters on it, so such a deposit would never be claimed; the block lifts only when sweeper, manual trigger and relayer allowlist all support the new factory, and deposits on the pinned factory sweep exactly as before → `c30_new_factory_deposit_blocked_until_sweeper_claims_it`
- **Failure/Rollback:** `C30.F1`: removing the collector pins returns the node to pinned-factory behaviour for new invoices while already-locked deposits on the pinned factory keep sweeping; rollback is reverting the merge commit, never editing a locked deposit row → `c30_collector_tamper_unsigned_replay_veto_fail_closed`

### C31. Mainnet readiness: configuration-only switch, Safe collectors, fork-proven deploy (Sohail, 2026-12-29)
- **Path:** `src/config.rs`, `src/config/mainnet.rs`, `src/main.rs`, `src/signed_config/safe_proposal.rs`, `src/signed_config/collector.rs`, `src/api/health_routes.rs`, `src/config/plan.rs`, `.env.example`, `docs/MAINNET-RUNBOOK.md`, `scripts/mainnet/`, `.github/workflows/ci.yml`
- **Ensures:** `C31.E1`: every mainnet value is a central-config field (the PR 275 pattern: one declaration, environment-driven): the `MAINNET_ENABLED` opt-in, the four factory fields, the per-chain `PLATFORM_COLLECTOR_<chainId>` pins, the per-chain confirmation counts and RPC endpoint variables, plus the `PLATFORM_SAFE_COLLECTOR` (2-of-3) and `PLATFORM_TREASURY_SAFE` (3-of-5) address fields; the mainnet token addresses stay pinned once in `sweeproute-core` constants, the optional `BASE_MAINNET_TOKEN` and `BSC_MAINNET_TOKEN` deployment pins must equal those constants or startup fails closed, and a malformed Safe field fails startup closed → `c31_mainnet_token_pin_mismatch_refused`, `c31_safe_addresses_validated`
- **Ensures:** `C31.E2`: mainnet stays refused by default: a configured non-zero factory for chain 8453 or 56 fails startup closed while `MAINNET_ENABLED` is not exact `true`, a zero-address factory is unconfigured rather than a refusal, testnet-only configuration is unaffected by the flag, and with the flag on the factory shape is accepted at resolution while the chain still has to pass the C11.E5 integrity preflight before any invoice is created on it → `c31_mainnet_factory_refused_without_enable_flag`, `c31_mainnet_factory_accepted_with_enable_flag`
- **Ensures:** `C31.E3`: the platform collector Safe and the treasury Safe exist in the node only as configured addresses (`PLATFORM_SAFE_COLLECTOR`, `PLATFORM_TREASURY_SAFE`); a pending signed, second-approved collector change (C30) renders as a Safe Transaction Builder bundle whose single zero-value transaction to the Safe carries a domain-separated SHA-256 digest of the change's shared-core canonical bytes, and the bundle is verified against the exact change and Safe before it is returned, so any tampering with the change, the Safe or the bundle fails verification; the node holds no Safe key, calls no Safe API and creates no Safe; the operator surface is `POST /api/platform-collector/safe-proposal` behind the C30 Casbin collector read rule → `c31_safe_proposal_binds_change_and_safe`, `c31_safe_proposal_tamper_fails_verification`, `c31_gate_produces_safe_proposal_for_pending_change`
- **Ensures:** `C31.E4`: the deterministic factory deploy path lives in `scripts/mainnet/` and runs the contracts repo's own `Deploy.s.sol` ceremony at the pinned contracts revision with the contracts repo's own vendored libraries and source layout, so the factory `INIT_CODE_HASH` in the fork project equals the `sweeproute-core` pin; the deploy wrapper evaluates its guard before any network access: a loopback RPC is a local fork and always allowed, any other RPC is refused unless both `MAINNET_ENABLED` is exact `true` and `MAINNET_DEPLOY_CONFIRM` is the exact typed confirmation string, and a live broadcast additionally requires `PRIVATE_KEY` in the environment; the full cycle is proven on local mainnet-shape forks for both shapes (deploy, CREATE2 prediction, pay 10 units, sweep, exact split merchant 8.7 / operator 0.2 / platform 1.1) as recorded evidence in the readiness train report and the runbook, while CI proves the refusal matrix on every run → `ci_mainnet_deploy_refusal_self_test`
- **Ensures:** `C31.E5`: the testnet-to-mainnet swap is configuration only: `Config::effective_plan` renders one sorted plan (per chain: state, factory, token, decimals, collector pin, confirmations, watcher start block, RPC variable and endpoint hosts only — never a full URL, which may embed a key; plus the gate, both Safe addresses and the relayer identity), `sweeproute-node config-plan` prints that plan from the production binary before any database work, and the swap test proves a testnet-shaped plan and a mainnet-shaped plan from the same code have identical key sets with exactly the enumerated configuration keys differing (gate, Safe addresses, and per-chain state/factory/token/decimals/collector/RPC hosts), while a mainnet shape with the gate off renders `refused-mainnet-disabled` → `c31_config_swap_only_configuration_differs`
- **Ensures:** `C31.E6`: `docs/MAINNET-RUNBOOK.md` carries the full mainnet-day checklist and is marked NOT EXECUTED: the configuration swap list of section 2, the Safe creation steps of section 1 (collector 2-of-3, treasury 3-of-5), the factory deploy order of section 3 (fork rehearsal, prediction, ceremony simulation, broadcast, node configuration), the relayer gas funding of section 4, the first-invoice smoke test of section 5 and the rollback of section 6 → `c31_mainnet_runbook_covers_switch_steps`
- **Failure/Rollback:** `C31.F1`: rollback is setting `MAINNET_ENABLED` back to anything but exact `true` and restarting; the node then refuses any configured mainnet factory at startup, while testnet chains and already-locked deposits are untouched → `c31_mainnet_factory_refused_without_enable_flag`

### C32. BSC testnet readiness: chain-97 configuration path, rotation collector pin, fork-proven testnet deploy (Sohail, 2026-12-29)
- **Path:** `src/config.rs`, `src/config/bsc_testnet.rs`, `src/config/plan.rs`, `src/main.rs`, `.env.example`, `docs/BSC-TESTNET-RUNBOOK.md`, `scripts/testnet/`, `scripts/mainnet/fork/script/BscTestnetForkCycle.s.sol`, `.github/workflows/ci.yml`
- **Ensures:** `C32.E1`: every BSC testnet value is a central-config field in the Base Sepolia testnet shape (the PR 275 pattern: one declaration, environment-driven): `BSC_TESTNET_FACTORY`, `BSC_TESTNET_USDT`, `PLATFORM_COLLECTOR_97`, `WATCHER_START_BLOCK_97`, `BSC_TESTNET_CONFIRMATIONS` (default 3, minimum 1) and the `BSC_TESTNET_RPC_URL` / `BSC_TESTNET_RPC_URL_REF` endpoint variables; a set `BSC_TESTNET_USDT` must equal the token address pinned once in `sweeproute-core` or startup fails closed, a malformed `PLATFORM_COLLECTOR_97` fails startup closed, an unset token field falls back to the same core pin in the integrity preflight, and the effective plan renders chain 97 with that pin and 18 decimals → `c32_bsc_testnet_token_pin_mismatch_refused`, `c32_bsc_testnet_collector_shape_and_plan`
- **Ensures:** `C32.E2`: chain 97 never requires the mainnet gate and the gate is not weakened: a configured non-zero `BSC_TESTNET_FACTORY` resolves with `MAINNET_ENABLED` unset, the rotation collector `0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199` loads as the `PLATFORM_COLLECTOR_97` pin, and a configured BSC mainnet (56) factory in the same load is still refused while the flag is not exact `true` → `c32_bsc_testnet_factory_resolves_without_mainnet_flag`
- **Ensures:** `C32.E3`: the BSC testnet factory deploy path lives in `scripts/testnet/` and runs the contracts repo's own `Deploy.s.sol` ceremony at the pinned contracts revision staged by `scripts/mainnet/setup_fork_project.sh`; the testnet wrapper evaluates its guard before any network access: a loopback RPC is a local fork and always allowed, any other RPC is refused unless both `BSC_TESTNET_DEPLOY_ENABLED` is exact `true` and `BSC_TESTNET_DEPLOY_CONFIRM` is the exact typed confirmation string, the C31 mainnet flags are not an unlock for this wrapper, and a live broadcast additionally requires `PRIVATE_KEY` in the environment; the full deploy-and-cycle is proven on a local chain-97 fork (mock token etched at the pinned testnet USDT address, factory deployed through the ceremony at the predicted CREATE2 address with the rotation collector, pay 10 units, sweep, exact split merchant 8.7 / operator 0.2 / platform 1.1) as recorded evidence in the readiness train report and the runbook, while CI proves the refusal matrix on every run → `ci_bsc_testnet_deploy_refusal_self_test`
- **Ensures:** `C32.E4`: `docs/BSC-TESTNET-RUNBOOK.md` carries the BSC testnet checklist and is marked NOT EXECUTED for the live testnet: the configuration key list of section 1, the rotation collector of section 2, the deploy order of section 3 with the parked live leg (live BSC testnet factory deployment awaits tBNB faucet funding of the deployer by Sohail, then the guarded deploy script run), the first-invoice smoke test of section 4 and the rollback of section 5 → `c32_bsc_testnet_runbook_covers_parked_leg`
- **Failure/Rollback:** `C32.F1`: rollback is removing `BSC_TESTNET_FACTORY` (or setting it to the zero address) and restarting; chain 97 turns off while other chains and already-locked deposits on other factories are untouched, and a wrong testnet token pin fails startup closed rather than serving the wrong token → `c32_bsc_testnet_token_pin_mismatch_refused`

### C33. Issuer blacklist monitoring: rpc.rs-only reads, alert + audit on detection, new-invoice pause only (Sohail, 2026-12-30)
- **Path:** `src/blacklist_monitor.rs`, `src/db/blacklist.rs`, `src/api/blacklist.rs`, `src/api/merchant.rs`, `src/rbac.rs`, `src/config.rs`, `src/config/accessors.rs`, `migrations/0027_blacklist_monitor.sql`, `.github/workflows/ci.yml`, `.env.example`
- **Ensures:** `C33.E1`: every blacklist read goes through the single RPC client of C27.E1 (`src/rpc.rs`) — no second client, no new provider stack; per check cycle and chain the monitor scans the pinned token's blacklist events over the scan window and state-checks every target at the latest block, the state call is the authority and corrects any event the window missed, and a failed or reverting state call (a token without the read) leaves the target's state unknown with the last known state kept — never treated as clean or blacklisted → `c33_usdc_and_usdt_speak_different_interfaces`, `c33_state_calldata_is_selector_plus_padded_address`, `c33_event_topics_are_the_signature_hashes`, `c33_log_parsing_reads_the_listed_address`
- **Ensures:** `C33.E2`: the target set is the per-chain factory, the platform collector pin, every tenant's operator collector, every project's merchant recipient and the deposit addresses of invoices still open (pending, scanning, confirming), for the one token `sweeproute-core` pins per chain (Base USDC, BSC USDT, mainnet and testnet configurations); selectors and event topics are computed with the core `keccak256`, never hardcoded, and the two issuers' interfaces are not interchangeable (Circle `isBlacklisted`/`Blacklisted`/`UnBlacklisted`, Tether `isBlackListed`/`AddedBlackList`/`RemovedBlackList`) → `c33_usdc_and_usdt_speak_different_interfaces`, `c33_event_topics_are_the_signature_hashes`
- **Ensures:** `C33.E3`: a detection (a transition into the blacklist; an unknown check never transitions) raises an alert through the node's alert path (the structured `ALERT:` log line of the alerts worker), writes one audit row per party attribution (`blacklist.detected`, platform targets on the detached platform row), and records the durable state with its first-detection block and transaction in `blacklist_states`; a clearing mirrors it (`blacklist.cleared`) and lifts only monitor-set pauses → `c33_transition_rule_alerts_only_on_moves`, `c33_status_view_scopes_rows_to_the_caller`, `c33_monitor_clearing_lifts_only_monitor_pauses`
- **Ensures:** `C33.E4`: the pause set of migration 0027 (`blacklist_pauses`) refuses NEW invoice creation only, at the same creation funnel as the C29 licence gate, for the paused scope on the paused chain (platform scope = every party on the chain, tenant scope = the tenant's projects, project scope = that project); existing deposits, the watcher, the sweeper and webhooks never consult the pause, and no code path in this packet moves funds — only the issuer can release frozen money (FREEZE-PLAYBOOK Layer C) → `c33_operator_pause_blocks_new_invoices_until_resumed`, `c33_pause_scopes_follow_the_party`
- **Ensures:** `C33.E5`: the monitor pauses by itself only when the auto-pause switch is on; the switch is the central-config key `BLACKLIST_AUTO_PAUSE` (exact `true`, default OFF) read through the single function `auto_pause_enabled` in `src/blacklist_monitor.rs`, because the signed config's module mask is a closed seven-bit set that cannot carry a new flag today — a future signed bit swaps that one function's source; the operator's pause and resume routes work regardless of the switch → `c33_operator_pause_blocks_new_invoices_until_resumed`, `c33_tenant_pause_names_own_tenant_only`
- **Ensures:** `C33.E6`: the status and pause routes are Casbin-gated in the tenant domain (resource `blacklist`, read for the view, update for pause/resume) with no inline role checks; root and `operator_admin` hold the grant, project-scoped roles do not; the view returns platform rows plus the caller's own tenant rows only, a tenant pause names the caller's own tenant only, and a project pause names one of the caller's own projects only → `c33_status_view_is_operator_only`, `c33_status_view_scopes_rows_to_the_caller`, `c33_tenant_pause_names_own_tenant_only`
- **Ensures:** `C33.E7`: the whole packet is behind the default-off feature `blacklist-monitor` (worker spawn, routes, DB layer, the invoice-creation pause check, migration 0027's tables); the only new configuration is the two central-config keys `BLACKLIST_CHECK_SECS` (default 300, clamped 30..=3600) and `BLACKLIST_AUTO_PAUSE`, declared in the PR 275 key list with raw fields and accessors, and no code in the packet reads the environment directly → `env_reads_live_only_in_central_config_or_named_bootstrap`, `c33_status_view_is_operator_only`
- **Failure/Rollback:** `C33.F1`: rollback is rebuilding without the feature (or never enabling it): the worker does not spawn, the routes are not mounted, invoice creation skips the pause check, and migration 0027's two tables sit unused and empty of effect; a wrong pause row is lifted by the operator resume route, and a monitor outage never blocks invoices by itself — invoice creation consults only the pause table, never the monitor's health → `c33_operator_pause_blocks_new_invoices_until_resumed`

### C34. KHQR native rail: one profile on the shared EMVCo builder, no GUI string, SDK timestamps on dynamic codes (Sohail, 2026-12-30)
- **Path:** `src/khqr_rail.rs`, `src/khqr_rail/tests.rs`, `src/emvco_rails.rs`, `src/fiat.rs`, `src/fiat/khqr.rs`, `src/api/fiat/khqr_rails.rs`, `src/api/fiat/mod.rs`, `web/app.js`
- **Ensures:** `C34.E1`: KHQR payloads are built only by `src/khqr_rail.rs` on the shared EMVCo TLV builder (`tlv`, `with_crc`, `crc16_ccitt` in `src/emvco_rails.rs`, reused as `pub(crate)`, never reimplemented); the four CRC-verified golden vectors from the NBC Guideline and the official SDK (research `emvco-khqr-karekod.md` section 1.6) match byte-for-byte → `kh1_static_individual_matches_guideline_vector`, `kh2_dynamic_individual_matches_guideline_vector`, `kh3_static_corporate_matches_sdk_vector`, `kh4_dynamic_with_field_62_matches_sdk_vector`
- **Ensures:** `C34.E2`: there is no KHQR GUI string: subtag 00 of the merchant template holds the Bakong account ID itself, validated as `name@bankcode` of at most 32 characters; tag 29 is the individual template and tag 30 the corporate template, a corporate code requires the acquiring bank's merchant ID in subtag 01 and an individual code refuses one; field 53 is 116 (KHR) or 840 (USD), field 58 is KH, field 52 defaults to 5999 and must be four digits → `bakong_id_shape_is_enforced`, `corporate_without_merchant_id_is_refused`, `individual_with_merchant_id_is_refused`, `usd_code_uses_field_53_840`, `category_code_must_be_four_digits`
- **Ensures:** `C34.E3`: the amount in field 54 is the caller's validated decimal string (the NBC Guideline renders whole riels, the official SDK renders float form; both are golden-vector proven, and the builder invents no third rendering); the API layer's one rendering from minor units is whole riels for KHR and two decimals for USD → `amount_text_is_validated`, `amount_minor_rendering_is_one_rule`
- **Ensures:** `C34.E4`: a dynamic KHQR code built through the API always carries tag 99 with subtag 00 (creation, milliseconds) and subtag 01 (expiry, milliseconds), as current NBC SDKs require; the builder owns no clock (timestamps are inputs), expiry without creation or not after creation is refused, and a static code built without timestamps carries no tag 99, matching the SDK's own static output → `dynamic_code_with_expiry_carries_both_timestamps`, `expiry_without_creation_or_before_it_is_refused`, `kh3_static_corporate_matches_sdk_vector`
- **Ensures:** `C34.E5`: the fee label is the researched one and is exposed verbatim by the API and the dashboard: KHQR is free by NBC rule and the full amount reaches the merchant, while a bank product built on KHQR (for example ABA Pay) carries its own product price; no label calls a bank product free → `fee_label_never_calls_a_bank_product_free`
- **Ensures:** `C34.E6`: confirmation is the house model unchanged: the shared `RailPaymentState` moves `awaiting` → `claimed` (a payer-submitted reference, a claim and never proof) → `confirmed` only by the account owner from his own bank app or statement; the operator confirm route refuses merchant-scope payments and the merchant confirm route refuses any payment that is not the caller's own merchant-scope payment; nothing on this rail auto-confirms → `khqr_full_flow_with_honest_confirmation_states`
- **Ensures:** `C34.E7`: registrations reuse the shared honest states (`VerificationState` starts `unverified`, `RailAccountScope` operator or merchant) and merchant scope is keyed by the caller's tenant id from the session claims, never a body field; all KHQR routes sit behind the default-off feature `fiat` and the Casbin fiat gate (`Resource::Fiat`) with no inline role checks, no new tables, no new configuration keys and no secrets → `registration_starts_unverified_and_selects_by_scope`, `khqr_full_flow_with_honest_confirmation_states`
- **Failure/Rollback:** `C34.F1`: rollback is rebuilding without the feature `fiat` (or never enabling it): the KHQR routes are not mounted, the module is not compiled, registrations and payment records live only in the fiat route state's memory, and no migration or stored data exists to unwind → `khqr_full_flow_with_honest_confirmation_states`
### C35. Europe transfer-QR pack: four scheme payloads from their own standards, Hungary parked with evidence (Sohail, 2026-12-30)
- **Path:** `src/europe_rails.rs`, `src/europe_rails/registrations.rs`, `src/europe_rails/tests.rs`, `src/fiat.rs`, `src/fiat/europe.rs`, `src/api/fiat/europe_rails.rs`, `src/api/fiat/mod.rs`, `web/app.js`
- **Ensures:** `C35.E1`: the Czech SPAYD payload is built by the `spayd` crate (0.2.2, crc32 feature) over the ČBA field set with the amount capped at 9999999.99, symbol fields digit-checked, and the optional CRC32 field computed over the crate's canonical representation with `crc32fast`; the ČBA worked example matches including the CRC32 field → `spayd_matches_cba_example_with_crc32_field`, `spayd_second_cba_example_shape`, `spayd_refusals`
- **Ensures:** `C35.E2`: the Slovak PAY by square payload follows SBA specification 1.2.0 sections 3.11-3.13 exactly: tab-separated sequence, CRC32 prepended as four little-endian bytes, raw LZMA1 via `liblzma` (LC 3, LP 0, PB 2, 128 KiB dictionary, no .xz container), 4-nibble header plus 2-byte little-endian length, base32hex without padding via `data-encoding`; the five published test vectors match byte for byte, and the beneficiary name is required as specification 1.2.0 mandates → `paybysquare_five_published_vectors_byte_for_byte`, `paybysquare_builder_reproduces_sk4_and_sk5`, `paybysquare_refusals`
- **Ensures:** `C35.E3`: `bysqr` 0.3.1 is NOT used: it was audited against the five published vectors and failed all five because its Amount type normalizes "1.00" to "1", so the published inputs cannot be expressed (audit evidence in the rails programme research folder); no other PAY by square generation crate is used either, and the spec pipeline that replaced it passes the same five vectors byte for byte → `paybysquare_five_published_vectors_byte_for_byte`
- **Ensures:** `C35.E4`: the Slovenian UPN record is the ZBS 20-field plain-text record in the registered-issuer bill pattern, each field followed by a line feed, field 20 the length total of fields 1 to 19 counted with their line feeds in ISO 8859-2 bytes; text Latin-2 cannot store is refused, and the ZBS worked example matches byte for byte including the total 193 → `upn_matches_zbs_worked_example`, `upn_refusals`
- **Ensures:** `C35.E5`: the Polish ZBP payload is the recommendation's nine pipe-separated fields with the amount in grosze as exactly six digits (000000 lets the payer type the amount), name at most 20 and title at most 32 characters, both restricted to the recommendation's permitted character set read from the recommendation itself; the recommendation's three worked examples match byte for byte → `zbp_matches_recommendation_examples`, `zbp_refusals`
- **Ensures:** `C35.E6`: Hungary is NOT built: the documented 2019 MNB QR format was retired (bank apps stopped reading it on 1 September 2024) and today's qvik-QR has no public generation spec (codes are issued centrally by GIRO's contracted aggregator); the info endpoint and the dashboard state this as parked with the reason, and no Hungarian payload builder exists in the tree → `europe_full_flow_with_honest_confirmation_states`
- **Ensures:** `C35.E7`: the fee labels are the researched ones and are exposed verbatim by the API and the dashboard: all four rails are free at scheme level with the operator's own bank tariff note, and the Polish label states BLIK is a separate paid product, not this rail → `fee_labels_are_honest`, `europe_full_flow_with_honest_confirmation_states`
- **Ensures:** `C35.E8`: confirmation is the house model unchanged: the shared `RailPaymentState` moves `awaiting` → `claimed` (a payer-submitted reference, a claim and never proof) → `confirmed` only by the account owner from his own bank app or statement; the operator confirm route refuses merchant-scope payments and the merchant confirm route refuses any payment that is not the caller's own merchant-scope payment; nothing on these rails auto-confirms → `europe_full_flow_with_honest_confirmation_states`
- **Ensures:** `C35.E9`: registrations reuse the shared honest states (`VerificationState` starts `unverified`, `RailAccountScope` operator or merchant) and merchant scope is keyed by the caller's tenant id from the session claims, never a body field; all Europe routes sit behind the default-off feature `fiat` and the Casbin fiat gate (`Resource::Fiat`) with no inline role checks, no new tables, no new configuration keys and no secrets → `registrations_select_by_scope_and_build`, `europe_full_flow_with_honest_confirmation_states`
- **Failure/Rollback:** `C35.F1`: rollback is rebuilding without the feature `fiat` (or never enabling it): the Europe routes are not mounted, the modules are not compiled, registrations and payment records live only in the fiat route state's memory, and no migration or stored data exists to unwind → `europe_full_flow_with_honest_confirmation_states`
### C36. Mexico SPEI native rail: CLABE plus a derived 7-digit reference, details-plus-reference presentation, CoDi parked (Sohail, 2026-12-30)
- **Path:** `src/spei_rail.rs`, `src/spei_rail/tests.rs`, `src/fiat.rs`, `src/fiat/spei.rs`, `src/api/fiat/spei_rails.rs`, `src/api/fiat/mod.rs`, `web/app.js`
- **Ensures:** `C36.E1`: a CLABE is accepted only as exactly 18 digits whose 18th digit equals the Banxico Circular 12/2018 Annex 4 check digit (weights 3, 7, 1 repeating over the first 17 digits, only the last digit of each product summed, check = (10 - (sum mod 10)) mod 10); the research's three worked examples pass and a wrong check digit, a short CLABE and a non-digit CLABE are refused; no `clabe` crate exists and the one `spei` crate is a CEP reader for a different job, so the algorithm is hand-built from the published specification → `clabe_vectors_from_banxico_algorithm`, `clabe_refusals`
- **Ensures:** `C36.E2`: the per-invoice numeric reference is exactly 7 digits, derived deterministically from the invoice id with SHA-256 (the field SPEI reserves for it holds at most 7 digits), and the payment concept is the invoice named in words capped at 40 characters; matching on this rail is the reference plus the exact amount → `numeric_reference_is_seven_digits_and_deterministic`, `concept_is_capped_at_forty_characters`, `instruction_carries_the_researched_fields`
- **Ensures:** `C36.E3`: the instruction carries exactly the researched fields (beneficiary CLABE, beneficiary name, amount in MXN, numeric reference, concept) plus the two Banxico payer notes: the beneficiary name must be checked against the name the payer's bank shows, and the tracking key is created by the payer's bank and is never asked for; no QR is returned on this rail → `spei_full_flow_with_honest_confirmation_states`
- **Ensures:** `C36.E4`: CoDi is NOT built and nothing is labelled a CoDi QR: Banxico releases the CoDi format only under a confidentiality agreement for certified charging software; the info endpoint states the park and its reason → `spei_full_flow_with_honest_confirmation_states`
- **Ensures:** `C36.E5`: the fee label is the researched one and is exposed verbatim by the API and the dashboard: SPEI is free, there is no sales commission on a transfer into the operator's own account → `instruction_carries_the_researched_fields`, `spei_full_flow_with_honest_confirmation_states`
- **Ensures:** `C36.E6`: confirmation is the house model unchanged: the shared `RailPaymentState` moves `awaiting` → `claimed` (a payer-submitted reference, a claim and never proof) → `confirmed` only by the account owner from his own bank app or statement; the operator confirm route refuses merchant-scope payments and the merchant confirm route refuses any payment that is not the caller's own merchant-scope payment; nothing on this rail auto-confirms and no statement matcher is claimed for SPEI → `spei_full_flow_with_honest_confirmation_states`
- **Ensures:** `C36.E7`: registrations reuse the shared honest states (`VerificationState` starts `unverified`, `RailAccountScope` operator or merchant) and merchant scope is keyed by the caller's tenant id from the session claims, never a body field; all SPEI routes sit behind the default-off feature `fiat` and the Casbin fiat gate (`Resource::Fiat`) with no inline role checks, no new tables, no new configuration keys and no secrets → `registration_starts_unverified_and_selects_by_scope`, `spei_full_flow_with_honest_confirmation_states`
- **Failure/Rollback:** `C36.F1`: rollback is rebuilding without the feature `fiat` (or never enabling it): the SPEI routes are not mounted, the module is not compiled, registrations and payment records live only in the fiat route state's memory, and no migration or stored data exists to unwind → `spei_full_flow_with_honest_confirmation_states`
### C38. Egypt IPN native rail: details plus reference by IPA, mobile, account or IBAN; no merchant QR exists (Sohail, 2026-12-30)
- **Path:** `src/egypt_rail.rs`, `src/egypt_rail/tests.rs`, `src/fiat.rs`, `src/fiat/egypt.rs`, `src/api/fiat/egypt_rails.rs`, `src/api/fiat/mod.rs`, `web/app.js`
- **Ensures:** `C38.E1`: the IPA is stored and shown exactly as entered, with NO invented validation: the Central Bank of Egypt and InstaPay publish no IPA character set, case rule or length, so the only enforced rule is the research's safe rule (the address ends in `@instapay` and the name part before it is non-empty and contains no second `@`; case is never changed); the 30-character rule found online is for CIB online-banking usernames, not the IPA, and is not applied → `ipa_safe_rule_stores_exactly_as_entered`
- **Ensures:** `C38.E2`: the other addressing forms follow the official InstaPay material: mobile number (digits, optional leading +), bank account number (as entered), and Egyptian IBAN (29 characters starting EG, check digits enforced by the `sepa` crate); the `egypay` crate is a gateway checkout layer, the wrong layer, and is not used → `other_address_forms`
- **Ensures:** `C38.E3`: the fee label is the exact researched sentence and never the word "free" alone: the sender pays 0.1% of the amount (minimum EGP 0.50, maximum EGP 20) since 1 April 2025 and the receiver pays nothing; the instruction also carries the network limit note (EGP 70,000 per transaction, EGP 120,000 per day, EGP 400,000 per month, applied by the payer's bank) and, for IPA addresses, the note that since InstaPay app 1.11.0 an IPA is reached by QR, link or favourite and cannot be typed → `fee_label_is_the_exact_researched_words`, `egypt_full_flow_with_honest_confirmation_states`
- **Ensures:** `C38.E4`: no QR is generated or labelled for this rail: there is no InstaPay merchant QR standard (the InstaPay QR is personal-only and Egyptian merchant QRs belong to the separate wallet system), so the instruction response contains no QR field → `egypt_full_flow_with_honest_confirmation_states`
- **Ensures:** `C38.E5`: confirmation is the house model unchanged: the shared `RailPaymentState` moves `awaiting` → `claimed` (a payer-submitted reference, a claim and never proof) → `confirmed` only by the account owner from his own bank app or statement; the operator confirm route refuses merchant-scope payments and the merchant confirm route refuses any payment that is not the caller's own merchant-scope payment; nothing on this rail auto-confirms → `egypt_full_flow_with_honest_confirmation_states`
- **Ensures:** `C38.E6`: registrations reuse the shared honest states (`VerificationState` starts `unverified`, `RailAccountScope` operator or merchant) and merchant scope is keyed by the caller's tenant id from the session claims, never a body field; all Egypt routes sit behind the default-off feature `fiat` and the Casbin fiat gate (`Resource::Fiat`) with no inline role checks, no new tables, no new configuration keys and no secrets → `registration_starts_unverified_and_selects_by_scope`, `egypt_full_flow_with_honest_confirmation_states`
- **Failure/Rollback:** `C38.F1`: rollback is rebuilding without the feature `fiat` (or never enabling it): the Egypt routes are not mounted, the module is not compiled, registrations and payment records live only in the fiat route state's memory, and no migration or stored data exists to unwind → `egypt_full_flow_with_honest_confirmation_states`
### C40. Gulf alias pack: Aani, Fawran, WAMD and sarie by alias plus reference; bank-terms gate; no QR generation exists (Sohail, 2026-12-30)
- **Path:** `src/gulf_rail.rs`, `src/gulf_rail/tests.rs`, `src/fiat.rs`, `src/fiat/gulf.rs`, `src/api/fiat/gulf_rails.rs`, `src/api/fiat/mod.rs`, `web/app.js`
- **Ensures:** `C40.E1`: all four rails are alias-only details-plus-reference: no public QR generation specification exists for any of them (the Aani merchant tag and QR are issued by the merchant's bank or PSP on enrolment, WAMD's terminal QR is a KNET plan rather than a live service, and the Saudi Unified QR payload is not public), so no Gulf instruction response contains a QR field → `gulf_full_flow_with_bank_terms_gate_and_honest_states`, `gulf_wamd_is_mobile_only_and_kwd_has_three_decimals`
- **Ensures:** `C40.E2`: the bank-terms gate: a registration starts with the account holder's bank merchant terms NOT on file, and building an instruction for that account is refused until the terms are recorded on file through the bank-terms route for the caller's own scope; recording is an explicit attestation by the account holder's own scope, never a switch on someone else's account → `bank_terms_gate_blocks_instructions_until_recorded`, `gulf_full_flow_with_bank_terms_gate_and_honest_states`
- **Ensures:** `C40.E3`: the fee labels are the exact researched sentences per rail, and Aani is shown as UNPRICED, never as free: the Aani platform is fee-free but the merchant's price is set by his bank or payment service provider and no published tariff exists (`priceStatus: unpriced`); WAMD is free inside its published KD 1 to KD 1,000 band; Fawran and sarie carry their researched sender-bank tariffs → `aani_fee_label_is_the_exact_researched_words_and_unpriced`, `gulf_full_flow_with_bank_terms_gate_and_honest_states`
- **Ensures:** `C40.E4`: address forms are per rail and stored exactly as entered: Aani takes a merchant tag, mobile, email or AE IBAN; Fawran takes mobile, alias or QA IBAN (alias rules are set per bank and unpublished as one table, so none is invented); WAMD takes a mobile number only and refuses an IBAN form in words, because a Kuwaiti IBAN transfer is an ordinary bank transfer, not WAMD; sarie takes mobile, national ID or Iqama, email, company unified number or SA IBAN; IBAN check digits are enforced by the `sepa` crate → `address_forms_are_per_rail_and_stored_as_entered`, `iban_shapes_are_per_country_and_check_digits_enforced`
- **Ensures:** `C40.E5`: amounts follow each currency's real scale: the shared europe amount helper allows two fraction digits only, so the pack's amount check is parameterised by the rail's fraction digits, and KWD amounts carry three fraction digits (fils) with minor-unit conversion at the rail's scale → `kwd_amounts_use_three_fraction_digits`, `gulf_wamd_is_mobile_only_and_kwd_has_three_decimals`
- **Ensures:** `C40.E6`: confirmation is the house model unchanged: the shared `RailPaymentState` moves `awaiting` → `claimed` (a payer-submitted reference, a claim and never proof) → `confirmed` only by the account owner from his own bank app or statement; the operator confirm route refuses merchant-scope payments and the merchant confirm route refuses any payment that is not the caller's own merchant-scope payment; nothing on these rails auto-confirms → `gulf_full_flow_with_bank_terms_gate_and_honest_states`
- **Ensures:** `C40.E7`: registrations reuse the shared honest states (`VerificationState` starts `unverified`, `RailAccountScope` operator or merchant) and merchant scope is keyed by the caller's tenant id from the session claims, never a body field; all Gulf routes sit behind the default-off feature `fiat` and the Casbin fiat gate (`Resource::Fiat`) with no inline role checks, no new tables, no new configuration keys and no secrets → `registration_starts_unverified_and_selects_by_scope`, `gulf_full_flow_with_bank_terms_gate_and_honest_states`
- **Failure/Rollback:** `C40.F1`: rollback is rebuilding without the feature `fiat` (or never enabling it): the Gulf routes are not mounted, the module is not compiled, registrations and payment records live only in the fiat route state's memory, and no migration or stored data exists to unwind → `gulf_full_flow_with_bank_terms_gate_and_honest_states`
### C41. Gmail bank-alert channel per merchant: one connection per (tenant, project), scoped matching, per-connection idempotency (Sohail, 2026-12-30)
- **Path:** `src/fiat_gmail.rs`, `src/fiat_gmail/`, `src/db/gmail.rs`, `src/api/fiat/gmail_rails.rs`, `migrations/0023_fiat_gmail.sql`, `migrations/0024_fiat_gmail_alerts.sql`, `migrations/0029_gmail_alerts_per_connection.sql`
- **Ensures:** `C41.E1`: each merchant connects his own Gmail inside his own project scope only (OAuth consent, the single `gmail.readonly` scope, PKCE, single-use state nonce bound to tenant + scope + actor); the operator connects his own mailbox in the tenant scope (the NULL project) and holds read-only oversight of every connection's health fields; token values live only in the secret provider, the database and every response carry references and fingerprints only, and no route lets the operator edit a merchant's connection or allowlist → `gmail_merchant_project_scope_flow_and_isolation`, `gmail_operator_connect_callback_disconnect_flow`, `gmail_allowlist_update_validates_and_canonicalises`, `gmail_callback_with_wrong_scope_grant_is_refused`
- **Ensures:** `C41.E2`: tenant isolation of matching: a connection's alerts are matched only against the open fiat invoices of that connection's own (tenant, project) scope, and confirmation re-pins the same scope in SQL, so an alert from merchant A's mailbox whose payment reference collides with merchant B's open invoice confirms nothing and lands in A's unmatched pile, and the operator's mailbox likewise never confirms a merchant invoice → `merchant_a_alert_with_reference_colliding_with_merchant_b_invoice_never_confirms_b`, `merchant_scope_alert_matches_merchant_invoice`
- **Ensures:** `C41.E3`: alert idempotency is per connection: migration 0029 replaces the 0024 global UNIQUE on `gmail_message_id` with a unique (connection_id, gmail_message_id) anchor, because a Gmail message id is unique only inside its own mailbox; a re-polled message in the same mailbox still records nothing twice, and the same message id in another mailbox records as that mailbox's own alert → `same_message_id_in_two_mailboxes_records_one_alert_per_connection`, `poll_records_verified_and_rejected_and_never_twice`
- **Ensures:** `C41.E4`: fault isolation between connections: the poll cycle services each connected connection independently on the central-config cadence; one connection's failure (dead grant, transport, API status) is recorded on that connection's own row (last_error, and status `broken` when the grant is dead) and never blocks, skips or corrupts another connection's poll → `poll_all_continues_after_one_connection_breaks`
- **Ensures:** `C41.E5`: the operator mailbox keeps its pre-per-merchant behaviour exactly: with no merchant connection, operator-scope invoices are matched from the operator's mailbox through the same trust gate (SPF + DKIM against the connection's own sender allowlist) and the same confirmation path (method `bank_alert_email`), and a merchant with his own connection is matched from his mailbox instead; detection is never confirmation and a rejected or partial alert confirms nothing → `poll_matches_alert_to_invoice_and_confirms_with_bank_alert_evidence`, `poll_sends_partial_evidence_to_review_and_confirms_nothing`, `disconnect_stops_polling_and_matching`
- **Ensures:** `C41.E6`: the whole channel stays behind the default-off feature `fiat-gmail` (routes, poll worker, DB layer, migration tables); Proton Mail is not supported and no code path reads any other mailbox provider → `ci_feature_matrix`
- **Failure/Rollback:** `C41.F1`: rollback is rebuilding without the feature (or never enabling it): the routes are not mounted, the poll worker does not spawn, and migrations 0023/0024/0029's tables sit unused; migration 0029 itself is additive over live data (it widens a uniqueness anchor and deletes no rows), so reverting the merge commit restores the 0024 anchor with every recorded alert intact → `same_message_id_in_two_mailboxes_records_one_alert_per_connection`
