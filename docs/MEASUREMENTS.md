# Node measurements (SR-OPT-01, SR-MISS-05)

Measured 2026-12-27 on the Muse build machine at node main `7652a37`
plus the paired core pin `9e53c5e`, release profile as in `Cargo.toml`
(`opt-level = "s"`, fat LTO, one codegen unit, `panic = "abort"`,
stripped), host target (not the musl container target).

| Measure | Value |
|---|---|
| Binary, all default modules | 4,838,304 bytes |
| Binary, `--no-default-features` | 4,491,048 bytes |
| Minimal saving | 347,256 bytes, 7.18 percent |
| Release build time, all modules, cold target | 4 minutes 2 seconds |
| Release build time, minimal, warm dependencies | 1 minute 14 seconds |
| Start to fail-closed exit without `DATABASE_URL` | 3.1 to 3.9 ms over three runs |
| Peak resident memory in that fail-closed run | 11,612 KiB |
| Lockfile packages | 292 |
| Duplicate package names in lockfile | 23, mostly platform and transitive crypto versions |
| Tracked files | 81 |
| Tracked lines, all files | 21,183 |
| Line coverage in CI at main `7652a37` | 43.13 percent of 7,720 lines |
| Coverage floor in CI | 40 percent, raised from 30 percent |

Honest gaps in this table:

- The container image size and digest are not measured here because no
  Docker daemon was available on the measuring machine. The image also
  carries PostgreSQL and Debian slim, so the binary number alone does
  not prove the lean image claim.
- Startup and memory are measured only to the fail-closed exit, because
  no local PostgreSQL was available. A serving-process resident memory
  and time-to-health number still needs a measured run against a real
  database, ideally on the testnet node.
- Money-path coverage is uneven. At the same main, `api/terms.rs` was
  100 percent and `auth.rs` 94.16 percent, but `db/sweeps.rs` was
  0 percent and `api/sweep.rs` 6.01 percent under unit coverage, because
  sweep lifecycle proof lives in database-backed and live testnet proof.
  Raising the global floor does not by itself close that gap.
- No direct dependency is unused. Every direct dependency in
  `Cargo.toml` is referenced from Rust code, and every script in
  `scripts/` is referenced from CI, docs or contracts, so this slice
  deletes none of them. The 23 duplicate lockfile names are transitive
  or platform-specific and cannot be trimmed without upstream upgrades.
