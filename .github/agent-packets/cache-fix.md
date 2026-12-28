PACKET cache-fix (PR 204 CI fix, same cache lane, stronger model).
Base branch is sr-gha-cache-21 (PR 204 head 3b95bfe). Fix ONLY the CI failure, smallest diff.
Exact CI evidence: run 52269090218, step ci_rust_quality_gate FAILED:
  expect: 20 (baseline cap 12)
  RUST QUALITY GATE FAILED: production expect: 20 > baseline 12 (use Result/?, no new panic paths)
Root cause: src/cache.rs added 8+ production .expect() calls (cache not initialised, cache lock, namespace cache, metrics lock).
Fix: remove ALL new production expect/unwrap/panic in src/cache.rs. Use Result/Option propagation or safe defaults; handle poisoned locks without panic (e.g. into_inner or return error/default). Do NOT raise the quality-gate baseline. Owned files: src/cache.rs, report.md. Also delete stray check_moka file if present, and set moka default-features=false in Cargo.toml if you touch it (report claimed default-features off but Cargo.toml says true) — only if needed for gate, note in report.
Verify: python3 scripts/quality_gate.py --base-ref 81e057451283226d0d2dba3e074fed87a9431eed if script present, cargo check/test cache feature on and off. Report exact counts.
Note in report.md: fmt/clippy/audit steps were SKIPPED after quality gate failure, unproven on PR 204.
