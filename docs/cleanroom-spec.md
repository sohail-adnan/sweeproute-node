# SweepRoute Clean-Room Functional Specification (v1)

Derived strictly from public documentation and original non-custodial architecture.
No proprietary binaries, source code, copy, or brand assets from any third party are used.

## 1. v1 Chain & Asset Scope
- **Base Mainnet (8453) / Base Sepolia (84532):** USDC (6 dec), USDbC (6 dec), USDT (6 dec), native ETH (optional Chainlink feed)
- **BNB Smart Chain (56) / BSC Testnet (97):** USDT (18 dec BEP-20), USDC (18 dec BEP-20), FDUSD (18 dec BEP-20), native BNB (optional Chainlink feed)
- **Deferred (post-v1):** Fiat/card onramps, cross-chain bridges, Tron, Ethereum L1, Polygon, Bitcoin mobile app.

## 2. Two-Tier Non-Custodial Fee Model (`SweepFactory.sol`)
- **Platform fee (default launch):** `$1.00 USDT/USDC + 1.0%` (`flatFeeUsdMicros = 1_000_000`, `feeBps = 100`)
- **Immutable on-chain guardrails:**
  - `MAX_PLATFORM_FLAT_USD_MICROS = 1_000_000` (`$1.00`)
  - `MAX_PLATFORM_FEE_BPS = 100` (`1.00%`)
  - `MAX_OPERATOR_FEE_BPS = 1_500` (`15.00%`)
  - `platformFeeCollector` is `immutable`
- **Cloud-admin tunable discounts (zero gas per change):**
  - Signed **EIP-712 `FeePolicy`** (`chainId`, `operatorCollector`, `recipient`, `flatFeeUsdMicros`, `feeBps`, `operatorFeeBps`, `nonce`, `validUntil`) verified against `feePolicySigner`.
  - If no cloud signature is supplied (e.g., all clouds unreachable), sweeps execute **permissionlessly** using the anchored on-chain defaults.
- **Dust safety:** If `totalFee >= grossAmount`, fee caps at `grossAmount` (or skips when `minNetAmount > 0`).

## 3. Unified Merchant & Operator Mode (`sweeproute-node`)
- Single container (`s6-overlay` PID 1): Rust API (`axum` + `alloy` + `sqlx` + `rust-embed` SPA), PostgreSQL (`/data/pg`), Valkey (BSD Redis fork).
- Multi-tenant `tenant_id` isolation supporting standalone Merchant, Operator (onboarding sub-merchants), or both.
- RBAC roles: `Root`, `OperatorAdmin`, `MerchantAdmin`, `ProjectLead`, `Viewer`.
- Self-hosted TOTP 2FA on all wallet, API-key, webhook, and fee-config actions.
- Checkout state machine: `PENDING -> SCANNING -> CONFIRMING -> COMPLETE | EXPIRED | CANCELLED`.
- `SmartSweep` per-project settings: `address_activation_balance`, `min_sweep_amount`, `max_sweep_wait`, manual sweep trigger, batch `sweepMany()`, Gas Station wallet (gas only).
- Fee status display: `Planned -> Pending -> Live` (on-chain contract state is truth).
- "Customer Pays Fee" vs. "Merchant Absorbs" toggle at project level.

## 4. Multi-Cloud Redundancy (`sweeproute-cloud`)
- Same pure-Rust core deployed behind thin adapters: Cloudflare Workers -> AWS Lambda -> Azure Functions.
- Node maintains prioritized failover list with graceful offline grace period while on-chain sweeping remains permissionless.
