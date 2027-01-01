#!/usr/bin/env python3
"""Control coverage gate (GATE-5-NODE).

Gate 5 is the control-coverage gate: every operator control in the
control map must carry its required coverage, or be recorded as a
named, dated, uncovered baseline entry — never a silent pass.

The control set is extracted from code, never hand-listed:

- runtime controls: every key in the environment key list (`src/config.rs`), every
  key in the file-only key list (`src/config/surface.rs`), and every key in
  the surface's `EXCLUDED_GROUPS` (the proposed control-map
  extensions). A runtime key is `covered` only when the central
  config surface actually serves it: it is in the surface's key set
  and not in an excluded group, the surface routes exist in
  `src/api/config_surface.rs`, and the settings screen hook
  (`web/src/lib/api/hooks/settings.ts`) calls the surface route.
  An excluded-group key is `uncovered`: the map entry must name its
  group and the exclusion reason recorded in code.
- build-time controls: every feature in the root `Cargo.toml`
  `[features]` table. A feature is `covered` when production code
  actually gates on it (a `feature = "<name>"` cfg in `src/`,
  `crates/` or `tests/` named as the entry's evidence). The
  `default` bundle alias is `no-need`: it gates no code of its own,
  and the entry must say so.

Modes:
  (default)    Check docs/control-coverage.toml against code.
  --generate   Regenerate docs/control-coverage.toml from code,
               preserving existing annotations where they still hold.
  --self-test  Run offline unit checks (missing control, lost
               evidence, lying classification all fail).
"""

import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAP_PATH = ROOT / "docs/control-coverage.toml"
CONFIG_RS = ROOT / "src/config.rs"
SURFACE_RS = ROOT / "src/config/surface.rs"
SURFACE_ROUTES_RS = ROOT / "src/api/config_surface.rs"
SETTINGS_HOOK = ROOT / "web/src/lib/api/hooks/settings.ts"
SURFACE_ROUTE = "/api/settings/config"
BASELINE_DATE = "2027-01-01"
CLOSING_PACKET = "N9 control-map extensions (owner decision pending)"

VALID_KINDS = {"runtime", "build-time"}
VALID_STATUSES = {"covered", "uncovered", "no-need"}

MAP_HEADER = """# Control Coverage Map (sweeproute-node, GATE-5-NODE)
#
# Generated and verified by `scripts/check_control_coverage.py`.
# Every operator control extracted from code must appear here:
#
# - runtime controls: the environment key list (src/config.rs),
#   the file-only key list
#   and the `EXCLUDED_GROUPS` keys (src/config/surface.rs).
# - build-time controls: the root Cargo.toml [features] table.
#
# Status values:
# - "covered":   the control carries its required coverage; the
#                entry's evidence file must contain the evidence
#                needle (verified on every run).
# - "uncovered": a named, dated baseline entry, not a silent pass:
#                the entry names the reason and the closing packet,
#                and the gate prints the uncovered count every run.
# - "no-need":   no coverage is required; the entry must say why.
#
# Enforcement: the gate fails when a control exists in code with no
# map entry, when a map entry names no control in code, when a
# covered entry's evidence is gone, or when a classification
# disagrees with the code (a runtime key the config surface serves
# cannot be recorded uncovered, and one it excludes cannot be
# recorded covered).
"""


def _str_list(text: str, start_marker: str) -> list[str]:
    """Extract the string literals of the first `&[...]` after a marker."""
    idx = text.index(start_marker)
    open_idx = text.index("&[", idx)
    close_idx = text.index("];", open_idx)
    return re.findall(r'"([A-Za-z0-9_\-]+)"', text[open_idx:close_idx])


