#!/usr/bin/env bash
# Scaffold: enable a TESTNET chain in a config file, using the real
# variable names the node reads (src/config.rs). Mainnet chain ids
# are refused: testnet only, no live money.
set -euo pipefail
CHAIN_ID="${1:-}"
FACTORY_ADDR="${2:-}"
RPC_URL="${3:-}"
CONFIG_PATH="${CONFIG_PATH:-.env}"
if [[ -z "$CHAIN_ID" || -z "$FACTORY_ADDR" || -z "$RPC_URL" ]]; then
    echo "Usage: $0 <chain_id> <factory_addr> <rpc_url>" >&2
    echo "Testnet chains only: 84532 (Base Sepolia), 97 (BSC Testnet)" >&2
    exit 1
fi
case "$CHAIN_ID" in
    84532) FACTORY_VAR="BASE_SEPOLIA_FACTORY"; RPC_VAR="BASE_SEPOLIA_RPC_URL" ;;
    97)    FACTORY_VAR="BSC_TESTNET_FACTORY"; RPC_VAR="BSC_TESTNET_RPC_URL" ;;
    *)
        echo "ERROR: chain $CHAIN_ID refused (testnet only: 84532 or 97)" >&2
        exit 1
        ;;
esac
[[ "$FACTORY_ADDR" =~ ^0x[0-9a-fA-F]{40}$ ]] || { echo "ERROR: factory address must be 0x + 40 hex chars" >&2; exit 1; }
cat >> "$CONFIG_PATH" <<EOF

# Chain $CHAIN_ID enabled via mcp/scaffolds/chain-enable.sh
$FACTORY_VAR=$FACTORY_ADDR
$RPC_VAR=$RPC_URL
EOF
chmod 600 "$CONFIG_PATH"
echo "Chain $CHAIN_ID written to $CONFIG_PATH. Restart the node to apply."
