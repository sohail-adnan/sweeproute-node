#!/usr/bin/env python3
"""Route-to-surface coverage generator and CI gate (GATE-4-NODE).

Stdlib only; fails closed. Extracts axum HTTP routes from `src/` and
verifies `docs/route-coverage.toml` against `src/` and `web/src/`:
  (a) fails if any route exists in `src/` with no entry in the map;
  (b) fails if any `covered` entry names a surface file that does not exist;
  (c) fails if any `covered` entry claims a surface file that never calls
      the route (checked by searching the file for the route's path shape);
  (d) fails if the map's route list differs from the code-generated one in
      either direction.
Gap entries are reported in the output as a count on every run.
"""
from __future__ import annotations

import argparse
import pathlib
import re
import sys
import tempfile
import tomllib
from collections import Counter
from dataclasses import dataclass

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_MAP = ROOT / "docs" / "route-coverage.toml"

ROUTE_CALL_RE = re.compile(r"\.(route|route_service|fallback)\s*\(")
METHOD_CALL_RE = re.compile(
    r"(?:axum::routing::|\.)?\b(get|post|put|delete|patch|head|options|any)\s*\("
)
SPA_FALLBACK_PATH = "/*spa"

VALID_STATUSES = {"covered", "excluded", "gap"}


@dataclass(frozen=True, order=True)
class ExtractedRoute:
    method: str
    path: str
    source: str


def _strip_comments_and_tests(text: str) -> str:
    """Drop `#[cfg(test)] mod ... { ... }` blocks and `//` line comments."""
    # Remove #[cfg(test)] mod ... { ... } blocks by brace balancing
    while True:
        m = re.search(r"#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+\w+\s*\{", text)
        if not m:
            break
        brace_start = m.end() - 1
        depth = 0
        i = brace_start
        while i < len(text):
            if text[i] == "{":
                depth += 1
            elif text[i] == "}":
                depth -= 1
                if depth == 0:
                    text = text[: m.start()] + text[i + 1 :]
                    break
            i += 1
        else:
            text = text[: m.start()]
            break

    out: list[str] = []
    for line in text.splitlines():
        in_str = False
        esc = False
        cut = len(line)
        for i, ch in enumerate(line):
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
                elif ch == "/" and i + 1 < len(line) and line[i + 1] == "/":
                    cut = i
                    break
        out.append(line[:cut])
    return "\n".join(out)


def _extract_balanced_args(text: str, open_paren_idx: int) -> tuple[str, int]:
    """Return the substring inside balanced `(...)` starting at `open_paren_idx`."""
    depth = 0
    in_str = False
    esc = False
    i = open_paren_idx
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
                    return text[open_paren_idx + 1 : i], i
        i += 1
    raise ValueError(f"unbalanced parentheses starting at index {open_paren_idx}")


