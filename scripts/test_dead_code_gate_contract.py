#!/usr/bin/env python3
"""Contract tests for scripts/check_dead_code_gate.py — the gate
must keep its false-positive exclusions and its ratchet, and must
pass on the real repo.

stdlib-only (pathlib / unittest / subprocess / re). ROOT = parent of
this scripts/ directory. No network calls.
"""

import pathlib
import subprocess
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
GATE_SCRIPT = ROOT / "scripts" / "check_dead_code_gate.py"


class TestDeadCodeGateContract(unittest.TestCase):
    def setUp(self):
        self.source = GATE_SCRIPT.read_text()

    def test_false_positive_classes_encoded(self):
        """The gate source must encode the serde-string and
        trait-dispatch exclusions so they cannot silently vanish."""
        self.assertIn("impl", self.source)
        self.assertIn(" for ", self.source)
        self.assertIn("no_mangle", self.source)
        self.assertIn("dead-code-baseline.json", self.source)
        self.assertIn("ratchet may only shrink", self.source)

    def test_stale_baseline_entry_fails(self):
        """F3: a baselined entry that is no longer a dead candidate
        (function deleted, or function that gained a caller — both
        present as 'not in current' to evaluate) is an error, not a
        note."""
        import importlib.util
        spec = importlib.util.spec_from_file_location(
            "check_dead_code_gate", GATE_SCRIPT
        )
        gate = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(gate)
        baseline = {"fn:src/a.rs::dead_fn": {"proof": "contract proof"}}
        errors = gate.evaluate({}, baseline, None)
        self.assertTrue(
            any("stale" in e for e in errors),
            f"stale entry must fail: {errors}",
        )
        self.assertIn("stale baseline entry", self.source)

    def test_uses_balanced_production_extraction(self):
        """Definitions come from gate_text.production_text, so the
        gate does not inherit the old first-#[cfg(test)] blind spot."""
        self.assertIn("gate_text.production_text", self.source)

    def test_self_test_passes(self):
        result = subprocess.run(
            [sys.executable, str(GATE_SCRIPT), "--self-test"],
            capture_output=True, text=True, cwd=str(ROOT),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("SELF-TEST OK", result.stdout)

    def test_gate_passes_on_real_repo(self):
        result = subprocess.run(
            [sys.executable, str(GATE_SCRIPT)],
            capture_output=True, text=True, cwd=str(ROOT),
        )
        self.assertEqual(
            result.returncode, 0,
            f"STDOUT: {result.stdout}\nSTDERR: {result.stderr}",
        )
        self.assertIn("DEAD-CODE GATE OK", result.stdout)


if __name__ == "__main__":
    unittest.main(verbosity=2)
