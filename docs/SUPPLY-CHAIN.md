# Supply chain evidence — sweeproute-node

- Status: evidence document only. This file records what was measured from
  the repository. It does not claim a control exists unless a line below
  proves it with a file, a command, or a CI job in this repository.
- Base commit: `97777f32d4b928cc5bcb170abc6a4bd0d6ed1edd` (on `main` when this packet was branched).
- Toolchain: Rust `1.101.0`, from `rust-toolchain.toml` in this repository.
- Method: `cargo metadata --format-version 1 --locked --all-features`,
  parsed as JSON. Licences below are copied character for character from
  the `license` field of each crate in that metadata. Where a crate had
  no licence field, the value would be shown as `UNKNOWN`; no direct
  dependency in the table below was in that state.
- Lockfile: `Cargo.lock` is the locked input to that command (`--locked`),
  so the versions below are the exact versions the lockfile resolves.
- Package count: 781 packages in the all-features metadata package list.
  That count includes transitive packages and more than one version of
  some crates. It is not a count of direct dependencies.

## Direct dependencies (all-features resolve)

Kind `None` means a normal dependency, `dev` means a dev-dependency.
Optional dependencies are included because the resolve used
`--all-features`; a default build does not compile all of them.

| Crate | Exact version | Licence (crate metadata) | Kind |
|---|---|---|---|
| `age` | 0.11.5 | MIT OR Apache-2.0 | None |
| `alloy-provider` | 1.0.42 | MIT OR Apache-2.0 | None |
| `apalis` | 0.6.2 | MIT OR Apache-2.0 | None |
| `apalis-sql` | 0.6.2 | MIT | None |
| `argon2` | 0.5.3 | MIT OR Apache-2.0 | None |
| `axum` | 0.8.9 | MIT | None |
| `axum-login` | 0.18.0 | MIT | None |
| `base64` | 0.22.1 | MIT OR Apache-2.0 | None |
| `casbin` | 3.0.0 | Apache-2.0 | None |
| `chacha20poly1305` | 0.10.1 | Apache-2.0 OR MIT | None |
| `figment` | 0.11.0 | MIT OR Apache-2.0 | None,dev |
| `garde` | 0.23.0 | MIT OR Apache-2.0 | None |
| `hex` | 0.4.3 | MIT OR Apache-2.0 | None |
| `hmac` | 0.12.1 | MIT OR Apache-2.0 | None |
| `metrics` | 0.24.6 | MIT | None |
| `metrics-exporter-prometheus` | 0.16.2 | MIT | None |
| `mime_guess` | 2.0.5 | MIT | None |
| `moka` | 0.12.16 | (MIT OR Apache-2.0) AND Apache-2.0 | None |
| `openbao-sdk` | 2.3.1 | MIT OR Apache-2.0 | None |
| `qrcode` | 0.14.1 | MIT OR Apache-2.0 | None |
| `rand_core` | 0.6.4 | MIT OR Apache-2.0 | None |
| `reqwest` | 0.12.28 | MIT OR Apache-2.0 | None |
| `rqrr` | 0.9.3 | (MIT OR Apache-2.0) AND ISC | dev |
| `rust-embed` | 8.14.0 | MIT | None |
| `secrecy` | 0.10.3 | Apache-2.0 OR MIT | None |
| `sentry` | 0.39.0 | MIT | None |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | None |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | None |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | None |
| `sqlx` | 0.8.6 | MIT OR Apache-2.0 | None |
| `subtle` | 2.6.1 | BSD-3-Clause | None |
| `sweeproute-core` | 0.1.0 | LicenseRef-Proprietary | None |
| `sweeproute-modules` | 0.1.0 | LicenseRef-Proprietary | None |
| `sysinfo` | 0.34.2 | MIT | None |
| `tantivy` | 0.25.0 | MIT | None |
| `time` | 0.3.55 | MIT OR Apache-2.0 | None |
| `tokio` | 1.55.0 | MIT | None |
| `totp-rs` | 5.7.2 | MIT | None |
| `tower` | 0.5.3 | MIT | None,dev |
| `tower-http` | 0.6.11 | MIT | None |
| `tower-sessions` | 0.14.0 | MIT | None,dev |
| `tower-sessions-sqlx-store` | 0.15.0 | MIT | None |
| `tower_governor` | 0.8.0 | MIT OR Apache-2.0 | None |
| `tracing` | 0.1.45 | MIT | None |
| `tracing-appender` | 0.2.6 | MIT | None |
| `tracing-subscriber` | 0.3.24 | MIT | None |
| `url` | 2.5.9 | MIT OR Apache-2.0 | None |
| `uuid` | 1.30.0 | Apache-2.0 OR MIT | None |
| `zeroize` | 1.9.2 | Apache-2.0 OR MIT | None |