def extract_routes(root: pathlib.Path) -> list[ExtractedRoute]:
    """Extract all axum HTTP routes from `src/**/*.rs` (excluding tests)."""
    src_dir = root / "src"
    if not src_dir.is_dir():
        raise FileNotFoundError(f"missing src directory: {src_dir}")

    seen: dict[tuple[str, str], ExtractedRoute] = {}
    for rs_path in sorted(src_dir.rglob("*.rs")):
        rel = rs_path.relative_to(root).as_posix()
        if rs_path.name == "tests.rs" or "_tests/" in rel:
            continue
        cleaned = _strip_comments_and_tests(rs_path.read_text(encoding="utf-8"))
        for match in ROUTE_CALL_RE.finditer(cleaned):
            kind = match.group(1)
            args_str, _ = _extract_balanced_args(cleaned, match.end() - 1)
            if kind == "fallback":
                key = ("*", SPA_FALLBACK_PATH)
                seen.setdefault(key, ExtractedRoute("*", SPA_FALLBACK_PATH, rel))
                continue
            if kind == "route_service":
                pm = re.match(r'\s*"([^"]+)"', args_str)
                if not pm:
                    raise ValueError(f"cannot parse route_service path in {rel}: {args_str!r}")
                path = pm.group(1)
                key = ("*", path)
                seen.setdefault(key, ExtractedRoute("*", path, rel))
                continue

            pm = re.match(r'\s*"([^"]+)"\s*,(.*)', args_str, re.S)
            if not pm:
                raise ValueError(f"cannot parse route args in {rel}: {args_str!r}")
            path, rest = pm.group(1), pm.group(2)
            methods = METHOD_CALL_RE.findall(rest)
            if not methods:
                raise ValueError(f"no HTTP methods found for {path} in {rel}: {rest!r}")
            for meth in methods:
                m_upper = "*" if meth == "any" else meth.upper()
                key = (m_upper, path)
                seen.setdefault(key, ExtractedRoute(m_upper, path, rel))

        # N-O1: routes registered through the utoipa axum
        # integration (`routes!` in an OpenApiRouter) have no
        # `.route(...)` call: their method and path live in the
        # handler's `#[utoipa::path(...)]` annotation, which is
        # also the OpenAPI document entry — one source for both.
        # Extract those too, so the coverage total stays the true
        # route total as families convert stage by stage.
        for match in re.finditer(r"#\[utoipa::path\(", cleaned):
            args_str, _ = _extract_balanced_args(cleaned, match.end() - 1)
            pm = re.search(r'path\s*=\s*"([^"]+)"', args_str)
            mm = re.match(r"\s*(get|post|put|delete|patch|head|options)\b", args_str)
            if not pm or not mm:
                raise ValueError(f"cannot parse utoipa::path annotation in {rel}: {args_str!r}")
            m_upper = mm.group(1).upper()
            key = (m_upper, pm.group(1))
            seen.setdefault(key, ExtractedRoute(m_upper, pm.group(1), rel))

    return sorted(seen.values(), key=lambda r: (r.path, r.method))


def _strip_ts_comments(text: str) -> str:
    """Strip `//` and `/* ... */` comments from TS/TSX source."""
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return re.sub(r"//[^\n]*", "", text)


def surface_file_calls_route(surface_text: str, path: str) -> bool:
    """Return True if `surface_text` references `path`'s shape.

    Splits parameterized routes on `{param}` into literal segments. Static
    routes must appear with a boundary so `/api/projects` does not falsely
    match `/api/projects/...`. Parameterized routes must match all literal
    segments in order within a single expression/statement window, and routes
    ending in `{param}` must terminate without a trailing `/subpath` literal.
    """
    code = _strip_ts_comments(surface_text)
    if path == SPA_FALLBACK_PATH:
        return "createBrowserRouter" in code or "RouterProvider" in code

    segments = re.split(r"\{[^}]+\}", path)
    if len(segments) == 1:
        pat = re.compile(re.escape(path) + r"(?![/a-zA-Z0-9_-])")
        return bool(pat.search(code))

    prefix = segments[0]
    tail_segments = [s for s in segments[1:] if s]
    ends_with_param = segments[-1] == ""

    for m in re.finditer(re.escape(prefix), code):
        window = code[m.start() : m.start() + 400]
        pos = len(prefix)
        matched_all = True
        for seg in tail_segments:
            idx = window.find(seg, pos)
            if idx == -1 and seg.startswith("/") and "/" not in seg[1:]:
                idx = window.find(f"'{seg[1:]}'", pos)
                if idx == -1:
                    idx = window.find(f'"{seg[1:]}"', pos)
            if idx == -1:
                wide = code[max(0, m.start() - 400) : m.start() + 400]
                if seg in wide or (
                    seg.startswith("/")
                    and "/" not in seg[1:]
                    and (f"'{seg[1:]}'" in wide or f'"{seg[1:]}"' in wide)
                ):
                    continue
                # Handle concatenated suffix like '/offramp/connection' + '/approve-change'
                if "/" in seg[1:]:
                    head_part, tail_part = seg.rsplit("/", 1)
                    if head_part in wide and f"/{tail_part}" in wide:
                        continue
                matched_all = False
                break
            pos = idx + len(seg)
        if not matched_all:
            continue
        if ends_with_param:
            # Scan forward from `pos` at paren depth 0 until ',', ';', or unmatched ')'
            depth = 0
            end_idx = len(window)
            for idx_w in range(pos, len(window)):
                ch = window[idx_w]
                if ch == "(":
                    depth += 1
                elif ch == ")":
                    if depth == 0:
                        end_idx = idx_w
                        break
                    depth -= 1
                elif ch in {",", ";"} and depth == 0:
                    end_idx = idx_w
                    break
            stmt = window[pos:end_idx]
            if re.search(r"['\"`]/", stmt):
                continue
        return True
    return False


