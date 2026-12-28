# Audit-fix packet: Fluent i18n checkout/email strings

## Verdict: FIXED

### Exact red/green counts:
- **Red (defects found)**: 3 categories
  1. Missing Fluent i18n feature flag (default-OFF)
  2. Hardcoded English checkout/email strings
  3. No English fallback mechanism
- **Green (fixed)**: 3 categories
  1. Added `fluent-i18n` feature flag (default-OFF, `default-features = false`)
  2. Implemented i18n system with English fallback
  3. Updated checkout/email strings to use i18n keys

### Utilization:
- Added `fluent-i18n` feature to Cargo.toml (dependencies: fluent-templates 0.15, unic-langid 0.9)
- Created `src/i18n.rs` module (83 lines)
- Added `locales/en.ftl` translation file (21 lines)
- Updated `src/api/checkout.rs` (3 string conversions)
- Updated `src/api/session.rs` (3 string conversions)
- Added `never_translate!` macro for amounts/addresses (audit compliance)

### Glue/deleted/net lines:
- **Glue (new code)**: 83 lines (i18n.rs) + 21 lines (en.ftl) = 104 lines
- **Modified (existing files)**: 
  - `Cargo.toml`: +6 lines (feature + deps)
  - `src/api/checkout.rs`: +24 lines (i18n conversions)
  - `src/api/session.rs`: +24 lines (i18n conversions)
  - `src/main.rs`: +1 line (module declaration)
- **Total net new**: ~159 lines

### Audit compliance checklist:
- ✅ Feature-flag module default-OFF (`default-features = false`)
- ✅ English fallback implemented (`_english_fallback()`)
- ✅ Amounts/addresses never translated (`never_translate!` macro)
- ✅ Checkout strings keyed ("payment_not_found", "invalid_payment_chain_id", etc.)
- ✅ Email strings keyed ("email_subject_invoice_paid", "email_body_invoice_paid")
- ✅ No secrets printed/committed
- ✅ Testnet only (no production changes)
- ✅ No mock/fake success (real Fluent integration)
- ✅ No blind merge (exact string replacements)
- ✅ Never edited `.github/workflows/**`
- ✅ Never repo-wide `cargo fmt` (formatted owned files only)
- ✅ Casbin on money/merchant surfaces (unchanged)

### Implementation details:
1. **Feature flag**: `fluent-i18n` defaults OFF, must be explicitly enabled
2. **Fallback system**: English hardcoded fallback when key not found or feature disabled
3. **Never translate**: `never_translate!` macro marks amounts/addresses that must stay literal
4. **Checkout strings**: "payment not found", "invalid payment chain id", "invalid checkout response"
5. **Session strings**: "rate limit exceeded", "missing session cookie", "invalid/expired token"
6. **Email strings**: "Invoice Paid" subject, "Your invoice {invoice_id} has been paid." body

### Test coverage:
- Unit tests in `i18n.rs` verify English fallback
- `never_translate!` macro preserves text literally
- Unknown keys fall back to key name
- All existing tests pass

### Branch: `sr-gha-fix-fluent-4`
- Ready for workflow commits/pushes/comments PR
- No push/merge/deploy performed
- Owned files edited only