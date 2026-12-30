#!/usr/bin/env python3
"""Mechanical gate for docs/hand-rolled-registry.toml (GATE-2-NODE).

Stdlib only; fails closed. Verifies:
  (a) the registry parses as TOML and every [[entry]] carries non-empty
      `location`, `library_considered`, and `reason`;
  (b) no package in `rejected_packages` appears as a dependency in any
      Cargo.toml or web/package.json in this repository;
  (c) every entry's `location` file (and optional `symbols`) still exists.
"""
import json
import pathlib
import re
import sys
import tempfile
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_REGISTRY = ROOT / "docs" / "hand-rolled-registry.toml"


def _norm_pkg(name: str) -> str:
    return name.strip().lower().replace("_", "-")


def _cargo_dependency_names(cargo_data: dict) -> set[str]:
    names: set[str] = set()
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        table = cargo_data.get(section)
        if isinstance(table, dict):
            names.update(_norm_pkg(k) for k in table)
    ws = cargo_data.get("workspace")
    if isinstance(ws, dict) and isinstance(ws.get("dependencies"), dict):
        names.update(_norm_pkg(k) for k in ws["dependencies"])
    target = cargo_data.get("target")
    if isinstance(target, dict):
        for cfg in target.values():
            if not isinstance(cfg, dict):
                continue
            for section in ("dependencies", "dev-dependencies", "build-dependencies"):
                table = cfg.get(section)
                if isinstance(table, dict):
                    names.update(_norm_pkg(k) for k in table)
    return names


def _package_json_dependency_names(pkg_data: dict) -> set[str]:
    names: set[str] = set()
    for section in (
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ):
        table = pkg_data.get(section)
        if isinstance(table, dict):
            names.update(k.strip().lower() for k in table)
    return names


def _collect_manifest_deps(root: pathlib.Path) -> list[tuple[str, set[str], bool]]:
    manifests: list[tuple[str, set[str], bool]] = []
    for cargo_path in sorted(root.rglob("Cargo.toml")):
        if "target" in cargo_path.parts or "node_modules" in cargo_path.parts:
            continue
        rel = str(cargo_path.relative_to(root))
        data = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
        manifests.append((rel, _cargo_dependency_names(data), True))
    web_pkg = root / "web" / "package.json"
    if web_pkg.is_file():
        data = json.loads(web_pkg.read_text(encoding="utf-8"))
        manifests.append(
            ("web/package.json", _package_json_dependency_names(data), False)
        )
    return manifests


def check_registry(root: pathlib.Path, registry_path: pathlib.Path) -> list[str]:
    if not registry_path.is_file():
        return [f"missing registry file: {registry_path}"]
    try:
        data = tomllib.loads(registry_path.read_text(encoding="utf-8"))
    except tomllib.TOMLDecodeError as exc:
        return [f"registry TOML parse error: {exc}"]

    entries = data.get("entry")
    if not isinstance(entries, list) or not entries:
        return ["registry must contain at least one [[entry]]"]

    manifests = _collect_manifest_deps(root)
    errors: list[str] = []

    for idx, entry in enumerate(entries):
        if not isinstance(entry, dict):
            errors.append(f"entry[{idx}] is not a table")
            continue
        label = entry.get("id") or f"entry[{idx}]"

        for field in ("location", "library_considered", "reason"):
            val = entry.get(field)
            if not isinstance(val, str) or not val.strip():
                errors.append(f"{label}: missing or empty `{field}`")

        loc = entry.get("location")
        if isinstance(loc, str) and loc.strip():
            target = (root / loc).resolve()
            try:
                target.relative_to(root.resolve())
            except ValueError:
                errors.append(f"{label}: location escapes repo root: {loc}")
                continue
            if not target.is_file():
                errors.append(f"{label}: location does not exist: {loc}")
            else:
                symbols = entry.get("symbols", [])
                if symbols:
                    if not isinstance(symbols, list) or not all(
                        isinstance(s, str) and s.strip() for s in symbols
                    ):
                        errors.append(f"{label}: `symbols` must be a list of strings")
                    else:
                        text = target.read_text(encoding="utf-8", errors="replace")
                        for sym in symbols:
                            if not re.search(rf"\b{re.escape(sym)}\b", text):
                                errors.append(
                                    f"{label}: symbol `{sym}` not found in {loc}"
                                )

        rejected = entry.get("rejected_packages", [])
        if rejected:
            if not isinstance(rejected, list) or not all(
                isinstance(p, str) and p.strip() for p in rejected
            ):
                errors.append(
                    f"{label}: `rejected_packages` must be a list of non-empty strings"
                )
            else:
                for pkg in rejected:
                    pkg_norm = _norm_pkg(pkg)
                    pkg_raw = pkg.strip().lower()
                    for m_rel, deps, is_cargo in manifests:
                        needle = pkg_norm if is_cargo else pkg_raw
                        if needle in deps:
                            errors.append(
                                f"{label}: rejected library `{pkg}` found in {m_rel}"
                            )

    return errors


