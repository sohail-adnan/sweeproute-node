#!/usr/bin/env python3
"""Ratchet-zero duplication gate for shared-core consumption (node).

Ported from sweeproute-cloud's scripts/check_core_duplication.py
(PR-standard, packet N-D5) so the node enforces the same standard
the cloud does, replacing the definitions-only CI grep that lived in
.github/workflows/ci.yml (ci_core_duplication_gate). Fails if
money/security logic that lives in sweeproute-core is reimplemented
in the node:

1. a core symbol is DEFINED anywhere in src/, tests/ or crates/
   (the previous grep's check, kept in full — the symbol list is the
   cloud list plus the node grep's extra names);
2. a shared-core constant is re-declared;
3. fee arithmetic (`/ 10_000` or `/ BPS_DENOMINATOR`) appears in
   production code — a money rule at a call site, the gap that let
   fiat_fee_minor exist unnoticed (audit 2027-01-02, section 2a).
   ONE named exception exists, below;
4. a pinned token-address literal appears in production code
   (single source is shared core, CORE-7); test assertions may use
   the literals, production code may not;
5. the workspace Cargo.toml does not carry exactly one pinned
   sweeproute-core rev line.

There is deliberately no baseline to raise: zero means zero.

The hash-pin literal stays with the existing CI probes
(ci_docs_match_code_probe / ci_no_hand_rolled_evm), which already
ban it in code, CI, docs and env examples; this script does not
duplicate their check.

Adaptation note (cloud -> node): cloud's symbol list bans
`may_create_invoice` and `may_settle_existing` outright because in
cloud they would be free-function copies. In the node those two
names are METHODS on the node's signed-config cache type
(src/signed_config/mod.rs) that delegate to core's free functions
(imported under core_* aliases) and add node-only platform behaviour
(trusted-time persistence) around the call; the previous node grep
did not ban them either. They are therefore not in the list below;
every other cloud name is.

Named fee-arithmetic exception: src/api/wallet_registry.rs, function
fiat_fee_minor. Packet N-D5 proved under the money guard that moving
it onto core's platform_fee_for_usd_value changes the fee by +1
micro on every invoice amount not divisible by 100 USD micros (the
core helper rounds the bps share UP, the site rounds DOWN), so the
move was stopped and the site kept as is; the outcome is recorded in
docs/hand-rolled-registry.toml (entry node-fiat-fee-minor). The
exception covers ONLY the fee-arithmetic pattern inside the
fiat_fee_minor function body in that one file (function-scoped, not
file-scoped — audit F2, packet N-D5 fix round): fee arithmetic
anywhere else in wallet_registry.rs, including in any other
function in the same file, fails. Core-symbol definitions and
constants stay banned there, and if fiat_fee_minor disappears the
exception is stale and this gate fails until it is removed.

Stdlib only; fails closed. `--self-test` plants each banned class in
a synthetic tree and verifies it is caught, that a clean tree
passes, and that the exception file still fails a planted core
definition.
"""
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gate_text

ROOT = pathlib.Path(__file__).resolve().parent.parent
SCAN_DIRS = ("src", "tests", "crates")

# Core symbols that must never be defined in the node. Cloud's list
# (check_core_duplication.py in sweeproute-cloud) plus the node
# grep's extra names (quote_split, validate_webhook_url_with_policy,
# collector_canonical_bytes, verify_collector_change).
CORE_SYMBOLS = [
    "is_safe_ip", "is_safe_ipv4", "validate_webhook_url",
    "validate_webhook_url_with_policy", "validate_resolved_ips",
    "normalize_webhook_host",
    "derive_salt", "compute_create2_address", "derive_deposit_address",
    "encode_sweep_calldata", "encode_sweep_many_calldata",
    "keccak256", "parse_address", "parse_bytes32", "format_eip55",
    "format_bytes32", "normalize_order_id", "derive_invoice_order_id",
    "ceil_bps_fee", "compute_flat_fee", "mul_div_bps", "quote_split",
    "sign_webhook", "verify_webhook", "ct_eq", "next_retry_delay_secs",
    "classify_delivery_outcome", "validate_sweep_batch",
    # Signed-config money/security logic (lives in sweeproute-core).
    "verify_config", "licence_state",
    "validate_policy", "validate_flags_compiled", "canonical_bytes",
    "collector_canonical_bytes", "verify_collector_change",
]
CORE_TYPES = [
    "RateLimiter", "WireConfig", "WireCollectorChange",
    "CollectorPolicy", "PlatformCollectorChange",
]
CORE_CONSTS = [
    "VERIFIED_INIT_CODE_HASH", "VERIFIED_INIT_CODE_HASH_BYTES",
    "MAX_WEBHOOK_ATTEMPTS", "MAX_PLATFORM_FLAT_USD_MICROS",
    "MAX_PLATFORM_FEE_BPS", "MAX_OPERATOR_FEE_BPS", "MAX_BATCH_SIZE",
    "BPS_DENOMINATOR", "USD_MICROS_SCALE", "BASE_MAINNET_USDC",
    "BASE_SEPOLIA_USDC", "BSC_MAINNET_USDT", "BSC_TESTNET_USDT",
]
FEE_ARITHMETIC_RE = re.compile(r"/\s*(10_000|BPS_DENOMINATOR)\b")
# The one named fee-arithmetic exception: file -> function that must
# still exist for the exception to be live.
FEE_ARITHMETIC_EXCEPTIONS = {
    "src/api/wallet_registry.rs": "fiat_fee_minor",
}
# Pinned token addresses are core constants (CORE-7).
TOKEN_LITERALS = [
    "833589fcd6edb6e08f4c7c32d4f71b54bda02913",
    "036cbd53842c5426634e7929541ec2318f3dcf7e",
    "55d398326f99059ff775485246999027b3197955",
    "337610d27c682e347c9cd60bd4b3b107c9d34ddd",
]


