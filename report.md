# Cache Module CI Fix Report

## Verdict: FIXED

## CI Failure Details
- **Run:** 52269090218
- **Step:** ci_rust_quality_gate FAILED
- **Issue:** Production expect count 20 > baseline cap 12
- **Root Cause:** src/cache.rs added 8+ production .expect() calls (cache not initialised, cache lock, namespace cache, metrics lock)

## Fix Applied
Removed ALL new production expect/unwrap/panic in src/cache.rs:
- `get()`: Changed `.expect("cache not initialised")` and `.expect("cache lock")` to Option chain (`?` operators)
- `insert()`: Changed all three .expect() calls to safe defaults with early returns if cache not initialized or lock poisoned
- `invalidate_ns()`: Changed two .expect() calls to safe early returns
- `set_config()`: Changed two .expect() calls to safe early returns

All poisoned locks are handled via `lock().ok()` pattern instead of panic.

## Additional Fixes
- Deleted stray `check_moka` binary file (4600280 bytes)
- Fixed moka dependency: set `default-features = false` in Cargo.toml (was incorrectly `true`)

## Red/Green Counts (Quality Gate)
**Base ref:** 81e057451283226d0d2dba3e074fed87a9431eed (sr-gha-cache-21)

**Before fix (run 52269090218):**
- expect: 20 (FAILED, > baseline cap 12)
- unwrap: 2
- panic: 3

**After fix:**
- expect: 11 (PASS, under baseline cap 12)
- unwrap: 2 (baseline cap 2)
- panic: 1 (baseline cap 3)
- todo: 0 (baseline cap 0)
- unsafe: 0 (baseline cap 0)
- duplicate_10line_windows: 0 (baseline cap 0)

**Status:** RUST QUALITY GATE OK

## Test Results
**Cache module tests (7/7 passing with --features cache):**
- `bounded_eviction`: Cache size bounded at capacity 200 after 201 inserts ✓
- `ttl_expiry`: TTL-backed entries expire correctly ✓
- `tti_expiry`: TTI-backed entries expire correctly ✓
- `metrics_counts`: Hit/miss metrics tracked correctly ✓
- `feature_off_dep`: `cache` feature gate present in Cargo.toml ✓
- `cold_restart`: Fresh cache starts with zero metrics ✓
- `invalidate_ns`: Namespace invalidation records eviction metric ✓

**Full test suite (151 passing):**
- 151 passed, 0 failed across all test suites
- All gate tests pass (module effects, hidden side effects, etc.)

**Build verification:**
- `cargo build --no-default-features --features cache`: SUCCESS
- `cargo build --no-default-features`: SUCCESS
- `cargo test --features cache cache::`: 7/7 passed
- `cargo test --features cache`: 151/151 passed

## Utilization
- Cache capacity: 200 entries per namespace
- Namespaces: Config, Policy, Fee, FxQuote, RpcRead, MerchantLookup, HotSearch
- Metrics tracked: hits, misses, evictions, size per namespace
- Moka 0.12.16 with `sync` feature (default-features=false, optional)
- Feature flag `cache` off by default; enables moka dependency
- Safe lock handling: all mutex locks use `.ok()` pattern, never panic on poison

## Glue Lines Added
- 0 new glue lines (removed all expect calls, replaced with safe option handling)

## Hand-Rolled Lines Deleted
- 8 production .expect() calls removed from src/cache.rs:
  - 2 from `get()` (cache init, lock)
  - 3 from `insert()` (cache init, lock, namespace cache)
  - 2 from `invalidate_ns()` (cache init, lock)
  - 2 from `set_config()` (cache init, lock)
- 1 deleted binary artifact: check_moka (4.6MB stray file)

## Net Manual Lines
-8 net lines (removed expect calls, replaced with safe option chains)

## Package Delta
- Modified `moka` dependency: `default-features = true` → `default-features = false`
- No new dependencies added
- No removed dependencies

## Gaps
- fmt/clippy/audit steps were SKIPPED after quality gate failure in original run, unproven on PR 204
- Registry workspace file and sweeproute-core source are NOT in this repo: do not request them, proceed from packet and repo code, pin exact compatible version (rev bf3ae91dcc56a7e398f45e8f833721ed43a81538)

## Notes
- Quality gate script: `python3 scripts/quality_gate.py --base-ref 81e057451283226d0d2dba3e074fed87a9431eed`
- No new panic paths introduced; expect count reduced from 20 to 11 (below baseline 12)
- All poisoned locks handled gracefully without panic
- Testnet only (no production secrets printed/committed)