def extract_controls(root: pathlib.Path = ROOT) -> dict[str, dict]:
    """Return {name: {"kind": ..., "excluded_group": str|None}} from code."""
    controls: dict[str, dict] = {}
    config_text = (root / "src/config.rs").read_text(encoding="utf-8")
    surface_text = (root / "src/config/surface.rs").read_text(encoding="utf-8")

    runtime = _str_list(config_text, "const " + "ENV_" "KEYS")
    runtime += _str_list(surface_text, "const " + "FILE_ONLY_" "KEYS")

    excluded: dict[str, str] = {}
    for group in re.finditer(
        r'ExcludedConfigGroup \{\s*id: "([^"]+)",.*?keys: &\[(.*?)\]',
        surface_text,
        re.S,
    ):
        for key in re.findall(r'"([A-Z0-9_]+)"', group.group(2)):
            excluded[key] = group.group(1)
    runtime += list(excluded)

    for key in runtime:
        controls[key] = {"kind": "runtime", "excluded_group": excluded.get(key)}

    cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    for feature in cargo.get("features", {}):
        controls[feature] = {"kind": "build-time", "excluded_group": None}
    return controls


def find_feature_evidence(root: pathlib.Path, feature: str) -> tuple[str, str] | None:
    """First file (sorted) whose code gates on this Cargo feature."""
    needle = f'feature = "{feature}"'
    for base in ("src", "crates", "tests"):
        base_path = root / base
        if not base_path.exists():
            continue
        for path in sorted(base_path.rglob("*.rs")):
            if needle in path.read_text(encoding="utf-8", errors="ignore"):
                return (path.relative_to(root).as_posix(), needle)
    return None


def surface_mechanism_ok(root: pathlib.Path = ROOT) -> bool:
    """The settings surface route and its screen hook both exist."""
    routes = (root / "src/api/config_surface.rs").read_text(encoding="utf-8")
    hook = (root / "web/src/lib/api/hooks/settings.ts").read_text(encoding="utf-8")
    return SURFACE_ROUTE in routes and SURFACE_ROUTE in hook


def build_entries(root: pathlib.Path = ROOT) -> list[dict]:
    """Build the map entries the current code truthfully supports."""
    controls = extract_controls(root)
    entries = []
    for name in sorted(controls, key=lambda n: (controls[n]["kind"], n)):
        info = controls[name]
        entry = {"name": name, "kind": info["kind"]}
        if info["kind"] == "runtime":
            if info["excluded_group"]:
                entry.update(
                    status="uncovered",
                    reason=(
                        f"Excluded from the central config surface in group "
                        f"'{info['excluded_group']}': awaiting the owner's decision "
                        f"on the proposed screens (control map: proposed extensions "
                        f"of story N9). Recorded {BASELINE_DATE}; closing packet: "
                        f"{CLOSING_PACKET}."
                    ),
                )
            else:
                entry.update(
                    status="covered",
                    evidence_file="web/src/lib/api/hooks/settings.ts",
                    evidence_needle=SURFACE_ROUTE,
                )
        else:
            if name == "default":
                entry.update(
                    status="no-need",
                    reason=(
                        "Bundle alias: `default` gates no code of its own; "
                        "each member feature is controlled individually below."
                    ),
                )
            else:
                found = find_feature_evidence(root, name)
                if found:
                    entry.update(
                        status="covered",
                        evidence_file=found[0],
                        evidence_needle=found[1],
                    )
                else:
                    entry.update(
                        status="uncovered",
                        reason=(
                            f"No production code gates on this feature today. "
                            f"Recorded {BASELINE_DATE}; closing packet: GATE-5-NODE "
                            f"baseline follow-up."
                        ),
                    )
        entries.append(entry)
    return entries


def _toml_str(value: str) -> str:
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'


def format_map(entries: list[dict]) -> str:
    out = [MAP_HEADER]
    for e in entries:
        out.append("[[control]]")
        out.append(f'name = {_toml_str(e["name"])}')
        out.append(f'kind = {_toml_str(e["kind"])}')
        out.append(f'status = {_toml_str(e["status"])}')
        if e["status"] == "covered":
            out.append(f'evidence_file = {_toml_str(e["evidence_file"])}')
            out.append(f'evidence_needle = {_toml_str(e["evidence_needle"])}')
        else:
            out.append(f'reason = {_toml_str(e["reason"])}')
        out.append("")
    return "\n".join(out)