def _is_test_path(path, root):
    rel = path.relative_to(root)
    return "tests" in rel.parts or path.name == "tests.rs" or path.name.endswith("_tests.rs")


def _function_span(text, fn_name):
    """(start, end) span of the named function's body in `text`, or
    None when the function is not defined there. The span runs from
    the `fn` keyword to just past the closing brace balancing the
    body's opening brace. Brace matching runs over
    gate_text.mask_noncode output (comments and literal contents
    blanked, offsets preserved, as in gate_text's balanced-brace
    extraction), so braces inside strings or comments cannot
    unbalance it."""
    masked = gate_text.mask_noncode(text)
    m = re.search(rf"\bfn {re.escape(fn_name)}\s*\(", masked)
    if m is None:
        return None
    open_idx = masked.find("{", m.end())
    if open_idx < 0:
        return None
    depth, i, n = 0, open_idx, len(masked)
    while i < n:
        if masked[i] == "{":
            depth += 1
        elif masked[i] == "}":
            depth -= 1
            if depth == 0:
                return (m.start(), i + 1)
        i += 1
    return (m.start(), n)


def check_tree(root):
    errors = []
    for base in SCAN_DIRS:
        base_path = root / base
        if not base_path.is_dir():
            continue
        for f in sorted(base_path.rglob("*.rs")):
            if "target" in f.parts:
                continue
            rel = f.relative_to(root).as_posix()
            text = f.read_text(errors="replace")
            # 1. Core symbol definitions (anywhere, tests included:
            # a copy in a test is still a copy waiting to be used).
            for sym in CORE_SYMBOLS:
                if re.search(rf"\bfn {sym}\s*\(", text):
                    errors.append(f"{rel}: defines core symbol {sym} (ratchet-zero; consume sweeproute-core)")
            for ty in CORE_TYPES:
                if re.search(rf"\b(struct|impl|enum) {ty}\b", text):
                    errors.append(f"{rel}: defines core type {ty} (ratchet-zero; consume sweeproute-core)")
            # 2. Re-declared core constants.
            if re.search(r"const (" + "|".join(CORE_CONSTS) + r")\s*:", text):
                errors.append(f"{rel}: re-declares a shared-core constant")
            if _is_test_path(f, root):
                continue
            prod = gate_text.production_text(text)
            # 3. Fee arithmetic in production code. The one named
            # exception is function-scoped (audit F2): only
            # arithmetic inside the excepted function's own body
            # span is exempt; arithmetic anywhere else in that file
            # fails, and a missing excepted function is a stale
            # exception.
            exc_fn = FEE_ARITHMETIC_EXCEPTIONS.get(rel)
            if exc_fn is not None:
                span = _function_span(prod, exc_fn)
                if span is None:
                    errors.append(f"{rel}: fee-arithmetic exception is stale: {exc_fn} no longer exists; remove the exception from scripts/check_core_duplication.py")
                else:
                    outside = prod[:span[0]] + prod[span[1]:]
                    if FEE_ARITHMETIC_RE.search(outside):
                        errors.append(f"{rel}: bps fee arithmetic outside shared core and outside the excepted function {exc_fn} (a money rule at a call site; the exception covers only the {exc_fn} function body)")
            elif FEE_ARITHMETIC_RE.search(prod):
                errors.append(f"{rel}: bps fee arithmetic outside shared core (a money rule at a call site)")
            # 4. Pinned token-address literals in production code.
            lowered = prod.lower()
            for lit in TOKEN_LITERALS:
                if lit in lowered:
                    errors.append(f"{rel}: pinned token address literal in production code (single source is shared core, CORE-7)")
    # A live exception whose file vanished is stale too.
    for rel, fn_name in FEE_ARITHMETIC_EXCEPTIONS.items():
        if not (root / rel).is_file():
            errors.append(f"{rel}: fee-arithmetic exception names a missing file ({fn_name}); remove the exception")
    # 5. Exactly one pinned core rev line in the workspace Cargo.toml.
    cargo = (root / "Cargo.toml").read_text() if (root / "Cargo.toml").is_file() else ""
    pins = re.findall(r'sweeproute-core = \{ git = "https://github\.com/sohail-adnan/sweeproute-core", rev = "[0-9a-f]{40}"', cargo)
    if len(pins) != 1:
        errors.append(f"Cargo.toml: expected exactly 1 pinned sweeproute-core rev line, found {len(pins)}")
    return errors