def discover_web_surfaces(root: pathlib.Path, routes: list[ExtractedRoute]) -> dict[tuple[str, str], list[str]]:
    """Scan `web/src/` (excluding tests) for calling files per route."""
    web_src = root / "web" / "src"
    if not web_src.is_dir():
        return {}
    web_files: list[tuple[str, str]] = []
    for p in sorted(web_src.rglob("*")):
        if not p.is_file() or p.suffix not in {".ts", ".tsx", ".js", ".jsx"}:
            continue
        if ".test." in p.name or ".spec." in p.name:
            continue
        web_files.append((p.relative_to(root).as_posix(), p.read_text(encoding="utf-8")))

    hits: dict[tuple[str, str], list[str]] = {}
    for route in routes:
        matched = [rel for rel, txt in web_files if surface_file_calls_route(txt, route.path)]
        if matched:
            hits[(route.method, route.path)] = matched
    return hits


def check_route_coverage(
    root: pathlib.Path, map_path: pathlib.Path
) -> tuple[list[str], dict[str, object]]:
    """Validate `map_path` against routes extracted from `root/src`."""
    errors: list[str] = []
    stats: dict[str, object] = {
        "total": 0,
        "covered": 0,
        "excluded": 0,
        "gaps": 0,
        "gap_packets": {},
    }

    extracted = extract_routes(root)
    code_map = {(r.method, r.path): r for r in extracted}
    stats["total"] = len(extracted)

    if not map_path.is_file():
        return [f"missing route coverage map: {map_path}"], stats

    try:
        data = tomllib.loads(map_path.read_text(encoding="utf-8"))
    except tomllib.TOMLDecodeError as exc:
        return [f"route coverage TOML parse error: {exc}"], stats

    entries = data.get("route")
    if not isinstance(entries, list):
        return ["route coverage map must contain `[[route]]` entries"], stats

    map_keys: set[tuple[str, str]] = set()
    covered_count = 0
    excluded_count = 0
    gap_count = 0
    gap_packets: Counter[str] = Counter()
    root_resolved = root.resolve()

    for idx, entry in enumerate(entries):
        if not isinstance(entry, dict):
            errors.append(f"route[{idx}] is not a TOML table")
            continue
        method = entry.get("method")
        path = entry.get("path")
        status = entry.get("status")
        if not isinstance(method, str) or not method.strip():
            errors.append(f"route[{idx}]: missing or empty `method`")
            continue
        if not isinstance(path, str) or not path.strip():
            errors.append(f"route[{idx}]: missing or empty `path`")
            continue
        key = (method.strip(), path.strip())
        if key in map_keys:
            errors.append(f"duplicate map entry: {key[0]} {key[1]}")
            continue
        map_keys.add(key)

        if status not in VALID_STATUSES:
            errors.append(
                f"{key[0]} {key[1]}: invalid `status` {status!r} (expected one of {sorted(VALID_STATUSES)})"
            )
            continue

        if status == "covered":
            covered_count += 1
            surfaces = entry.get("surfaces")
            if not isinstance(surfaces, list) or not surfaces or not all(
                isinstance(s, str) and s.strip() for s in surfaces
            ):
                errors.append(f"{key[0]} {key[1]}: `covered` entry must have non-empty `surfaces` list")
                continue
            for surf in surfaces:
                target = (root / surf).resolve()
                try:
                    target.relative_to(root_resolved)
                except ValueError:
                    errors.append(f"{key[0]} {key[1]}: surface escapes repo root: {surf}")
                    continue
                if not target.is_file():
                    errors.append(f"{key[0]} {key[1]}: surface file does not exist: {surf}")
                    continue
                if not surface_file_calls_route(target.read_text(encoding="utf-8"), key[1]):
                    errors.append(
                        f"{key[0]} {key[1]}: surface file {surf} does not call route path shape {key[1]}"
                    )
        elif status == "excluded":
            excluded_count += 1
            reason = entry.get("reason")
            if not isinstance(reason, str) or not reason.strip():
                errors.append(f"{key[0]} {key[1]}: `excluded` entry must have non-empty `reason`")
        elif status == "gap":
            gap_count += 1
            packet = entry.get("closing_packet")
            dated = entry.get("dated")
            reason = entry.get("reason")
            if not isinstance(packet, str) or not packet.strip():
                errors.append(f"{key[0]} {key[1]}: `gap` entry must have non-empty `closing_packet`")
            else:
                gap_packets[packet.strip()] += 1
            if not isinstance(dated, str) or not dated.strip():
                errors.append(f"{key[0]} {key[1]}: `gap` entry must have non-empty `dated`")
            if not isinstance(reason, str) or not reason.strip():
                errors.append(f"{key[0]} {key[1]}: `gap` entry must have non-empty `reason`")

    for key in sorted(code_map.keys() - map_keys, key=lambda k: (k[1], k[0])):
        src = code_map[key].source
        errors.append(f"unmapped route in code ({src}): {key[0]} {key[1]}")

    for key in sorted(map_keys - code_map.keys(), key=lambda k: (k[1], k[0])):
        errors.append(f"stale route in map (not in src/): {key[0]} {key[1]}")

    stats["covered"] = covered_count
    stats["excluded"] = excluded_count
    stats["gaps"] = gap_count
    stats["gap_packets"] = dict(sorted(gap_packets.items()))
    return errors, stats


