#!/usr/bin/env bash
# BSC testnet (chain 97) full deploy-and-cycle proof on a LOCAL
# fork (CONTRACTS.md C32).
#
#   ./fork_cycle.sh
#
# Starts a throwaway Anvil with chain id 97, etches the fork mock
# token at the BSC testnet USDT address pinned in sweeproute-core,
# predicts the CREATE2 factory address for the rotation collector
# (0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199), deploys the real
# SweepFactory through the contracts repo's own Deploy.s.sol
# ceremony via the guarded testnet wrapper, asserts the factory
# landed at the predicted address with the rotation collector,
# then pays exactly 10 units and sweeps, asserting the exact
# split (merchant 8.7 / operator 0.2 / platform 1.1 at the $1
# flat + 1% platform terms). The factory's INIT_CODE_HASH is
# asserted against the sweeproute-core pin before the cycle runs.
# Nothing here can reach a live network: Anvil is local, the RPC
# is loopback, and the cycle script refuses any chain id other
# than 97.
set -euo pipefail
cd "$(dirname "$0")"

CHAIN_ID=97
DECIMALS=18
TOKEN_ADDRESS="0x337610d27c682E347C9cD60BD4b3b107C9d34dDd" # sweeproute-core BSC_TESTNET_USDT pin
COLLECTOR="0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199" # BSC testnet rotation collector (C32)
PORT="${FORK_PORT:-18547}"
RPC_URL="http://127.0.0.1:$PORT"
DEPLOYER="0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266" # well-known public Anvil account 0

export PATH="$HOME/.foundry/bin:$PATH"
command -v anvil >/dev/null || { echo "FAIL: anvil not on PATH (install Foundry)" >&2; exit 2; }
command -v forge >/dev/null || { echo "FAIL: forge not on PATH (install Foundry)" >&2; exit 2; }
command -v cast  >/dev/null || { echo "FAIL: cast not on PATH (install Foundry)" >&2; exit 2; }

../mainnet/setup_fork_project.sh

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

cd ../mainnet/fork
# Etch the fork mock at the pinned testnet token address, exactly
# like the mainnet fork preparation: deploy one mock instance and
# read ITS deployed code back, because the immutable decimals are
# baked into that instance's runtime code.
MOCK_ADDR=$(cast send --unlocked --from "$DEPLOYER" --rpc-url "$RPC_URL" --json \
    --create "$(forge inspect src/ForkMockERC20.sol:ForkMockERC20 bytecode)" \
    "constructor(uint8)" "$DECIMALS" | python3 -c 'import json,sys; print(json.load(sys.stdin)["contractAddress"])')
MOCK_CODE=$(cast code "$MOCK_ADDR" --rpc-url "$RPC_URL")
cast rpc anvil_setCode "$TOKEN_ADDRESS" "$MOCK_CODE" --rpc-url "$RPC_URL" >/dev/null
GOT_DECIMALS=$(cast call "$TOKEN_ADDRESS" "decimals()(uint8)" --rpc-url "$RPC_URL")
[ "$GOT_DECIMALS" = "$DECIMALS" ] || { echo "FAIL: etched token decimals $GOT_DECIMALS != $DECIMALS" >&2; exit 1; }

PREDICT_OUT=$(FEE_COLLECTOR="$COLLECTOR" PINNED_TOKEN="$TOKEN_ADDRESS" PINNED_DECIMALS="$DECIMALS" \
    forge script script/PredictFactory.s.sol:PredictFactory --rpc-url "$RPC_URL" 2>/dev/null) || true
[ -n "$PREDICT_OUT" ] || { echo "FAIL: PredictFactory produced no output" >&2; exit 1; }
PREDICTED_HASH=$(grep -A1 "EXPECTED_INIT_CODE_HASH:" <<<"$PREDICT_OUT" | tail -1 | tr -d ' ')
EXPECTED_FACTORY=$(grep "EXPECTED_FACTORY_ADDRESS:" <<<"$PREDICT_OUT" | awk '{print $NF}')
[ "$PREDICTED_HASH" = "$EXPECTED_HASH" ] || { echo "FAIL: predicted init code hash $PREDICTED_HASH != core pin $EXPECTED_HASH" >&2; exit 1; }
echo "predicted factory: $EXPECTED_FACTORY"
echo "init code hash:    $EXPECTED_HASH"