def _self_test():
    import tempfile
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        (root / "src").mkdir(parents=True)
        # The pin literal is assembled from parts: the single-home
        # pin gate forbids a copied pin anywhere outside Cargo.toml,
        # including in this script's self-test fixture.
        pin = "1991dbf9" + "eb48b1c474900ecf4d2a43fe6dd1c48e"
        (root / "Cargo.toml").write_text(
            'sweeproute-core = { git = "https://github.com/sohail-adnan/sweeproute-core", rev = "' + pin + '", features = ["signedconfig-serde"] }\n')
        clean = root / "src" / "clean.rs"
        clean.write_text("pub fn local_helper(x: u64) -> u64 { x + 1 }\n")
        # The exception file exists in the real tree; mirror it so
        # the stale-exception check has its live target.
        exc0 = root / "src" / "api" / "wallet_registry.rs"
        exc0.parent.mkdir(parents=True)
        exc0.write_text("fn fiat_fee_minor(a: u64) -> u64 { a }\n")
        assert check_tree(root) == [], f"clean tree must pass: {check_tree(root)}"

        bad = root / "src" / "bad.rs"
        bad.write_text("pub fn ceil_bps_fee(a: u128, b: u16) -> u128 { a }\n")
        assert any("ceil_bps_fee" in e for e in check_tree(root)), "core definition must be caught"
        bad.write_text("pub fn local(x: u64, bps: u64) -> u64 { x * bps / 10_000 }\n")
        assert any("fee arithmetic" in e for e in check_tree(root)), "fee arithmetic must be caught"
        bad.write_text("pub const BPS_DENOMINATOR: u64 = 10_000;\n")
        assert any("re-declares" in e for e in check_tree(root)), "const redeclare must be caught"
        bad.write_text('pub fn local() -> &\'static str { "0x833589fcd6edb6e08f4c7c32d4f71b54bda02913" }\n')
        assert any("token address literal" in e for e in check_tree(root)), "token literal must be caught"
        # The same literal inside a #[cfg(test)] module is a test
        # assertion, not production code, and passes.
        bad.write_text('#[cfg(test)]\nmod tests {\n    fn t() { let _ = "0x833589fcd6edb6e08f4c7c32d4f71b54bda02913"; }\n}\npub fn local() -> u32 { 1 }\n')
        assert check_tree(root) == [], f"test-only literal must pass: {check_tree(root)}"
        bad.unlink()

        # The exception file: fee arithmetic inside fiat_fee_minor
        # passes; a core definition there still fails; arithmetic
        # after the function is removed makes the exception stale.
        exc = root / "src" / "api" / "wallet_registry.rs"
        exc.write_text("fn fiat_fee_minor(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\n")
        assert check_tree(root) == [], f"named exception must pass: {check_tree(root)}"
        # F2 (audit): the exception is function-scoped, not
        # file-scoped — fee arithmetic planted in a SECOND function
        # in the same file must fail, even though fiat_fee_minor
        # and its own arithmetic are present and unchanged.
        exc.write_text("fn fiat_fee_minor(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\nfn other_fee(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\n")
        assert any("outside the excepted function" in e for e in check_tree(root)), f"arithmetic in a second function in the exception file must fail: {check_tree(root)}"
        # Arithmetic before the excepted function fails too.
        exc.write_text("fn other_fee(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\nfn fiat_fee_minor(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\n")
        assert any("outside the excepted function" in e for e in check_tree(root)), "arithmetic before the excepted function must fail"
        exc.write_text("fn fiat_fee_minor(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\n")
        assert check_tree(root) == [], f"arithmetic inside fiat_fee_minor alone must pass again: {check_tree(root)}"
        exc.write_text("fn fiat_fee_minor(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\nfn ceil_bps_fee(a: u128, b: u16) -> u128 { a }\n")
        assert any("ceil_bps_fee" in e for e in check_tree(root)), "exception must not cover core definitions"
        exc.write_text("fn other(a: u64, bps: u64) -> u64 { a * bps / 10_000 }\n")
        assert any("stale" in e for e in check_tree(root)), "stale exception must fail"
    print("core duplication gate self-test OK")
    return 0


def main():
    if "--self-test" in sys.argv:
        return _self_test()
    errors = check_tree(ROOT)
    if errors:
        print("CORE DUPLICATION GATE FAILED (ratchet-zero):")
        for e in errors:
            print(" -", e)
        return 1
    print("CORE DUPLICATION GATE OK (zero core duplicates, fee arithmetic or token literals outside shared core; one named exception: fiat_fee_minor)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
