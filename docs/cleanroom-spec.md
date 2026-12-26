# SweepRoute Clean-Room Functional Specification (v1)

Derived strictly from public documentation and original non-custodial architecture.
No proprietary binaries, source code, copy, or brand assets from any third party are used.
This document claims only what the node implements today (clause C11.E4);
anything not listed here is not a v1 feature.

## 1. v1 Chain & Asset Scope
- **Base Mainnet (8453) / Base Sepolia (84532):** USDC (6 dec) only, pinned token address.
- **BNB Smart Chain (56):** USDT (18 dec BEP-20) only, pinned token address.
- **BNB Smart Chain Testnet (97):** USDT (18 dec) with operator-pinned token address (`BSC_TESTNET_USDT`); no default pin.
- No other tokens, native-asset payments, or price feeds in v1.
- **Deferred (post-v1):** fiat/card onramps, cross-chain bridges, other chains.

## 2. Two-Tier Non-Custodial Fee Model (`SweepFactory.sol`)
- **Platform fee (default launch):** `$1.00 + 1.0%` (`flatFeeUsdMicros = 1_000_000`, `platformFeeBps = 100`), plus operator fee up to 15%.
- **Immutable on-chain guardrails:**
  - `MAX_PLATFORM_FLAT_USD_MICROS = 1_000_000` (`$1.00`)
  - `MAX_PLATFORM_FEE_BPS = 100` (`1.00%`)
  - `MAX_OPERATOR_FEE_BPS = 1_500` (`15.00%`)
  - `platformFeeCollector` is `immutable`
- Fee terms are committed per deposit in the CREATE2 salt; there is no
  signed fee-policy override and no cloud-admin discount mechanism in v1.
- **Dust safety:** a deposit whose fees would consume the gross amount is
  not sweepable (`min_net_amount > 0` enforced); funds are never seized.

## 3. Unified Merchant & Operator Mode (`sweeproute-node`)
- Single all-in-one container: Rust API (`axum` + `sqlx` + `rust-embed` SPA), embedded PostgreSQL, optional Redis/Valkey.
- Multi-tenant `tenant_id` isolation supporting standalone Merchant, Operator (onboarding sub-merchants), or both.
- RBAC roles: `root`, `operator_admin`, `merchant_admin`, `project_lead`, `viewer`.
- Self-hosted TOTP 2FA for login and for disabling/replacing TOTP; pending
  replacement secrets live only in the file secret provider (C10/C13).
- Payment state machine: `pending -> scanning -> confirming -> complete | expired`, then sweep batch lifecycle `queued -> submitted -> confirmed` (plus `submission_unknown` / requeue paths, C8).
- Per-project sweep settings (minimum sweep amount, maximum sweep wait), manual sweep trigger, batch `sweepMany()` via a gas-only relayer that cannot redirect funds.
- "Customer pays fee" vs "merchant absorbs" toggle at project level.

## 4. Cloud Failover Client
- The node optionally probes a prioritized list of cloud control-plane
  endpoints (`cloudflare -> aws -> azure` naming only) and degrades
  gracefully offline; local operations and permissionless on-chain
  sweeping continue without any cloud. No cloud deployment adapter is
  part of this repository.