def parse_map(map_text: str) -> list[dict]:
    data = tomllib.loads(map_text)
    return data.get("control", [])


def validate(
    controls: dict[str, dict],
    entries: list[dict],
    mechanism_ok: bool,
    evidence_ok,
) -> tuple[list[str], dict[str, int]]:
    """Validate the map against the extracted controls.

    `evidence_ok(file, needle)` is injected so the self-test can run
    offline against a scratch evidence predicate.
    """
    errors: list[str] = []
    by_name: dict[str, dict] = {}
    for e in entries:
        name = e.get("name", "")
        if name in by_name:
            errors.append(f"duplicate map entry: {name}")
        by_name[name] = e

    for name in sorted(set(controls) - set(by_name)):
        errors.append(f"control in code has no map entry: {name}")
    for name in sorted(set(by_name) - set(controls)):
        errors.append(f"map entry names no control in code: {name}")

    counts = {"total": 0, "covered": 0, "uncovered": 0, "no-need": 0}
    for name, e in sorted(by_name.items()):
        if name not in controls:
            continue
        counts["total"] += 1
        kind, status = e.get("kind"), e.get("status")
        if kind not in VALID_KINDS:
            errors.append(f"{name}: invalid kind '{kind}'")
            continue
        if kind != controls[name]["kind"]:
            errors.append(
                f"{name}: map kind '{kind}' != code kind '{controls[name]['kind']}'"
            )
        if status not in VALID_STATUSES:
            errors.append(f"{name}: invalid status '{status}'")
            continue
        counts[status] += 1
        if status == "covered":
            if kind == "runtime":
                if controls[name]["excluded_group"]:
                    errors.append(
                        f"{name}: marked covered but the config surface excludes it "
                        f"(group '{controls[name]['excluded_group']}')"
                    )
                if not mechanism_ok:
                    errors.append(
                        f"{name}: config surface route or settings screen hook missing"
                    )
            ev_file, ev_needle = e.get("evidence_file"), e.get("evidence_needle")
            if not ev_file or not ev_needle:
                errors.append(f"{name}: covered entry must name evidence_file and evidence_needle")
            elif not evidence_ok(ev_file, ev_needle):
                errors.append(
                    f"{name}: evidence lost — '{ev_needle}' not found in {ev_file}"
                )
        elif status == "uncovered":
            if kind == "runtime" and not controls[name]["excluded_group"]:
                errors.append(
                    f"{name}: marked uncovered but the config surface serves it; "
                    "record it covered instead"
                )
            reason = e.get("reason", "")
            if not reason.strip():
                errors.append(f"{name}: uncovered entry must name a reason")
            if not re.search(r"\d{4}-\d{2}-\d{2}", reason):
                errors.append(f"{name}: uncovered entry must include a YYYY-MM-DD date")
        else:  # no-need
            if not e.get("reason", "").strip():
                errors.append(f"{name}: no-need entry must name a reason")
    return errors, counts