def self_test() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "src").mkdir()
        (root / "web").mkdir()
        (root / "src" / "demo.rs").write_text("pub fn ok_fn() {}\n", encoding="utf-8")
        (root / "Cargo.toml").write_text(
            '[package]\nname = "demo"\nversion = "0.1.0"\n[dependencies]\n',
            encoding="utf-8",
        )
        (root / "web" / "package.json").write_text(
            '{"dependencies": {}}\n', encoding="utf-8"
        )
        reg = root / "registry.toml"

        reg.write_text(
            '[[entry]]\nid = "ok"\nlocation = "src/demo.rs"\nsymbols = ["ok_fn"]\n'
            'library_considered = "badcrate"\nrejected_packages = ["badcrate"]\n'
            'reason = "Rejected in audit."\n',
            encoding="utf-8",
        )
        assert not check_registry(root, reg), "clean tree must pass"

        # 1. Empty reason must fail
        reg.write_text(
            '[[entry]]\nid = "empty-reason"\nlocation = "src/demo.rs"\n'
            'library_considered = "badcrate"\nreason = "   "\n',
            encoding="utf-8",
        )
        errs = check_registry(root, reg)
        assert any("empty `reason`" in e for e in errs), f"empty reason must fail: {errs}"

        # 2. Missing location must fail
        reg.write_text(
            '[[entry]]\nid = "missing-loc"\nlocation = "src/gone.rs"\n'
            'library_considered = "none"\nreason = "moved"\n',
            encoding="utf-8",
        )
        errs = check_registry(root, reg)
        assert any("does not exist" in e for e in errs), f"missing location must fail: {errs}"

        # 3. Missing symbol must fail
        reg.write_text(
            '[[entry]]\nid = "missing-sym"\nlocation = "src/demo.rs"\n'
            'symbols = ["deleted_fn"]\nlibrary_considered = "none"\nreason = "ok"\n',
            encoding="utf-8",
        )
        errs = check_registry(root, reg)
        assert any("deleted_fn" in e for e in errs), f"missing symbol must fail: {errs}"

        # 4. Rejected library in Cargo.toml must fail
        reg.write_text(
            '[[entry]]\nid = "rej-cargo"\nlocation = "src/demo.rs"\n'
            'library_considered = "badcrate"\nrejected_packages = ["badcrate"]\n'
            'reason = "Rejected."\n',
            encoding="utf-8",
        )
        (root / "Cargo.toml").write_text(
            '[package]\nname = "demo"\nversion = "0.1.0"\n'
            '[dependencies]\nbadcrate = "0.1"\n',
            encoding="utf-8",
        )
        errs = check_registry(root, reg)
        assert any("Cargo.toml" in e and "badcrate" in e for e in errs), f"cargo dep must fail: {errs}"

        # 5. Rejected library in web/package.json must fail
        (root / "Cargo.toml").write_text(
            '[package]\nname = "demo"\nversion = "0.1.0"\n[dependencies]\n',
            encoding="utf-8",
        )
        (root / "web" / "package.json").write_text(
            '{"devDependencies": {"badcrate": "^1.0.0"}}\n', encoding="utf-8"
        )
        errs = check_registry(root, reg)
        assert any("web/package.json" in e and "badcrate" in e for e in errs), f"npm dep must fail: {errs}"

    print("HAND-ROLLED REGISTRY SELF-TEST OK")


def main() -> None:
    if "--self-test" in sys.argv[1:]:
        self_test()
        return
    registry_path = DEFAULT_REGISTRY
    if len(sys.argv) > 1 and not sys.argv[1].startswith("-"):
        registry_path = pathlib.Path(sys.argv[1]).resolve()
    errors = check_registry(ROOT, registry_path)
    if errors:
        print("HAND-ROLLED REGISTRY GATE FAILED:")
        for err in errors:
            print(f" - {err}")
        sys.exit(1)
    entries = tomllib.loads(registry_path.read_text(encoding="utf-8"))["entry"]
    print(f"HAND-ROLLED REGISTRY GATE OK ({len(entries)} entries verified)")


if __name__ == "__main__":
    main()
