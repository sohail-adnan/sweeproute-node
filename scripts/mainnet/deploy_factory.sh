#!/usr/bin/env bash
# Deterministic SweepFactory deploy wrapper (CONTRACTS.md C31).
#
# Runs the contracts repo's own ceremony script (Deploy.s.sol at
# the pinned revision, staged by setup_fork_project.sh) — never a
# copied fork of it.
#
# GUARD, evaluated before ANY network access:
#   - a loopback RPC (127.0.0.1 / localhost / ::1) is a local fork
#     and always allowed;
#   - any other RPC is treated as a live network and is REFUSED
#     unless BOTH unlocks are present:
#       MAINNET_ENABLED=true (exact) and
#       MAINNET_DEPLOY_CONFIRM=DEPLOY TO MAINNET (exact typed string).
# Modes:
#   --guard-only   run the guard, print the verdict, stop.
#   (default)      simulation against RPC_URL: the ceremony runs
#                  end to end and nothing is broadcast.
#   --broadcast    broadcast after the guard. On loopback this uses
#                  the fork's unlocked Anvil account; on a live
#                  network PRIVATE_KEY must be in the environment
#                  (never printed, never a file in this repo) and
#                  both unlocks above must be present.
set -euo pipefail
cd "$(dirname "$0")"

RPC_URL="${RPC_URL:-}"
if [ -z "$RPC_URL" ]; then
    echo "REFUSED: RPC_URL is not set" >&2
    exit 2
fi
case "$RPC_URL" in
    *://*) ;;
    *) echo "REFUSED: RPC_URL must carry a scheme (got: $RPC_URL)" >&2; exit 2 ;;
esac
_rest="${RPC_URL#*://}"
_hostport="${_rest%%/*}"
_host="${_hostport%%:*}"
_host="${_host#[}"
_host="${_host%]}"
LOOPBACK=0
case "$_host" in
    127.0.0.1|localhost|::1) LOOPBACK=1 ;;
esac
if [ "$LOOPBACK" -ne 1 ]; then
    if [ "${MAINNET_ENABLED:-}" != "true" ]; then
        echo "REFUSED: $_host is not a loopback fork and MAINNET_ENABLED is not exact \"true\"" >&2
        exit 2
    fi
    if [ "${MAINNET_DEPLOY_CONFIRM:-}" != "DEPLOY TO MAINNET" ]; then
        echo "REFUSED: $_host is not a loopback fork and MAINNET_DEPLOY_CONFIRM is not the typed confirmation string" >&2
        exit 2
    fi
fi

MODE="simulate"
for arg in "$@"; do
    case "$arg" in
        --guard-only) echo "guard: PASS (rpc host: $_host, loopback: $LOOPBACK)"; exit 0 ;;
        --broadcast) MODE="broadcast" ;;
        *) echo "REFUSED: unknown argument: $arg" >&2; exit 2 ;;
    esac
done

command -v forge >/dev/null || { echo "FAIL: forge not on PATH (install Foundry)" >&2; exit 2; }
./setup_fork_project.sh

cd fork
if [ "$MODE" = "broadcast" ]; then
    if [ "$LOOPBACK" -eq 1 ]; then
        DEPLOYER="${DEPLOYER:-0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266}"
        forge script script/Deploy.s.sol:DeploySweepFactory \
            --rpc-url "$RPC_URL" --broadcast --unlocked --sender "$DEPLOYER"
    else
        [ -n "${PRIVATE_KEY:-}" ] || { echo "REFUSED: live broadcast requires PRIVATE_KEY in the environment" >&2; exit 2; }
        forge script script/Deploy.s.sol:DeploySweepFactory \
            --rpc-url "$RPC_URL" --broadcast --private-key "$PRIVATE_KEY"
    fi
else
    forge script script/Deploy.s.sol:DeploySweepFactory --rpc-url "$RPC_URL"
fi
