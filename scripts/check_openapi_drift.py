#!/usr/bin/env python3
"""OpenAPI anti-drift gate (N-O1, CI step `ci_openapi_drift`).

Stdlib only; fails closed. Stage 1 scope — checks the converted
invoice/checkout family only, designed to extend family by family
(each later stage adds its family to CONVERTED below):

  (a) Document versus routes: every route in CONVERTED has a
      `#[utoipa::path(...)]` annotation with exactly that method
      and path, and no other `utoipa::path` annotation exists in
      `src/` (a new annotation is a controlled change: extend
      CONVERTED in the same PR).
  (b) Declared security versus applied security: for each
      converted handler, the annotation's `security((...))`
      scheme must match the auth the handler body actually
      applies — `x-api-key` header read -> `api_key`,
      `require_auth(...)` call -> `session_bearer`, neither ->
      no security declared (public route).
  (c) Schemas versus validation: each converted request DTO
      must derive all three of `schemars::JsonSchema`,
      `utoipa::ToSchema` and (behind the validation feature)
      `garde::Validate`, so the document schema and the boundary
      validation always describe the same struct. Field-level
      agreement is proven at runtime by the Rust tests in
      `src/api/openapi.rs`.
  (d) The document is served live: `src/api.rs` mounts it via
      `openapi::mount_document`, the literal document path is
      `/api/v1/openapi.json`, the API version constant is
      `1.0.0`, utoipa / utoipa-axum stay exact-pinned in
      Cargo.toml, and no `validation-openapi` feature flag exists
      (the December design's default-off flag is superseded by
      Sohail's 2027-01-02 amendment).
"""
from __future__ import annotations

import argparse
import pathlib
import re
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent

# (method, path, handler fn, defining file, expected security scheme or None)
CONVERTED = [
    ("POST", "/api/v1/invoices", "create_payment_via_api_key", "src/api/merchant.rs", "api_key"),
    ("POST", "/api/payments", "create_payment", "src/api/merchant.rs", "session_bearer"),
    ("GET", "/api/payments", "list_payments", "src/api/checkout.rs", "session_bearer"),
    ("GET", "/api/checkout/{id}", "public_checkout", "src/api/checkout.rs", None),
    ("GET", "/api/checkout/{id}/qr.svg", "public_checkout_qr_svg", "src/api/checkout.rs", None),
]

REQUEST_DTOS = [
    ("ApiInvoiceReq", "src/api/merchant.rs"),
    ("CreatePaymentReq", "src/api/terms.rs"),
]

EXPECTED_PINS = ['utoipa = { version = "=6.0.0"', 'utoipa-axum = { version = "=0.3.0"']


def _balanced(text: str, open_idx: int) -> tuple[str, int]:
    depth = 0
    in_str = False
    esc = False
    i = open_idx
    while i < len(text):
        ch = text[i]
        if in_str:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
        else:
            if ch == '"':
                in_str = True
            elif ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
                if depth == 0:
                    return text[open_idx + 1 : i], i
        i += 1
    raise ValueError("unbalanced parentheses")


def find_annotations(text: str) -> list[dict]:
    """All `#[utoipa::path(...)]` annotations with the fn they annotate."""
    out = []
    for m in re.finditer(r"#\[utoipa::path\(", text):
        args, end = _balanced(text, m.end() - 1)
        rest = text[end + 1 : end + 400]
        fn_match = re.search(r"(?:pub(?:\([^)]*\))?\s+)?async fn\s+(\w+)", rest)
        method_match = re.match(r"\s*(get|post|put|delete|patch)\b", args)
        path_match = re.search(r'path\s*=\s*"([^"]+)"', args)
        sec_match = re.search(r'security\(\("([^"]+)"', args)
        out.append(
            {
                "method": method_match.group(1).upper() if method_match else None,
                "path": path_match.group(1) if path_match else None,
                "security": sec_match.group(1) if sec_match else None,
                "fn": fn_match.group(1) if fn_match else None,
                "args": args,
            }
        )
    return out


