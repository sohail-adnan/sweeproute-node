#!/usr/bin/env python3
"""Verify every CONTRACTS.md clause reference maps to a Rust test, smoke_test.py probe, or CI step."""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
contracts = (ROOT / "CONTRACTS.md").read_text()
ci_src = (ROOT / ".github" / "workflows" / "ci.yml").read_text()
smoke_src = (ROOT / "scripts" / "smoke_test.py").read_text()

rust_tests = set()
for rs in sorted((ROOT / "src").rglob("*.rs")):
    rust_tests.update(re.findall(r"(?:async\s+)?fn\s+([a-z0-9_]+)\s*\(", rs.read_text()))
smoke_probes = set(re.findall(r"def\s+(probe_[a-z0-9_]+)\s*\(", smoke_src))

mapped = set()
for line in contracts.splitlines():
    if "→" in line:
        rhs = line.rsplit("→", 1)[1]
        mapped.update(re.findall(r"`([a-z][a-z0-9_]+)`", rhs))

if not mapped:
    print("FAIL: no clause-mapped references found in CONTRACTS.md", file=sys.stderr)
    sys.exit(1)

missing = []
for ref in sorted(mapped):
    if ref.startswith("ci_"):
        if ref not in ci_src:
            missing.append(f"{ref} (missing CI probe in .github/workflows/ci.yml)")
    elif ref.startswith("probe_"):
        if ref not in smoke_probes:
            missing.append(f"{ref} (missing probe in scripts/smoke_test.py)")
    else:
        if ref not in rust_tests:
            missing.append(f"{ref} (missing Rust test in src/)")

if missing:
    print("FAIL: unmapped contract clauses:", file=sys.stderr)
    for m in missing:
        print(f"  - {m}", file=sys.stderr)
    sys.exit(1)

print(f"OK: {len(mapped)} contract test/probe references verified 1:1")
