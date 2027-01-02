#!/usr/bin/env python3
"""Contract test for scripts/check_core_duplication.py (C21.E7, N-D5).

The gate was raised to the sweeproute-cloud standard in packet N-D5:
it bans core-symbol definitions, re-declared constants, core types,
fee arithmetic and pinned token-address literals outside shared
core. This contract pins the banned lists in the real script so none
can silently shrink, verifies the CI step actually runs the script,
and runs the gate's self-test plus the gate itself on the real repo.

stdlib-only (pathlib / unittest / subprocess / re).
"""

import pathlib
import re
import subprocess
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
GATE_SCRIPT = ROOT / "scripts" / "check_core_duplication.py"
CI_YML = ROOT / ".github" / "workflows" / "ci.yml"

# Every fn the gate must ban (the cloud list plus the node extras).
BANNED_FNS = [
    "derive_salt",
    "derive_deposit_address",
    "derive_invoice_order_id",
    "encode_sweep_many_calldata",
    "encode_sweep_calldata",
    "validate_sweep_batch",
    "quote_split",
    "ceil_bps_fee",
    "compute_flat_fee",
    "is_safe_ip",
    "is_safe_ipv4",
    "validate_webhook_url",
    "validate_webhook_url_with_policy",
    "validate_resolved_ips",
    "normalize_webhook_host",
    "sign_webhook",
    "verify_webhook",
    "classify_delivery_outcome",
    "next_retry_delay_secs",
    "ct_eq",
    "keccak256",
    "parse_address",
    "parse_bytes32",
    "format_eip55",
    "format_bytes32",
    "normalize_order_id",
    "compute_create2_address",
    "mul_div_bps",
    "verify_config",
    "licence_state",
    "validate_policy",
    "validate_flags_compiled",
    "canonical_bytes",
    "collector_canonical_bytes",
    "verify_collector_change",
]

BANNED_TYPES = [
    "RateLimiter",
    "WireConfig",
    "WireCollectorChange",
    "CollectorPolicy",
    "PlatformCollectorChange",
]

# Every const the gate must ban (kept so none can be dropped silently).
BANNED_CONSTS = [
    "VERIFIED_INIT_CODE_HASH",
    "VERIFIED_INIT_CODE_HASH_BYTES",
    "MAX_WEBHOOK_ATTEMPTS",
    "MAX_PLATFORM_FLAT_USD_MICROS",
    "MAX_PLATFORM_FEE_BPS",
    "MAX_OPERATOR_FEE_BPS",
    "MAX_BATCH_SIZE",
    "BPS_DENOMINATOR",
    "USD_MICROS_SCALE",
    "BASE_MAINNET_USDC",
    "BASE_SEPOLIA_USDC",
    "BSC_MAINNET_USDT",
    "BSC_TESTNET_USDT",
]

TOKEN_LITERALS = [
    "833589fcd6edb6e08f4c7c32d4f71b54bda02913",
    "036cbd53842c5426634e7929541ec2318f3dcf7e",
    "55d398326f99059ff775485246999027b3197955",
    "337610d27c682e347c9cd60bd4b3b107c9d34ddd",
]


class CoreDuplicationGateContractTest(unittest.TestCase):
    def setUp(self):
        self.source = GATE_SCRIPT.read_text()

    def test_bans_all_core_fns(self):
        for fn in BANNED_FNS:
            with self.subTest(fn=fn):
                self.assertIn(f'"{fn}"', self.source)

    def test_bans_all_core_types(self):
        for name in BANNED_TYPES:
            with self.subTest(name=name):
                self.assertIn(f'"{name}"', self.source)

    def test_bans_existing_const_list(self):
        for name in BANNED_CONSTS:
            with self.subTest(const=name):
                self.assertIn(f'"{name}"', self.source)

    def test_bans_fee_arithmetic_and_token_literals(self):
        """The two checks the old CI grep lacked (cloud standard)."""
        self.assertIn("10_000", self.source)
        self.assertIn("BPS_DENOMINATOR", self.source)
        for lit in TOKEN_LITERALS:
            with self.subTest(literal=lit):
                self.assertIn(lit, self.source)

    def test_single_named_fee_arithmetic_exception(self):
        """Exactly one exception, naming fiat_fee_minor in
        wallet_registry.rs; the exception set must not grow silently."""
        m = re.search(
            r"FEE_ARITHMETIC_EXCEPTIONS = \{(.*?)\}", self.source, re.DOTALL
        )
        self.assertIsNotNone(m)
        body = m.group(1)
        self.assertIn('"src/api/wallet_registry.rs": "fiat_fee_minor"', body)
        self.assertEqual(body.count('"src/'), 1)

    def test_ci_step_runs_the_script(self):
        ci = CI_YML.read_text()
        m = re.search(
            r"-\s+name:\s*ci_core_duplication_gate\s*\n\s*run:\s*\|\n(.*?)(?=\n\s*-\s+name:|\Z)",
            ci,
            re.DOTALL,
        )
        self.assertIsNotNone(m, "ci_core_duplication_gate step not found in ci.yml")
        step = m.group(1)
        self.assertIn("python3 scripts/check_core_duplication.py --self-test", step)
        self.assertIn("python3 scripts/check_core_duplication.py", step)
        self.assertIn("python3 scripts/test_core_duplication_gate_contract.py", step)

    def test_self_test_passes(self):
        result = subprocess.run(
            [sys.executable, str(GATE_SCRIPT), "--self-test"],
            capture_output=True, text=True, cwd=str(ROOT),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("self-test OK", result.stdout)

    def test_gate_passes_on_real_repo(self):
        result = subprocess.run(
            [sys.executable, str(GATE_SCRIPT)],
            capture_output=True, text=True, cwd=str(ROOT),
        )
        self.assertEqual(
            result.returncode, 0,
            f"STDOUT: {result.stdout}\nSTDERR: {result.stderr}",
        )
        self.assertIn("CORE DUPLICATION GATE OK", result.stdout)


if __name__ == "__main__":
    unittest.main()
