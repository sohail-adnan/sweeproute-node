#!/usr/bin/env bash
# Prepares a LOCAL mainnet-shape fork for the deploy dry-run and
# prints the environment the deploy wrapper needs.
#
#   TARGET_CHAIN=8453 ./prepare_mainnet_fork.sh   # Base shape
#   TARGET_CHAIN=56   ./prepare_mainnet_fork.sh   # BSC shape
#
# What it does, all on a throwaway local Anvil:
#   1. starts Anvil with the mainnet chain id,
#   2. deploys the fork mock token and etches its code at the REAL
#      mainnet token address (USDC on 8453, USDT on 56), so the
#      deploy ceremony's on-chain decimals check reads the mainnet
#      shape while no real token exists on the fork,
#   3. deploys a dummy contract to stand in for the platform Safe
#      (the ceremony requires collector contract code on mainnet
#      shapes; the real Safe is created on mainnet day),
#   4. runs PredictFactory and prints FEE_COLLECTOR,
#      EXPECTED_INIT_CODE_HASH and EXPECTED_FACTORY_ADDRESS.
# The fork is left running; kill it with: kill %1 / pkill -f "anvil.*--chain-id $TARGET_CHAIN"
set -euo pipefail
cd "$(dirname "$0")"

TARGET_CHAIN="${TARGET_CHAIN:-8453}"
case "$TARGET_CHAIN" in
    8453) TOKEN_ADDRESS="0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913"; DECIMALS=6 ;;
    56)   TOKEN_ADDRESS="0x55d398326f99059fF775485246999027B3197955"; DECIMALS=18 ;;
    *) echo "FAIL: TARGET_CHAIN must be 8453 or 56 (got: $TARGET_CHAIN)" >&2; exit 2 ;;
esac
PORT="${FORK_PORT:-18545}"
RPC_URL="http://127.0.0.1:$PORT"
DEPLOYER="0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266" # well-known public Anvil account 0

command -v anvil >/dev/null || { echo "FAIL: anvil not on PATH (install Foundry)" >&2; exit 2; }
command -v forge >/dev/null || { echo "FAIL: forge not on PATH (install Foundry)" >&2; exit 2; }
command -v cast  >/dev/null || { echo "FAIL: cast not on PATH (install Foundry)" >&2; exit 2; }

./setup_fork_project.sh

anvil --chain-id "$TARGET_CHAIN" --port "$PORT" --silent &
ANVIL_PID=$!
trap 'echo "anvil pid $ANVIL_PID (kill it when done)"' EXIT
for _ in $(seq 1 50); do
    if [ "$(cast chain-id --rpc-url "$RPC_URL" 2>/dev/null || true)" = "$TARGET_CHAIN" ]; then break; fi
    sleep 0.2
done
[ "$(cast chain-id --rpc-url "$RPC_URL")" = "$TARGET_CHAIN" ] || { echo "FAIL: anvil did not start" >&2; exit 1; }

cd fork
# Deploy one mock instance and read ITS deployed code back: the
# immutable decimals are baked into that instance's runtime code,
# while the bare `forge inspect deployedBytecode` template carries
# zeroed immutable slots and would etch a token that reports 0
# decimals.
MOCK_ADDR=$(cast send --unlocked --from "$DEPLOYER" --rpc-url "$RPC_URL" --json \
    --create "$(forge inspect src/ForkMockERC20.sol:ForkMockERC20 bytecode)" \
    "constructor(uint8)" "$DECIMALS" | python3 -c 'import json,sys; print(json.load(sys.stdin)["contractAddress"])')
MOCK_CODE=$(cast code "$MOCK_ADDR" --rpc-url "$RPC_URL")
COLLECTOR=$(cast send --unlocked --from "$DEPLOYER" --rpc-url "$RPC_URL" --json \
    --create "$(forge inspect src/ForkMockERC20.sol:ForkMockERC20 bytecode)" \
    "constructor(uint8)" "$DECIMALS" | python3 -c 'import json,sys; print(json.load(sys.stdin)["contractAddress"])')
cast rpc anvil_setCode "$TOKEN_ADDRESS" "$MOCK_CODE" --rpc-url "$RPC_URL" >/dev/null
GOT_DECIMALS=$(cast call "$TOKEN_ADDRESS" "decimals()(uint8)" --rpc-url "$RPC_URL")
[ "$GOT_DECIMALS" = "$DECIMALS" ] || { echo "FAIL: etched token decimals $GOT_DECIMALS != $DECIMALS" >&2; exit 1; }

PREDICT_OUT=$(FEE_COLLECTOR="$COLLECTOR" PINNED_TOKEN="$TOKEN_ADDRESS" PINNED_DECIMALS="$DECIMALS" \
    forge script script/PredictFactory.s.sol:PredictFactory --rpc-url "$RPC_URL" 2>/dev/null) || true
[ -n "$PREDICT_OUT" ] || { echo "FAIL: PredictFactory produced no output" >&2; exit 1; }
EXPECTED_HASH=$(grep -A1 "EXPECTED_INIT_CODE_HASH:" <<<"$PREDICT_OUT" | tail -1 | tr -d ' ')
EXPECTED_FACTORY=$(grep "EXPECTED_FACTORY_ADDRESS:" <<<"$PREDICT_OUT" | awk '{print $NF}')

cat <<OUT
# --- mainnet-shape fork ready (chain $TARGET_CHAIN, local only) ---
export RPC_URL="$RPC_URL"
export FEE_COLLECTOR="$COLLECTOR"
export CONFIRM_FEE_COLLECTOR="$COLLECTOR"
export ALLOWED_FEE_COLLECTORS="$COLLECTOR"
export EXPECTED_INIT_CODE_HASH="$EXPECTED_HASH"
export EXPECTED_FACTORY_ADDRESS="$EXPECTED_FACTORY"
# anvil pid: $ANVIL_PID
OUT