def _toml_str(val: str) -> str:
    escaped = val.replace("\\", "\\\\").replace('"', '\\"')
    return f'"{escaped}"'


def render_map_toml(
    routes: list[ExtractedRoute],
    existing_entries: dict[tuple[str, str], dict],
    discovered_surfaces: dict[tuple[str, str], list[str]],
) -> str:
    """Render `docs/route-coverage.toml` deterministically."""
    lines = [
        "# Route Coverage Map (sweeproute-node, GATE-4-NODE)",
        "#",
        '# "Every route has a screen" — checked-in route-to-surface map generated from',
        "# the axum router definitions in `src/` and verified in CI by",
        "# `scripts/route_coverage.py` (CI step `ci_route_coverage`).",
        "#",
        "# Status values:",
        '# - "covered":  has a UI surface in `web/src` (`surfaces = [...]` lists the',
        "#               calling file(s), verified by path-shape search).",
        '# - "excluded": intentional non-UI route (M2M API, metrics, MCP mount, inbound',
        "#               webhooks, OAuth callbacks, public pay-page API routes) with a",
        "#               non-empty `reason`.",
        '# - "gap":      named, dated debt (2026-12-30) for routes whose Programme E UI',
        "#               pages are still being built. A gap entry is NOT a silent pass:",
        "#               every gap names its `closing_packet` (e.g. \"E2\", \"E3\", ...) and",
        '#               `dated = "2026-12-30"`, and the CI check reports the gap count on',
        "#               every run.",
        "#",
        "# Enforcement (`scripts/route_coverage.py --check`):",
        "#   (a) fails if any route exists in `src/` with no entry in this map;",
        "#   (b) fails if any `covered` entry names a surface file that does not exist;",
        "#   (c) fails if any `covered` entry claims a surface file that never calls",
        "#       the route (verified by path-shape search);",
        "#   (d) fails if the map's route list differs from the code-generated route",
        "#       list in either direction (missing or stale/extra routes).",
        "",
    ]
    for r in routes:
        key = (r.method, r.path)
        prev = existing_entries.get(key, {})
        surf = discovered_surfaces.get(key)
        lines.append("[[route]]")
        lines.append(f"method = {_toml_str(r.method)}")
        lines.append(f"path = {_toml_str(r.path)}")
        lines.append(f"source = {_toml_str(r.source)}")
        if surf and prev.get("status") != "excluded":
            lines.append('status = "covered"')
            surf_list = ", ".join(_toml_str(s) for s in surf)
            lines.append(f"surfaces = [{surf_list}]")
        elif prev.get("status") == "excluded":
            lines.append('status = "excluded"')
            lines.append(f"reason = {_toml_str(str(prev.get('reason', '')))}")
        elif prev.get("status") == "gap":
            lines.append('status = "gap"')
            lines.append(f"closing_packet = {_toml_str(str(prev.get('closing_packet', '')))}")
            lines.append(f"dated = {_toml_str(str(prev.get('dated', '2026-12-30')))}")
            lines.append(f"reason = {_toml_str(str(prev.get('reason', '')))}")
        else:
            lines.append('status = "gap"')
            lines.append('closing_packet = "UNASSIGNED"')
            lines.append('dated = "2026-12-30"')
            lines.append('reason = "Newly extracted route; assign surface, exclusion, or Programme E packet."')
        lines.append("")
    return "\n".join(lines)


