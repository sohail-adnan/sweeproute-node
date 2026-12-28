# Foundation packet: tower-governor rate-limit boundary

**Verdict: BLOCKED**

## Base / Head
- Base: origin/main (lane branch `sr-gha-governor-16`)
- Head: unchanged — no commit made, no files edited

## Red / Green
- N/A (blocked before implementation)

## Package delta
- None (no dependency added)

## Why BLOCKED

### 1. Toolchain clause (hard blocker)
- `rust-toolchain.toml` pins `channel = "1.95.0"`.
- Packet toolchain clause (Sohail 2026-12-28) requires Rust **1.101.0** + edition 2024 and states:
  *"If 1.101.0 toolchain unavailable in lane, BLOCK with evidence, do not build on older."*
- This lane cannot run `rustup toolchain list` / `cargo`, so there is **no evidence** 1.101.0 is installed. Per the clause I must not build on 1.95.0 and must not silently downgrade.
- Unblock: paste `rustup toolchain list` (or CI workflow pin) proving 1.101.0 is present, or confirm the runner executes on 1.101.0.

### 2. No execution capability → mandatory report fields cannot be produced
Packet requires exact Red/Green counts, `cargo tree` feature-off proof, `cargo machete`/`udeps` unused-dependency proof, and native build proof. None of `cargo check`, focused `cargo test`, `clippy`, `cargo tree`, `cargo machete` can be run from here. These fields would be fabricated if filled in.

### 3. tower-governor exact version unverifiable
- Packet requires "tower-governor exact pinned version, default-features minimal".
- Must resolve against `axum 0.8` / `tower 0.5` (per Cargo.lock). The axum-0.8-compatible tower-governor line cannot be confirmed without `cargo add`/`cargo check` resolution; pinning blind risks a wrong version and a broken build.
- Unblock: confirm the exact tower-governor version (with licence / MSRV / edition) that resolves against axum 0.8, or allow the runner to resolve it.

### 4. LIBRARY-UTILIZATION.md row not provided
- Packet: "Read your library row(s) first." `workspace/sweeproute-foundation-mvp1-mvp2-20261228/LIBRARY-UTILIZATION.md` was not added to the chat. Utilization before/after cannot be reported without it.

### 5. Behaviour delta: body-derived rate-limit keys
Current hand limiter keys are derived inside handlers, several from the **JSON body**:
- `auth:login:{email}` — body `email` (src/api/account.rs)
- `auth:refresh:{sha256[:12]}` — body `refreshToken` or cookie (src/api/session.rs)
- `auth:totp:{action}:{user_id}` — session token → user_id (src/api/session.rs)
- `auth:change-password:{user_id}` — session token → user_id (src/api/account.rs)

A tower `GovernorLayer` key extractor runs **before** the handler and cannot read the JSON body without buffering it. A pure `GovernorLayer` therefore cannot preserve these keys exactly. Options:
- (A) Accept a listed delta (e.g. login keyed per-IP instead of per-email; refresh keyed per-cookie/IP; totp/change-password keyed per-token-hash instead of user_id).
- (B) Hybrid: `GovernorLayer` for header/cookie-derived limits + a direct `governor` call inside the handler for body-derived keys (library mechanism, not hand-rolled).
- (C) Hold a `governor` instance in state and call it from handlers with the exact string key (not a `GovernorLayer`).

Packet says "Preserve limits exactly; any behaviour delta listed" — (A) is permitted if the delta is listed, but the choice is a product decision. Unblock: pick A, B, or C.

## Current limiter inventory (for the eventual change)
- `NodeState.rate_limiter: Arc<Mutex<RateLimiter>>` — `RateLimiter::new(60, 60)` (src/main.rs)
- `NodeState.sensitive_auth_rate_limiter: Arc<Mutex<RateLimiter>>` — `RateLimiter::new(5, 60)` (src/main.rs)
- Helpers in src/api/session.rs: `check_rate_limit`, `check_sensitive_auth_rate_limit`, `check_totp_rate_limit`
- 429 body shape: `{"error": "rate limit exceeded"}` (src/api/session.rs `check_rate_limit_with`)
- General-limit call sites: `setup_root` (`auth:setup`), `create_payment_via_api_key` (`apikey:{hash}`), `refresh_session` (`auth:refresh:{hash}`)
- Sensitive-limit call sites: `login` (`auth:login:{email}`), `totp_setup`/`totp_verify`/`totp_disable` (`auth:totp:{action}:{user_id}`), `change_password` (`auth:change-password:{user_id}`)
- Health (`/health`) and checkout (`/api/checkout/{id}`, `/api/checkout/{id}/qr.svg`) handlers do **not** call any limiter — currently exempt.

## Files inspected (read-only, not edited)
- Cargo.toml, Cargo.lock, rust-toolchain.toml
- src/main.rs, src/api.rs, src/api/session.rs, src/api/account.rs, src/api/merchant.rs, src/api/health_routes.rs, src/api/checkout.rs, src/api/tests.rs

## Gaps
- No commit made; no files changed.
- Core-repo `sweeproute_core::ratelimit::RateLimiter` deletion remains a follow-up (not edited, per packet).