def handler_body(text: str, fn_name: str) -> str:
    """The annotated fn's body text (up to the next top-level fn)."""
    m = re.search(rf"async fn {re.escape(fn_name)}\s*\(", text)
    if not m:
        return ""
    start = m.start()
    nxt = re.search(r"\n(?:pub|#\[)", text[start + 10 :])
    end = start + 10 + nxt.start() if nxt else len(text)
    return text[start:end]


def check(root: pathlib.Path) -> list[str]:
    errs: list[str] = []
    src = root / "src"
    annotations: list[dict] = []
    file_texts: dict[str, str] = {}
    for rs in sorted(src.rglob("*.rs")):
        if rs.name == "tests.rs" or "_tests" in rs.as_posix():
            continue
        text = rs.read_text(encoding="utf-8")
        file_texts[rs.relative_to(root).as_posix()] = text
        for ann in find_annotations(text):
            ann["file"] = rs.relative_to(root).as_posix()
            annotations.append(ann)

    # (a) document versus routes, both directions
    expected = {(m, p) for (m, p, *_rest) in CONVERTED}
    found = {(a["method"], a["path"]) for a in annotations}
    for m, p in sorted(expected - found):
        errs.append(f"converted route missing utoipa::path annotation: {m} {p}")
    for m, p in sorted(found - expected):
        errs.append(
            f"utoipa::path annotation outside the converted set (extend CONVERTED in this gate when a family converts): {m} {p}"
        )

    # (b) declared security versus applied security
    for method, path, fn, rel, scheme in CONVERTED:
        ann = next(
            (a for a in annotations if a["method"] == method and a["path"] == path),
            None,
        )
        if ann is None:
            continue
        if ann["fn"] != fn:
            errs.append(f"{method} {path}: annotation is on {ann['fn']}, expected handler {fn}")
        if ann["security"] != scheme:
            errs.append(
                f"{method} {path}: declared security {ann['security']!r} != expected {scheme!r}"
            )
        body = handler_body(file_texts.get(rel, ""), fn)
        if not body:
            errs.append(f"{method} {path}: handler {fn} not found in {rel}")
            continue
        if scheme == "api_key" and "x-api-key" not in body:
            errs.append(f"{method} {path}: declares api_key but handler never reads the x-api-key header")
        if scheme == "session_bearer" and "require_auth" not in body:
            errs.append(f"{method} {path}: declares session_bearer but handler never calls require_auth")
        if scheme is None and ("require_auth" in body or "x-api-key" in body):
            errs.append(f"{method} {path}: handler applies auth but declares no security scheme")

    # (c) schemas versus validation wiring on converted DTOs
    for dto, rel in REQUEST_DTOS:
        text = file_texts.get(rel, "")
        m = re.search(rf"struct {dto}\b", text)
        if not m:
            errs.append(f"converted DTO {dto} not found in {rel}")
            continue
        header = text[max(0, m.start() - 400) : m.start()]
        for needle in ["schemars::JsonSchema", "utoipa::ToSchema", "garde::Validate"]:
            if needle not in header:
                errs.append(f"converted DTO {dto} in {rel} is missing derive/wiring: {needle}")

    # (d) live document, version, pins, no superseded flag
    api_rs = file_texts.get("src/api.rs", "")
    if "openapi::mount_document" not in api_rs:
        errs.append("src/api.rs does not mount the live OpenAPI document")
    openapi_rs = file_texts.get("src/api/openapi.rs", "")
    if '"/api/v1/openapi.json"' not in openapi_rs:
        errs.append("document route literal /api/v1/openapi.json missing in src/api/openapi.rs")
    if 'API_VERSION: &str = "1.0.0"' not in openapi_rs:
        errs.append("API version constant 1.0.0 missing in src/api/openapi.rs")
    cargo = (root / "Cargo.toml").read_text(encoding="utf-8")
    for pin in EXPECTED_PINS:
        if pin not in cargo:
            errs.append(f"Cargo.toml exact pin missing: {pin}")
    if "validation-openapi" in cargo:
        errs.append("superseded default-off feature flag `validation-openapi` must not return")
    return errs


