#!/usr/bin/env bash
# Config-swap proof harness (CONTRACTS.md C31.E5): boots the SAME
# production binary twice with `config-plan` — once with the
# testnet configuration, once with a mainnet-shaped configuration
# pointed at the local forks — and asserts the two effective plans
# differ in exactly the enumerated configuration keys. This is the
# recorded-evidence companion to the CI unit test
# `c31_config_swap_only_configuration_differs`; if a future change
# makes any swap need a code change, this harness (and the unit
# test) fail loudly.
#
# Usage: NODE_BIN=/path/to/sweeproute-node ./config_swap_proof.sh
# NODE_BIN defaults to target/debug/sweeproute-node in the repo
# root. The binary is only ever run with `config-plan`, which
# prints the plan and exits before any database or network work.
# The SECRET_MASTER_KEY below is a throwaway generated per run for
# the local secret provider bootstrap; it protects nothing, is
# never printed and never leaves this process.
set -euo pipefail
cd "$(dirname "$0")/../.."
NODE_BIN="${NODE_BIN:-target/debug/sweeproute-node}"
[ -x "$NODE_BIN" ] || { echo "FAIL: node binary not found at $NODE_BIN (build it or set NODE_BIN)" >&2; exit 2; }

THROWAWAY_KEY="$(head -c 32 /dev/urandom | base64 | tr -d '\n')"
COMMON_ENV=(
    "SECRET_MASTER_KEY=$THROWAWAY_KEY"
    "RELAYER_URL=https://relayer.example.test"
    "RELAYER_ADDRESS=0x6000000000000000000000000000000000000006"
)

run_plan() { # extra env assignments...
    env -i PATH="$PATH" HOME="$HOME" "${COMMON_ENV[@]}" "$@" "$NODE_BIN" config-plan
}

TESTNET_PLAN=$(run_plan \
    "BASE_SEPOLIA_FACTORY=0x1000000000000000000000000000000000000001" \
    "BSC_TESTNET_FACTORY=0x2000000000000000000000000000000000000002" \
    "PLATFORM_COLLECTOR_84532=0x3000000000000000000000000000000000000003" \
    "PLATFORM_COLLECTOR_97=0x3000000000000000000000000000000000000003" \
    "BSC_TESTNET_USDT=0x337610d27c682E347C9cD60BD4b3b107C9d34dDd" \
    "BASE_RPC_URL=https://mainnet.base.org" \
    "BASE_SEPOLIA_RPC_URL=https://sepolia.base.org" \
    "BSC_RPC_URL=https://bsc-dataseed.binance.org" \
    "BSC_TESTNET_RPC_URL=https://data-seed-prebsc-1-s1.binance.org")

MAINNET_PLAN=$(run_plan \
    "MAINNET_ENABLED=true" \
    "BASE_FACTORY=0x60265A5fC32Fd865EcdD00caeF33AD628B76c877" \
    "BSC_FACTORY=0xB65e1f6c4ED62Cd0b096082A2a61303C20c52328" \
    "PLATFORM_COLLECTOR_8453=0x4000000000000000000000000000000000000004" \
    "PLATFORM_COLLECTOR_56=0x4000000000000000000000000000000000000004" \
    "PLATFORM_SAFE_COLLECTOR=0x4000000000000000000000000000000000000004" \
    "PLATFORM_TREASURY_SAFE=0x5000000000000000000000000000000000000005" \
    "BASE_RPC_URL=http://127.0.0.1:18548" \
    "BASE_SEPOLIA_RPC_URL=http://127.0.0.1:18548" \
    "BSC_RPC_URL=http://127.0.0.1:18549" \
    "BSC_TESTNET_RPC_URL=http://127.0.0.1:18549")

echo "--- testnet-shaped plan ---"
echo "$TESTNET_PLAN"
echo "--- mainnet-shaped plan (local forks) ---"
echo "$MAINNET_PLAN"
echo "--- swapped keys ---"
TESTNET_PLAN="$TESTNET_PLAN" MAINNET_PLAN="$MAINNET_PLAN" python3 - <<'PYEOF'
import json, os, sys

before = json.loads(os.environ["TESTNET_PLAN"])
after = json.loads(os.environ["MAINNET_PLAN"])
if set(before) != set(after):
    print("FAIL: plan key sets differ", file=sys.stderr)
    sys.exit(1)
changed = sorted(k for k in before if before[k] != after[k])
for key in changed:
    print(f"{key}: {before[key]} -> {after[key]}")
expected = {
    "mainnet_enabled", "platform_safe_collector", "platform_treasury_safe",
}
for prefix in ("chain_8453", "chain_56", "chain_84532", "chain_97"):
    for field in ("state", "factory", "token", "token_decimals", "collector", "rpc_hosts"):
        expected.add(f"{prefix}.{field}")
if set(changed) != expected:
    print(f"FAIL: swapped keys differ from the configuration-only list", file=sys.stderr)
    print(f"  unexpected: {sorted(set(changed) - expected)}", file=sys.stderr)
    print(f"  missing:    {sorted(expected - set(changed))}", file=sys.stderr)
    sys.exit(1)
print(f"CONFIG SWAP PROOF PASS: {len(changed)} configuration keys swapped, 0 code changes")
PYEOF
