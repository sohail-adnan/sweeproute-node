#!/usr/bin/env python3
"""Contract test for the ci_core_duplication_gate grep in CI (C21.E7).

Parses the real grep pattern and paths out of .github/workflows/ci.yml so
the gate cannot silently drop a banned name, skip crates/, or narrow the
RateLimiter ban to only `struct`.
"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
CI_YML = ROOT / ".github" / "workflows" / "ci.yml"

# Every fn banned by the gate (existing list plus the cloud-gate names).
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
    "is_safe_ipv4",
    "collector_canonical_bytes",
    "verify_collector_change",
]

# Every const banned by the gate (kept so none can be dropped silently).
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


def duplication_gate_grep():
    """Return (pattern, paths) from the ci_core_duplication_gate grep step."""
    text = CI_YML.read_text()
    m = re.search(
        r"-\s+name:\s*ci_core_duplication_gate\s*\n\s*run:\s*\|\n(.*?)(?=\n\s*-\s+name:|\Z)",
        text,
        re.DOTALL,
    )
    if not m:
        raise AssertionError("ci_core_duplication_gate step not found in ci.yml")
    step = m.group(1)
    greps = re.findall(
        r"""grep\s+-rnE\s+(?:"([^"]+)"|'([^']+)')\s+([^\n;]+)""", step
    )
    for dq, sq, paths in greps:
        pattern = dq or sq
        if "RateLimiter" in pattern:
            return pattern, paths.split()
    raise AssertionError(f"duplication gate grep not found in step:\n{step}")


class CoreDuplicationGateContractTest(unittest.TestCase):
    def setUp(self):
        self.pattern, self.paths = duplication_gate_grep()
        self.regex = re.compile(self.pattern)

    def test_searches_src_tests_and_crates(self):
        for path in ("src/", "tests/", "crates/"):
            self.assertIn(path, self.paths)

    def test_bans_all_core_fns_including_create2_fee_and_ipv4(self):
        for fn in BANNED_FNS:
            with self.subTest(fn=fn):
                self.assertIsNotNone(
                    self.regex.search(f"fn {fn}(x: u8) {{"),
                    f"gate grep does not ban fn {fn}",
                )

    def test_bans_struct_impl_and_enum_rate_limiter(self):
        for kw in ("struct", "impl", "enum"):
            for name in (
                "RateLimiter",
                "WireConfig",
                "WireCollectorChange",
                "CollectorPolicy",
                "PlatformCollectorChange",
            ):
                with self.subTest(keyword=kw, name=name):
                    self.assertIsNotNone(
                        self.regex.search(f"{kw} {name} {{"),
                        f"gate grep does not ban `{kw} {name}`",
                    )

    def test_bans_existing_const_list(self):
        for name in BANNED_CONSTS:
            with self.subTest(const=name):
                self.assertIsNotNone(
                    self.regex.search(f"const {name}: u8 = 0;"),
                    f"gate grep does not ban const {name}",
                )


if __name__ == "__main__":
    unittest.main()