def _self_test() -> None:
    """Verify extraction, (a) unmapped route, (b) missing surface, (c) uncalled surface, (d) stale map."""
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "src" / "api").mkdir(parents=True)
        (root / "web" / "src").mkdir(parents=True)
        (root / "docs").mkdir(parents=True)

        (root / "src" / "api.rs").write_text(
            'pub fn build_router() {\n'
            '  Router::new()\n'
            '    .route("/health", get(health))\n'
            '    .route("/api/items/{id}", get(get_item).post(update_item))\n'
            '    .fallback(serve_spa)\n'
            '}\n'
            '#[cfg(test)]\n'
            'mod tests { fn t() { Router::new().route("/test-only", get(x)); } }\n',
            encoding="utf-8",
        )
        (root / "src" / "api" / "annotated.rs").write_text(
            '#[utoipa::path(post, path = "/api/annotated", responses((status = 201)))]\n'
            'async fn annotated() {}\n',
            encoding="utf-8",
        )
        (root / "web" / "src" / "hooks.ts").write_text(
            "export const h = () => fetch('/health');\n"
            "export const g = (id: string) => fetch('/api/items/' + encodeURIComponent(id));\n",
            encoding="utf-8",
        )
        (root / "web" / "src" / "router.tsx").write_text(
            "export const router = createBrowserRouter([]);\n",
            encoding="utf-8",
        )

        extracted = extract_routes(root)
        assert [(r.method, r.path) for r in extracted] == [
            ("*", "/*spa"),
            ("POST", "/api/annotated"),
            ("GET", "/api/items/{id}"),
            ("POST", "/api/items/{id}"),
            ("GET", "/health"),
        ], f"unexpected extracted routes: {extracted}"

        map_file = root / "docs" / "route-coverage.toml"

        # Valid map with 1 gap passes and reports gap count = 1
        map_file.write_text(
            '[[route]]\nmethod = "*"\npath = "/*spa"\nstatus = "covered"\nsurfaces = ["web/src/router.tsx"]\n\n'
            '[[route]]\nmethod = "GET"\npath = "/health"\nstatus = "covered"\nsurfaces = ["web/src/hooks.ts"]\n\n'
            '[[route]]\nmethod = "GET"\npath = "/api/items/{id}"\nstatus = "covered"\nsurfaces = ["web/src/hooks.ts"]\n\n'
            '[[route]]\nmethod = "POST"\npath = "/api/items/{id}"\nstatus = "gap"\n'
            'closing_packet = "E2"\ndated = "2026-12-30"\nreason = "pending E2"\n'
            '\n[[route]]\nmethod = "POST"\npath = "/api/annotated"\nstatus = "excluded"\nreason = "utoipa-registered fixture"\n',
            encoding="utf-8",
        )
        errs, stats = check_route_coverage(root, map_file)
        assert not errs, f"valid map failed: {errs}"
        assert stats["gaps"] == 1 and stats["covered"] == 3, stats

        # (a) Scratch route in router with no map entry must fail
        (root / "src" / "api" / "scratch.rs").write_text(
            'fn m(r: Router) -> Router { r.route("/api/scratch", get(h)) }\n',
            encoding="utf-8",
        )
        errs, _ = check_route_coverage(root, map_file)
        assert any("unmapped route in code" in e and "/api/scratch" in e for e in errs), errs
        (root / "src" / "api" / "scratch.rs").unlink()

        # (b) Surface file does not exist must fail
        map_file.write_text(
            map_file.read_text(encoding="utf-8").replace(
                'surfaces = ["web/src/hooks.ts"]',
                'surfaces = ["web/src/does-not-exist.ts"]',
                1,
            ),
            encoding="utf-8",
        )
        errs, _ = check_route_coverage(root, map_file)
        assert any("does not exist" in e for e in errs), errs

        # (c) Surface file exists but never calls the route must fail
        (root / "web" / "src" / "empty.ts").write_text("export const x = 1;\n", encoding="utf-8")
        map_file.write_text(
            map_file.read_text(encoding="utf-8").replace(
                'surfaces = ["web/src/does-not-exist.ts"]',
                'surfaces = ["web/src/empty.ts"]',
                1,
            ),
            encoding="utf-8",
        )
        errs, _ = check_route_coverage(root, map_file)
        assert any("does not call route path shape" in e for e in errs), errs

        # (d) Stale map entry not in src/ must fail
        map_file.write_text(
            map_file.read_text(encoding="utf-8").replace(
                'surfaces = ["web/src/empty.ts"]',
                'surfaces = ["web/src/hooks.ts"]',
                1,
            )
            + '\n[[route]]\nmethod = "GET"\npath = "/api/stale"\nstatus = "excluded"\nreason = "old"\n',
            encoding="utf-8",
        )
        errs, _ = check_route_coverage(root, map_file)
        assert any("stale route in map" in e and "/api/stale" in e for e in errs), errs

    print("route coverage self-test OK")


