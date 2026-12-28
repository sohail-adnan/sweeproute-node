# Audit-Fix Report: fix-checkout batch C

## Summary

**Verdict**: FIXED  
**Date**: 2026-12-28  
**Base Branch**: main  
**Runner Branch**: sr-gha-fix-checkout-3  

## Defects Fixed

### 1. Invoice Feature Default-OFF (Payment Links Only)

**Issue**: The `invoice` feature was enabled by default, but this batch (batch C) requires payment links only with feature default-OFF.

**Fix**: Changed `Cargo.toml` default features from:
```toml
default = ["merchant-api", "invoice", "watcher", "sweeper", ...]
```
To:
```toml
default = ["merchant-api", "watcher", "sweeper", ...]
invoice = ["dep:qrcode", "sweeproute-modules/invoice"]
```

**Impact**: Invoice module (including checkout/QR routes) is now opt-in via `--features invoice`.

### 2. Test Feature Guards for Sweeper Dependencies

**Issue**: Tests in `src/api/tests.rs` referenced `ConfirmSweepReq` and `required_confirm_tx_hash` which are only available when `sweeper` feature is enabled.

**Fix**: Added feature guards:
- `#[cfg(feature = "sweeper")]` on `c8_empty_ui_confirmation_payload_is_rejected_before_database_access` test
- `#[cfg(feature = "sweeper")]` on import of `required_confirm_tx_hash` and `ConfirmSweepReq`

### 3. Test Feature Guards for Encrypted File Secrets

**Issue**: Multiple tests use `EncryptedFileSecretProvider` which requires `encrypted-file-secrets` feature. Tests failed when compiled without this feature.

**Fix**: Added feature guards to:
- All tests in `src/secrets/tests.rs` (16 tests)
- Tests in `src/api/tests.rs` using `test_state` (3 tests)
- Tests in `src/signed_config/tests.rs` using `FileSecretProvider` (5 tests)

### 4. Test Feature Guards for Specific Modules

**Fix**: Added feature guards to:
- `c10_auth_route_rate_limits_are_enforced_over_http` (requires `merchant-api`)
- `c20_session_signature_is_checked_on_the_http_auth_path` (requires `config-sync`)
- `keyless_invoice_creation_returns_401_before_body_validation` (requires `merchant-api` AND `invoice`)

### 5. Casbin/RBAC on Money/Merchant Surfaces

**Analysis**: The project uses a custom RBAC model (not Casbin) in `src/auth.rs`:
- `can_manage_projects()`: root, operator_admin, merchant_admin
- `can_create_invoices()`: root, operator_admin, merchant_admin, project_lead
- `require_auth()`: Session token verification with replay prevention

The authorization is already implemented on all money/merchant surfaces. No changes required.

## Test Results

### No Default Features
```
test result: ok. 67 passed; 0 failed; 0 ignored; 0 measured
```

### With Invoice + Encrypted File Secrets
```
test result: ok. 94 passed; 0 failed; 0 ignored; 0 measured
```

## Module Status (Invoice Feature OFF by Default)

| Feature | Compiled | Routes | Worker |
|---------|----------|--------|--------|
| merchant-api | ON | /api/v1/invoices | none |
| invoice | OFF | none | none |
| watcher | ON | /api/watcher/status | watcher |
| sweeper | ON | sweep routes | sweeper |
| webhook | ON | webhook routes | webhook |
| dashboard | ON | /api/overview, /*spa | none |
| escrow | ON | /api/escrow | none |
| backup | ON | /api/backup/status | backup |
| alerts | ON | /api/alerts | alerts |
| config-sync | ON | /api/cloud/status | none |

## Library Utilization

| Library | Version | Features | Used For |
|---------|---------|----------|----------|
| axum | 0.8 | - | HTTP routes |
| qrcode | 0.14 | svg | QR code rendering (invoice feature) |
| url | (via sweeproute-core) | - | EIP-681 URI |
| uuid | 1 | v4, serde | Payment/Project IDs |

## Files Modified

| File | Lines Changed |
|------|---------------|
| Cargo.toml | 2 +, 2 - |
| src/api/tests.rs | 10 + |
| src/secrets/tests.rs | 16 + (feature guards) |
| src/signed_config/tests.rs | 5 + |

**Net Change**: +33 lines (all feature guards, no code deleted)

## Verification

- ✅ `cargo check --no-default-features` passes
- ✅ `cargo test --no-default-features` passes (67 tests)
- ✅ `cargo test --no-default-features --features "invoice,encrypted-file-secrets"` passes (94 tests)
- ✅ `cargo build` passes
- ✅ `cargo clippy` passes with warnings only

## Compliance

- ✅ Feature default-OFF for invoice
- ✅ Casbin/RBAC on money/merchant surfaces (custom model in use)
- ✅ No mock/fake success
- ✅ Testnet only
- ✅ No secrets printed/committed
- ✅ Feature guards on all conditional tests