def _self_test() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "src" / "api").mkdir(parents=True)
        (root / "Cargo.toml").write_text(
            'utoipa = { version = "=6.0.0", features = [] }\n'
            'utoipa-axum = { version = "=0.3.0" }\n',
            encoding="utf-8",
        )
        (root / "src" / "api.rs").write_text(
            "let router = openapi::mount_document(router, &spec);\n", encoding="utf-8"
        )
        (root / "src" / "api" / "openapi.rs").write_text(
            'pub(super) const API_VERSION: &str = "1.0.0";\n'
            '.route("/api/v1/openapi.json", get(serve_document))\n',
            encoding="utf-8",
        )
        merchant = (
            '#[derive(Deserialize, schemars::JsonSchema, utoipa::ToSchema)]\n'
            '#[cfg_attr(feature = "validation", derive(garde::Validate))]\n'
            "pub(super) struct ApiInvoiceReq { base_amount: String }\n\n"
            '#[utoipa::path(post, path = "/api/v1/invoices", security(("api_key" = [])))]\n'
            "pub(super) async fn create_payment_via_api_key(headers: HeaderMap) {\n"
            '    let key = headers.get("x-api-key");\n}\n\n'
            '#[utoipa::path(post, path = "/api/payments", security(("session_bearer" = [])))]\n'
            "pub(super) async fn create_payment(headers: HeaderMap) {\n"
            "    let claims = require_auth(&state, &headers).await?;\n}\n"
        )
        (root / "src" / "api" / "merchant.rs").write_text(merchant, encoding="utf-8")
        checkout = (
            '#[utoipa::path(get, path = "/api/payments", security(("session_bearer" = [])))]\n'
            "pub(super) async fn list_payments(headers: HeaderMap) {\n"
            "    let claims = require_auth(&state, &headers).await?;\n}\n\n"
            '#[utoipa::path(get, path = "/api/checkout/{id}")]\n'
            "pub(super) async fn public_checkout() {}\n\n"
            '#[utoipa::path(get, path = "/api/checkout/{id}/qr.svg")]\n'
            "pub(super) async fn public_checkout_qr_svg() {}\n"
        )
        (root / "src" / "api" / "checkout.rs").write_text(checkout, encoding="utf-8")
        (root / "src" / "api" / "terms.rs").write_text(
            '#[derive(Deserialize, schemars::JsonSchema, utoipa::ToSchema)]\n'
            '#[cfg_attr(feature = "validation", derive(garde::Validate))]\n'
            "pub(super) struct CreatePaymentReq { base_amount: String }\n",
            encoding="utf-8",
        )
        errs = check(root)
        assert not errs, f"valid fixture must pass: {errs}"

        # Declared-vs-applied mismatch must fail.
        (root / "src" / "api" / "merchant.rs").write_text(
            merchant.replace('security(("api_key" = []))', 'security(("session_bearer" = []))'),
            encoding="utf-8",
        )
        errs = check(root)
        assert any("declared security" in e for e in errs), errs
        (root / "src" / "api" / "merchant.rs").write_text(merchant, encoding="utf-8")

        # A missing annotation (document/route drift) must fail.
        (root / "src" / "api" / "checkout.rs").write_text(
            checkout.replace('#[utoipa::path(get, path = "/api/checkout/{id}")]\n', ""),
            encoding="utf-8",
        )
        errs = check(root)
        assert any("missing utoipa::path" in e for e in errs), errs
    print("openapi drift self-test OK")


def main() -> int:
    parser = argparse.ArgumentParser(description="OpenAPI anti-drift gate (N-O1).")
    parser.add_argument("--self-test", action="store_true", help="Run built-in gate self-tests")
    args = parser.parse_args()
    if args.self_test:
        _self_test()
        return 0
    errs = check(ROOT)
    if errs:
        print("OPENAPI DRIFT GATE FAILED:")
        for e in errs:
            print(f" - {e}")
        return 1
    print(
        f"openapi drift: converted={len(CONVERTED)} routes, declared-vs-applied security OK, "
        "schema/validation wiring OK, live document mount OK"
    )
    print("OPENAPI DRIFT GATE OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