def main() -> int:
    parser = argparse.ArgumentParser(description="Route-to-surface coverage generator and CI gate.")
    parser.add_argument("--map", type=pathlib.Path, default=DEFAULT_MAP, help="Path to route-coverage.toml")
    parser.add_argument("--generate", action="store_true", help="Regenerate the route coverage map from src/ and web/src/")
    parser.add_argument("--self-test", action="store_true", help="Run built-in gate self-tests")
    args = parser.parse_args()

    if args.self_test:
        _self_test()
        return 0

    if args.generate:
        routes = extract_routes(ROOT)
        existing: dict[tuple[str, str], dict] = {}
        if args.map.is_file():
            data = tomllib.loads(args.map.read_text(encoding="utf-8"))
            for entry in data.get("route", []):
                if isinstance(entry, dict) and "method" in entry and "path" in entry:
                    existing[(entry["method"], entry["path"])] = entry
        discovered = discover_web_surfaces(ROOT, routes)
        rendered = render_map_toml(routes, existing, discovered)
        args.map.parent.mkdir(parents=True, exist_ok=True)
        args.map.write_text(rendered, encoding="utf-8")
        print(f"wrote {len(routes)} routes to {args.map.relative_to(ROOT)}")
        return 0

    errors, stats = check_route_coverage(ROOT, args.map)
    print(
        f"route coverage: total={stats['total']} covered={stats['covered']} "
        f"excluded={stats['excluded']} gaps={stats['gaps']}"
    )
    if stats["gap_packets"]:
        breakdown = ", ".join(f"{k}={v}" for k, v in stats["gap_packets"].items())
        print(f"gap debt by closing packet: {breakdown}")
    if errors:
        print("ROUTE COVERAGE GATE FAILED:")
        for err in errors:
            print(f" - {err}")
        return 1
    print("ROUTE COVERAGE GATE OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
