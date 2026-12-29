#!/usr/bin/env bash
# Mainnet-shape full cycle proof on a LOCAL fork (CONTRACTS.md C31).
#
#   ./fork_cycle.sh base    # chain id 8453, 6-decimal shape
#   ./fork_cycle.sh bsc     # chain id 56, 18-decimal shape
#
# Starts a throwaway Anvil with the mainnet chain id, deploys the
# real SweepFactory (contracts repo sources at the pinned
# revision) pinned to a fork mock token, predicts the CREATE2
# deposit address, pays exactly 10 units, sweeps, and asserts the
# exact split (merchant 8.7 / operator 0.2 / platform 1.1). The
# factory's INIT_CODE_HASH is asserted against the sweeproute-core
# pin before the cycle runs, so a contracts/core drift fails the
# proof loudly. Nothing here can reach a live network: Anvil is
# local, the RPC is loopback, and ForkCycle itself refuses any
# chain id other than 8453 or 56 on a fork it does not control.
set -euo pipefail
cd "$(dirname "$0")"

SHAPE="${1:-base}"
case "$SHAPE" in
    base) CHAIN_ID=8453; DECIMALS=6 ;;
    bsc)  CHAIN_ID=56;   DECIMALS=18 ;;
    *) echo "FAIL: shape must be base or bsc (got: $SHAPE)" >&2; exit 2 ;;
esac
PORT="${FORK_PORT:-18546}"
RPC_URL="http://127.0.0.1:$PORT"
DEPLOYER="0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266" # well-known public Anvil account 0

command -v anvil >/dev/null || { echo "FAIL: anvil not on PATH (install Foundry)" >&2; exit 2; }
command -v forge >/dev/null || { echo "FAIL: forge not on PATH (install Foundry)" >&2; exit 2; }
command -v cast  >/dev/null || { echo "FAIL: cast not on PATH (install Foundry)" >&2; exit 2; }

./setup_fork_project.sh

# The expected init code hash is read from the pinned core crate
# itself (the single source of the pin), never copied here.
CORE_REV=$(grep -oE 'sweeproute-core = \{ git = "[^"]+", rev = "[0-9a-f]+"' ../../Cargo.toml | grep -oE '[0-9a-f]{40}')
CORE_SHORT="${CORE_REV:0:7}"
CORE_CONSTANTS=$(find "$HOME/.cargo/git/checkouts" -path "*sweeproute-core-*/$CORE_SHORT/crates/sweeproute-core/src/constants.rs" | head -1)
[ -n "$CORE_CONSTANTS" ] || { echo "FAIL: pinned core checkout $CORE_SHORT not found under ~/.cargo/git/checkouts (run cargo fetch in the repo root first)" >&2; exit 2; }
EXPECTED_HASH=$(grep -A1 'pub const VERIFIED_INIT_CODE_HASH: &str' "$CORE_CONSTANTS" | grep -oE '0x[0-9a-f]{64}' | head -1)
[ -n "$EXPECTED_HASH" ] || { echo "FAIL: could not read VERIFIED_INIT_CODE_HASH from $CORE_CONSTANTS" >&2; exit 2; }

anvil --chain-id "$CHAIN_ID" --port "$PORT" --silent &
ANVIL_PID=$!
trap 'kill "$ANVIL_PID" 2>/dev/null || true' EXIT
for _ in $(seq 1 50); do
    if [ "$(cast chain-id --rpc-url "$RPC_URL" 2>/dev/null || true)" = "$CHAIN_ID" ]; then break; fi
    sleep 0.2
done
[ "$(cast chain-id --rpc-url "$RPC_URL")" = "$CHAIN_ID" ] || { echo "FAIL: anvil did not start" >&2; exit 1; }

cd fork
OUT=$(FORK_DECIMALS="$DECIMALS" EXPECTED_INIT_CODE_HASH="$EXPECTED_HASH" \
    forge script script/ForkCycle.s.sol:ForkCycle \
    --rpc-url "$RPC_URL" --broadcast --unlocked --sender "$DEPLOYER" 2>&1) || true
echo "$OUT" | grep -E "FORK CYCLE PASS|factory:|forwarder:|gross:|merchant_net:|operator_fee:|platform_fee:" || true
grep -q "FORK CYCLE PASS" <<<"$OUT" || { echo "FAIL: fork cycle did not pass" >&2; echo "$OUT" | tail -20 >&2; exit 1; }
echo "FORK CYCLE PROOF PASS (shape=$SHAPE chain=$CHAIN_ID decimals=$DECIMALS)"