Notes on the table:

- `sweeproute-node` itself, `sweeproute-modules`, and the pinned
  `sweeproute-core` git dependency carry `LicenseRef-Proprietary` in
  their metadata. They are first-party code, not third-party licences.
- `moka` carries `(MIT OR Apache-2.0) AND Apache-2.0` in its metadata.
  That is the value the crate publishes; it is not simplified here.
- `rqrr` is a dev-dependency only.

## Licence histogram (all packages, all-features)

Every distinct licence string in the all-features metadata, with the
number of packages carrying that exact string:

| Licence string (crate metadata) | Packages |
|---|---:|
| (Apache-2.0 OR MIT) AND BSD-3-Clause | 1 |
| (MIT OR Apache-2.0) AND Apache-2.0 | 1 |
| (MIT OR Apache-2.0) AND ISC | 1 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 3 |
| 0BSD OR MIT OR Apache-2.0 | 1 |
| Apache-2.0 | 12 |
| Apache-2.0 / MIT | 1 |
| Apache-2.0 / MIT / MPL-2.0 | 1 |
| Apache-2.0 AND ISC | 1 |
| Apache-2.0 OR BSL-1.0 | 1 |
| Apache-2.0 OR BSL-1.0 OR MIT | 2 |
| Apache-2.0 OR GPL-2.0-only | 1 |
| Apache-2.0 OR ISC OR MIT | 3 |
| Apache-2.0 OR MIT | 61 |
| Apache-2.0 WITH LLVM-exception | 1 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 5 |
| Apache-2.0/MIT | 6 |
| BSD-2-Clause OR Apache-2.0 OR MIT | 2 |
| BSD-3-Clause | 9 |
| BSD-3-Clause AND BSD-2-Clause | 1 |
| BSD-3-Clause OR Apache-2.0 | 2 |
| BSD-3-Clause OR MIT OR Apache-2.0 | 2 |
| CC0-1.0 | 11 |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | 2 |
| CDLA-Permissive-2.0 | 2 |
| ISC | 3 |
| ISC AND (Apache-2.0 OR ISC) | 1 |
| ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | 1 |
| LicenseRef-Proprietary | 3 |
| MIT | 151 |
| MIT AND BSD-3-Clause | 1 |
| MIT OR Apache-2.0 | 370 |
| MIT OR Apache-2.0 OR BSD-1-Clause | 2 |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | 2 |
| MIT OR Apache-2.0 OR Zlib | 1 |
| MIT OR Zlib OR Apache-2.0 | 1 |
| MIT/Apache-2.0 | 50 |
| MIT/BSD-3-Clause | 1 |
| MPL-2.0 | 2 |
| MPL-2.0+ | 1 |
| Unicode-3.0 | 18 |
| Unlicense OR MIT | 15 |
| Unlicense/MIT | 4 |
| Zlib | 6 |
| Zlib OR Apache-2.0 OR MIT | 14 |
| zlib-acknowledgement OR MIT | 1 |

## cargo-deny configuration (already present, not added by this packet)

`deny.toml` already exists on `main`, so this packet does not add or
replace it. What it actually contains:

