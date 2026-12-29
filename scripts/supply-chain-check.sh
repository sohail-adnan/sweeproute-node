#!/bin/sh
# Supply-chain checks for sweeproute-node.
#
# Runs cargo-deny, cargo-audit and cargo-vet when they are installed.
# Fails closed: if a tool is missing, this script exits non-zero and
# says so plainly. It never reports success for a check it did not run.
#
# Evidence and scope: docs/SUPPLY-CHAIN.md
# This script does not generate an SBOM and does not sign anything;
# SBOM (Syft) and signing (Cosign) are NOT BUILT in this repository.

set -eu

cd "$(dirname "$0")/.."

status=0

if command -v cargo-deny >/dev/null 2>&1 || cargo deny --version >/dev/null 2>&1; then
    echo "==> cargo deny check (licenses, advisories, bans, sources)"
    cargo deny --locked check licenses advisories bans sources || status=1
else
    echo "ERROR: cargo-deny is not installed, so the licence/advisory/bans/sources check was NOT run." >&2
    echo "Install it (for example: cargo install cargo-deny --locked) and re-run this script." >&2
    status=1
fi

if command -v cargo-audit >/dev/null 2>&1 || cargo audit --version >/dev/null 2>&1; then
    echo "==> cargo audit"
    cargo audit --deny warnings || status=1
else
    echo "ERROR: cargo-audit is not installed, so the advisory audit was NOT run." >&2
    echo "Install it (for example: cargo install cargo-audit --locked) and re-run this script." >&2
    status=1
fi

if command -v cargo-vet >/dev/null 2>&1 || cargo vet --version >/dev/null 2>&1; then
    echo "==> cargo vet (store: config/supply-chain)"
    cargo vet --locked || status=1
else
    echo "ERROR: cargo-vet is not installed, so the dependency vetting check was NOT run." >&2
    echo "Install it (for example: cargo install cargo-vet --locked) and re-run this script." >&2
    status=1
fi

if [ "$status" -ne 0 ]; then
    echo "FAIL: one or more supply-chain checks failed or were not run. See the messages above." >&2
    exit 1
fi

echo "OK: cargo deny check, cargo audit and cargo vet all ran and passed."