# Deploy through the guarded testnet wrapper (loopback: no unlock
# flags needed) running the contracts repo's own ceremony.
cd ../../testnet
DEPLOY_OUT=$(RPC_URL="$RPC_URL" DEPLOYER="$DEPLOYER" \
    FEE_COLLECTOR="$COLLECTOR" CONFIRM_FEE_COLLECTOR="$COLLECTOR" \
    ALLOWED_FEE_COLLECTORS="$COLLECTOR" \
    PINNED_TOKEN="$TOKEN_ADDRESS" CONFIRM_PINNED_TOKEN="$TOKEN_ADDRESS" PINNED_DECIMALS="$DECIMALS" \
    EXPECTED_INIT_CODE_HASH="$EXPECTED_HASH" EXPECTED_FACTORY_ADDRESS="$EXPECTED_FACTORY" \
    ./deploy_factory.sh --broadcast 2>&1) || { echo "$DEPLOY_OUT" | tail -20 >&2; echo "FAIL: ceremony deploy failed" >&2; exit 1; }
echo "$DEPLOY_OUT" | grep -E "SweepFactory:|Fee Collector:|Pinned Token:" || true

# The factory must sit at the predicted CREATE2 address, with the
# rotation collector and the pinned token/decimals on chain.
CODE=$(cast code "$EXPECTED_FACTORY" --rpc-url "$RPC_URL")
[ "$CODE" != "0x" ] && [ -n "$CODE" ] || { echo "FAIL: no factory code at predicted address $EXPECTED_FACTORY" >&2; exit 1; }
GOT_COLLECTOR=$(cast call "$EXPECTED_FACTORY" "platformFeeCollector()(address)" --rpc-url "$RPC_URL")
[ "$(echo "$GOT_COLLECTOR" | tr 'A-F' 'a-f')" = "$(echo "$COLLECTOR" | tr 'A-F' 'a-f')" ] || { echo "FAIL: factory collector $GOT_COLLECTOR != rotation collector $COLLECTOR" >&2; exit 1; }
GOT_TOKEN=$(cast call "$EXPECTED_FACTORY" "pinnedToken()(address)" --rpc-url "$RPC_URL")
[ "$(echo "$GOT_TOKEN" | tr 'A-F' 'a-f')" = "$(echo "$TOKEN_ADDRESS" | tr 'A-F' 'a-f')" ] || { echo "FAIL: factory token $GOT_TOKEN != pinned token $TOKEN_ADDRESS" >&2; exit 1; }
echo "factory at predicted CREATE2 address with rotation collector: $EXPECTED_FACTORY"

cd ../mainnet/fork
OUT=$(FACTORY_ADDRESS="$EXPECTED_FACTORY" PINNED_TOKEN="$TOKEN_ADDRESS" EXPECTED_INIT_CODE_HASH="$EXPECTED_HASH" \
    forge script script/BscTestnetForkCycle.s.sol:BscTestnetForkCycle \
    --rpc-url "$RPC_URL" --broadcast --unlocked --sender "$DEPLOYER" 2>&1) || true
echo "$OUT" | grep -E "BSC TESTNET FORK CYCLE PASS|factory:|forwarder:|gross:|merchant_net:|operator_fee:|platform_fee:" || true
grep -q "BSC TESTNET FORK CYCLE PASS" <<<"$OUT" || { echo "FAIL: BSC testnet fork cycle did not pass" >&2; echo "$OUT" | tail -20 >&2; exit 1; }
echo "BSC TESTNET FORK PROOF PASS (chain=$CHAIN_ID decimals=$DECIMALS factory=$EXPECTED_FACTORY)"
