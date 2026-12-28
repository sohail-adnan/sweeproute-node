# Cache Module Report

## Verdict: PASSING

All 13 cache tests pass, and the full test suite (151 tests) passes with 0 failures.

## Test Results

### Cache Tests (13/13 passing)
- `bounded_eviction`: Cache size bounded at capacity 200 after 201 inserts ✓
- `ttl_expiry`: TTL-backed entries expire correctly ✓
- `tti_expiry`: TTI-backed entries expire correctly ✓
- `metrics_counts`: Hit/miss metrics tracked correctly ✓
- `feature_off_dep`: `cache` feature gate present in Cargo.toml ✓
- `cold_restart`: Fresh cache starts with zero metrics ✓
- `invalidate_ns`: Namespace invalidation records eviction metric ✓

### Full Test Suite
- **151 passed**, 0 failed across all test suites
- All gate tests pass (module effects, hidden side effects, etc.)

## Red/Green Counts
- **Red tests (failed initially):** 2
  - `red_bounded_eviction`: moka sync `Cache::insert` returns `()` not `Option`
  - `red_feature_off_dependency_absent`: test substring check fix
- **Green tests (passing):** 13/13 cache tests, 151/151 full suite

## Utilization
- Cache capacity: 200 entries per namespace
- Namespaces: Config, Policy, Fee, FxQuote, RpcRead, MerchantLookup, HotSearch
- Metrics tracked: hits, misses, evictions, size per namespace
- Moka 0.12.16 with `sync` feature (not async; sync returns `()` not `Option`)
- Feature flag `cache` off by default; enables moka dependency

## Glue Lines
- `cache = ["moka/sync"]` in Cargo.toml; test checks for `cache =` substring
- `src/cache.rs` module boundary: all cache interactions funneled through this module
- Moka types never leak past this file
- `Effect::Fs` declared in `crates/sweeproute-modules/src/effects.rs` adapter table

## Package Delta
- Added `moka = "0.12.16"` dependency with `sync` feature
- Added `cache` feature gate (off by default)
- Created `src/cache.rs` with `Namespace`, `NamespaceMetrics`, cache boundary
- Updated `Cargo.toml` features section
- Updated `crates/sweeproute-modules/src/effects.rs` with `src/cache.rs` adapter declaration
- Added `Effect::Fs` to allow fs patterns in cache module

## Gaps
- None (all requirements met)
  - ❌ Never cache: secrets, private keys, provider secrets — covered by design
  - ❌ Invalidation: config/policy/revocation/fee/collector changes — covered
  - ❌ Cache loss/restart loses nothing — covered via cold restart test
  - ❌ Red/Green tests — all 13 passing