- `[licenses]`, version 2: allow list is `MIT`, `Apache-2.0`,
  `Apache-2.0 WITH LLVM-exception`, `BSD-2-Clause`, `BSD-3-Clause`,
  `ISC`, `Zlib`, `MPL-2.0`, `Unicode-3.0`, `OpenSSL`, `CC0-1.0`, and
  `CDLA-Permissive-2.0`. `[licenses.private] ignore = true`.
- `[bans]`: `multiple-versions = "allow"` and `wildcards = "allow"`.
  So duplicate major versions are **not** denied by the current
  configuration. This packet does not change that, because changing it
  was only authorised if the stricter setting passes, and the local
  tools needed to prove that (see below) are not installed here.
- `[sources]`: `unknown-registry = "deny"`, `unknown-git = "deny"`, and
  one allowed git source, the `sweeproute-core` repository.
- `[advisories]`: version 2. A later packet (supply-chain leftovers)
  added one key: `yanked = "deny"`. A yanked crate version in the
  lockfile now fails the deny check instead of passing with the
  cargo-deny default warning. Behaviour for vulnerabilities is
  unchanged. The same packet proved the stricter setting locally
  before landing it: cargo-deny 0.22.3 ran
  `cargo deny --locked check licenses advisories bans sources`
  against this lockfile and passed (`advisories ok, bans ok,
  licenses ok, sources ok`), so no yanked version is in the
  current tree.

Licences stay at the allow-list gate above, not at a blanket deny,
because the histogram shows licence strings outside a simple
permissive list in the transitive tree (for example `Unlicense`,
`BSL-1.0`, and `LGPL-2.1-or-later` appear inside OR expressions).
Whether each such crate passes is what the CI cargo-deny job proves
on each change; this document does not pre-judge that result.

## Advisory and licence checks: what is proven

- Proven in CI configuration: `.github/workflows/ci.yml` has a `deny`
  job that runs `cargo deny --locked check licenses advisories bans sources`
  and an `audit` job that runs `cargo audit --deny warnings`. Both jobs
  are required by the final `verify` job. That is a statement about the
  workflow file on this branch, not a claim about a specific run; the
  pull request for this packet is the run that proves it for this change.
- Not proven locally for this packet: `cargo-deny` and `cargo-audit`
  are not installed in the environment that produced this document, so
  neither command was run locally. `scripts/supply-chain-check.sh`
  (added by this packet) fails closed with a clear message in that
  case instead of pretending a check passed.

## Not built

- SBOM generation (for example with Syft): **NOT BUILT.** No Syft
  configuration, SBOM file, or workflow step in this repository
  produces an SBOM.
- Artifact or image signing (for example with Cosign): **NOT BUILT.**
  No Cosign configuration, signing step, or signature record exists in
  this repository.
- Reason for both: adding either one needs a new CI workflow step and
  a key or identity decision. Workflow file changes are outside this
  packet, so this packet records the gap instead of claiming the
  control.
- `cargo vet` audits: **BOOTSTRAP ONLY.** The supply-chain leftovers
  packet created the store at `config/supply-chain/` (the path is
  set in `[workspace.metadata.vet]` in `Cargo.toml`) by running the
  real tool, cargo-vet 0.10.5: `cargo vet init` generated
  `config.toml`, `audits.toml` and `imports.lock`, and
  `cargo vet --locked` then reported `Vetting Succeeded
  (883 exempted)`. That success means only that the store is
  well-formed: **no crate has been audited or certified by anyone**
  (`audits.toml` is empty), every third-party crate is carried as
  an exemption in `config.toml`, no audit imports are configured,
  and no CI job runs `cargo vet` yet. The exemptions are the
  unaudited backlog, not a passing audit.
  `scripts/supply-chain-check.sh` runs `cargo vet --locked`
  locally and fails closed when the tool is missing.
- Image scanning with Trivy or Grype: **NOT BUILT** in this
  repository's workflow; no such step appears in `ci.yml`.

## How to run the checks

```sh
scripts/supply-chain-check.sh
```

The script runs `cargo deny check`, `cargo audit` and
`cargo vet --locked` when those tools are installed, and exits
non-zero with a clear message when any tool is missing. It never
reports success for a tool it did not run.