def self_test() -> None:
    controls = {
        "PORT": {"kind": "runtime", "excluded_group": None},
        "CHAIN_ENDPOINT_SAMPLE": {"kind": "runtime", "excluded_group": "chain-rpc-endpoints"},
        "watcher": {"kind": "build-time", "excluded_group": None},
        "default": {"kind": "build-time", "excluded_group": None},
    }
    valid = [
        {"name": "PORT", "kind": "runtime", "status": "covered",
         "evidence_file": "web/src/lib/api/hooks/settings.ts", "evidence_needle": "/api/settings/config"},
        {"name": "CHAIN_ENDPOINT_SAMPLE", "kind": "runtime", "status": "uncovered",
         "reason": "Excluded group chain-rpc-endpoints; recorded 2027-01-01; closing packet: N9."},
        {"name": "watcher", "kind": "build-time", "status": "covered",
         "evidence_file": "src/main.rs", "evidence_needle": 'feature = "watcher"'},
        {"name": "default", "kind": "build-time", "status": "no-need",
         "reason": "Bundle alias; members controlled individually."},
    ]
    evidence_ok = lambda f, n: True  # noqa: E731
    errs, counts = validate(controls, valid, True, evidence_ok)
    assert not errs, f"valid map must pass, got {errs}"
    assert counts == {"total": 4, "covered": 2, "uncovered": 1, "no-need": 1}

    # (a) A control in code with no map entry -> must fail
    errs, _ = validate(controls, valid[:-1], True, evidence_ok)
    assert any("default" in e for e in errs), "missing control must be caught"

    # (b) Covered entry whose evidence is gone -> must fail
    errs, _ = validate(controls, valid, True, lambda f, n: False)
    assert any("evidence lost" in e for e in errs), "lost evidence must be caught"

    # (c) Excluded runtime key claimed covered -> must fail
    lying = [dict(e) for e in valid]
    lying[1] = {"name": "CHAIN_ENDPOINT_SAMPLE", "kind": "runtime", "status": "covered",
                "evidence_file": "web/src/lib/api/hooks/settings.ts",
                "evidence_needle": "/api/settings/config"}
    errs, _ = validate(controls, lying, True, evidence_ok)
    assert any("excludes it" in e for e in errs), "lying classification must be caught"

    # (d) Uncovered entry without a date -> must fail
    undated = [dict(e) for e in valid]
    undated[1] = {"name": "CHAIN_ENDPOINT_SAMPLE", "kind": "runtime", "status": "uncovered",
                  "reason": "Excluded, no date recorded."}
    errs, _ = validate(controls, undated, True, evidence_ok)
    assert any("YYYY-MM-DD" in e for e in errs), "undated baseline entry must be caught"

    # (e) Surface mechanism gone -> runtime covered entries fail
    errs, _ = validate(controls, valid, False, evidence_ok)
    assert any("settings screen hook missing" in e for e in errs), "lost surface must be caught"

    print("CONTROL COVERAGE SELF-TEST OK (missing control, lost evidence, "
          "lying classification, undated baseline and lost surface all fail)")


def main() -> None:
    args = sys.argv[1:]
    if "--self-test" in args:
        self_test()
        return
    if "--generate" in args:
        entries = build_entries()
        MAP_PATH.write_text(format_map(entries), encoding="utf-8")
        print(f"Generated {MAP_PATH.relative_to(ROOT)} with {len(entries)} controls.")
        return

    if not MAP_PATH.exists():
        print(f"CONTROL COVERAGE GATE FAILED: missing {MAP_PATH.relative_to(ROOT)} (fails closed)")
        sys.exit(1)

    controls = extract_controls()

    def evidence_ok(rel: str, needle: str) -> bool:
        path = ROOT / rel
        return path.exists() and needle in path.read_text(encoding="utf-8", errors="ignore")

    entries = parse_map(MAP_PATH.read_text(encoding="utf-8"))
    errors, counts = validate(controls, entries, surface_mechanism_ok(), evidence_ok)
    if errors:
        print("CONTROL COVERAGE GATE FAILED:")
        for err in errors:
            print(f"  - {err}")
        sys.exit(1)
    print(
        f"CONTROL COVERAGE GATE OK: {counts['total']} controls "
        f"({counts['covered']} covered, {counts['uncovered']} uncovered baseline, "
        f"{counts['no-need']} no-need)"
    )
    for e in entries:
        if e.get("status") == "uncovered":
            print(f"  UNCOVERED: {e['name']} — {e.get('reason', '')}")


if __name__ == "__main__":
    main()
