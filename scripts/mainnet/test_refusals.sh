#!/usr/bin/env bash
# Refusal self-test for the mainnet deploy guard
# (CONTRACTS.md C31). Pure guard checks: no network is touched,
# because deploy_factory.sh evaluates every guard before any RPC
# call. Run by the CI step ci_mainnet_deploy_refusal_self_test and
# safe to run anywhere.
set -uo pipefail
cd "$(dirname "$0")"
DEPLOY="./deploy_factory.sh"
FAILURES=0

expect_refusal() { # name, then env assignments...
    local name="$1"; shift
    local out
    out="$(env "$@" "$DEPLOY" --guard-only 2>&1)"
    local code=$?
    if [ $code -eq 0 ]; then
        echo "FAIL: $name: guard passed but a refusal was required"
        FAILURES=$((FAILURES + 1))
    elif ! grep -q "REFUSED" <<<"$out"; then
        echo "FAIL: $name: refused without the REFUSED marker: $out"
        FAILURES=$((FAILURES + 1))
    else
        echo "ok: $name refused"
    fi
}

expect_pass() { # name, then env assignments...
    local name="$1"; shift
    local out
    out="$(env "$@" "$DEPLOY" --guard-only 2>&1)"
    local code=$?
    if [ $code -ne 0 ]; then
        echo "FAIL: $name: guard refused a loopback fork target: $out"
        FAILURES=$((FAILURES + 1))
    elif ! grep -q "guard: PASS" <<<"$out"; then
        echo "FAIL: $name: no guard PASS marker: $out"
        FAILURES=$((FAILURES + 1))
    else
        echo "ok: $name passed the guard"
    fi
}

LIVE_RPC="https://mainnet.base.org"

# A live mainnet RPC with no flags at all is refused.
expect_refusal "live rpc, no flags" \
    RPC_URL="$LIVE_RPC"
# The enable flag alone is not enough.
expect_refusal "live rpc, flag only" \
    RPC_URL="$LIVE_RPC" MAINNET_ENABLED="true"
# The typed confirmation alone is not enough.
expect_refusal "live rpc, confirmation only" \
    RPC_URL="$LIVE_RPC" MAINNET_DEPLOY_CONFIRM="DEPLOY TO MAINNET"
# A wrong confirmation string is refused.
expect_refusal "live rpc, wrong confirmation" \
    RPC_URL="$LIVE_RPC" MAINNET_ENABLED="true" MAINNET_DEPLOY_CONFIRM="deploy to mainnet"
# A flag value other than exact true is refused.
expect_refusal "live rpc, flag not exact true" \
    RPC_URL="$LIVE_RPC" MAINNET_ENABLED="yes" MAINNET_DEPLOY_CONFIRM="DEPLOY TO MAINNET"
# A non-loopback http (not https) RPC is refused on the same rule.
expect_refusal "live rpc over plain http" \
    RPC_URL="http://rpc.example.invalid:8545"
# Loopback fork targets pass the guard with no flags at all.
expect_pass "loopback ipv4 fork" \
    RPC_URL="http://127.0.0.1:8545"
expect_pass "localhost fork" \
    RPC_URL="http://localhost:8546"
# Both unlocks together pass the guard (the mainnet-day path; the
# self-test never goes past the guard).
expect_pass "live rpc, both unlocks" \
    RPC_URL="$LIVE_RPC" MAINNET_ENABLED="true" MAINNET_DEPLOY_CONFIRM="DEPLOY TO MAINNET"

if [ "$FAILURES" -ne 0 ]; then
    echo "REFUSAL SELF-TEST FAILED: $FAILURES case(s)"
    exit 1
fi
echo "REFUSAL SELF-TEST PASS"
