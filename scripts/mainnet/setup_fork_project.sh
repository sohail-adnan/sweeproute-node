#!/usr/bin/env bash
# Prepares the local fork project (scripts/mainnet/fork) from the
# contracts repo at one pinned revision:
#   - src/SweepFactory.sol and src/DepositForwarder.sol into
#     fork/src/ (the same source layout as the contracts repo:
#     the solc metadata hash covers source paths, and the factory
#     INIT_CODE_HASH covers the forwarder creation code including
#     that metadata, so any other layout changes the hash),
#   - script/Deploy.s.sol staged into fork/script/ (the ceremony
#     always runs the contracts repo's own script, never a copy
#     edited here),
#   - the contracts repo's own vendored lib/ (OpenZeppelin and
#     forge-std, committed in that repo) into fork/lib/.
# The vendored lib is taken from the contracts repo itself, not
# from upstream tags: the factory INIT_CODE_HASH covers the
# compiled library code, and an upstream tag that differs by even
# one library file changes the hash (proven in this train: an
# upstream-tag build produced a different hash than the
# sweeproute-core pin). Everything fetched is gitignored; the
# pinned revision below is the provenance. CONTRACTS_REV must move
# only through the STD-10 paired re-pin process: the fork cycle
# asserts the fetched factory's INIT_CODE_HASH equals the
# sweeproute-core pin, so a drift fails loudly instead of silently.
set -euo pipefail
cd "$(dirname "$0")"
FORK_DIR="fork"
CONTRACTS_REPO="sohail-adnan/sweeproute-contracts"
CONTRACTS_REV="${CONTRACTS_REV:-0be54379b301b5205f699232cd576ee20ada23ee}"
MARKER="$FORK_DIR/.contracts-rev"

if [ -f "$MARKER" ] && [ "$(cat "$MARKER")" = "$CONTRACTS_REV" ] \
    && [ -f "$FORK_DIR/src/SweepFactory.sol" ] \
    && [ -d "$FORK_DIR/lib/openzeppelin-contracts" ]; then
    echo "fork project ready (contracts $CONTRACTS_REV, vendored lib)"
    exit 0
fi

echo "fetching contracts repo tarball at $CONTRACTS_REV"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
gh api "repos/$CONTRACTS_REPO/tarball/$CONTRACTS_REV" > "$TMP/contracts.tar.gz"
tar -xzf "$TMP/contracts.tar.gz" -C "$TMP"
SRC_DIR="$(find "$TMP" -maxdepth 1 -type d -name 'sohail-adnan-sweeproute-contracts-*' | head -1)"
[ -n "$SRC_DIR" ] || { echo "FAIL: tarball layout unexpected" >&2; exit 1; }

rm -rf "$FORK_DIR/lib"
mkdir -p "$FORK_DIR/src" "$FORK_DIR/script" "$FORK_DIR/lib"
cp "$SRC_DIR/src/SweepFactory.sol" "$FORK_DIR/src/SweepFactory.sol"
cp "$SRC_DIR/src/DepositForwarder.sol" "$FORK_DIR/src/DepositForwarder.sol"
cp "$SRC_DIR/script/Deploy.s.sol" "$FORK_DIR/script/Deploy.s.sol"
cp -r "$SRC_DIR/lib/." "$FORK_DIR/lib/"
echo "$CONTRACTS_REV" > "$MARKER"
echo "fork project ready (contracts $CONTRACTS_REV, vendored lib)"
