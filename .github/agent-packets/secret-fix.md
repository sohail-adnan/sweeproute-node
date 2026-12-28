PACKET secret-fix (PR 203 CI fix, same secret lane, stronger model).
Base branch is sr-gha-secret-21 (PR 203 head 1131b71). Fix ONLY the CI failure, smallest diff.
Exact CI evidence: run 52269083355, step "Build hardened Docker image" FAILED:
  error: rustc 1.100.1 is not supported by the following package:
    sweeproute-node@0.1.0 requires rustc 1.101
Root cause: this branch bumped Cargo.toml rust-version to 1.101 / edition 2024 and pinned rust-toolchain.toml 1.101.0, but Dockerfile builder is floating `FROM rust:alpine` which resolved to rustc 1.100.1 in CI. Docker build does not read rust-toolchain.toml pin the same way.
Fix: pin Dockerfile builder image to Rust 1.101 (e.g. rust:1.101-alpine; verify tag resolves, else install rustup toolchain 1.101.0 in builder). Do NOT downgrade rust-version/edition/toolchain. Owned files: Dockerfile, report.md only. No other file edits; do not run cargo fmt --all over unrelated files (this branch already has formatting churn under audit).
Also note in report.md: quality gate/fmt/clippy/audit steps were SKIPPED after Docker failure, so they are unproven on PR 203.
Verify: docker build if available, else cargo check --workspace. Report exact counts.
