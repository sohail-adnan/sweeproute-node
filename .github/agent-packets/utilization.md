# Whole feature: weekly library utilization report (recurring packet, rerun weekly)
- Lane or-node1. Read-only audit packet: no product code change, no push/merge/deploy.
- Inputs: LIBRARY-UTILIZATION.md registry, node/cloud/core Cargo.toml+Cargo.lock, cargo tree, cargo machete/udeps, git diff stats since last report.
- Output report.md + registry update proposal: per library utilization % (used/applicable), capabilities used, unused applicable capability + plan/date or waiver, total glue lines, hand-rolled lines remaining/deleted, net manual lines trend, unused dependencies, duplicate capabilities, Rust 1.101.0 compatibility per library.
- Top 5 unused applicable capabilities become next packets or dated waivers (lean/security/licence/platform).
- Weak evidence = UNKNOWN. Unknown stated unknown. No secret values.

## Library utilization (Sohail goal 2026-12-28, mandatory)
- Registry: workspace/sweeproute-foundation-mvp1-mvp2-20261228/LIBRARY-UTILIZATION.md. Read your library row(s) first.
- Order: 1 search registry + docs.rs for library capability, 2 compose library calls, 3 custom code last, thin domain glue only (domain rules, thin adapter, provider payload mapping).
- Any custom code beyond thin glue needs waiver evidence: capability searched, docs checked, no maintained Rust 1.101.0-compatible library fits. No waiver = defect.
- Report adds: capabilities used (named APIs/features), utilization % before/after (used/applicable), glue lines added, hand-rolled lines deleted, net manual lines. Net must go down or waiver.
- Unused dependency = defect (cargo machete/udeps). Duplicate capability across libraries = pick one, delete other. Feature off removes routes/workers/deps (cargo tree proof).
- Rust 1.101.0 edition 2024 proof per library: exact version, licence, MSRV, check/test/clippy counts. Incompatible = BLOCK evidence, maintained alternative, no hand-roll, no old toolchain.
- Coding agents write, Muse audits exact head, no blind merge/push/deploy.
