#!/usr/bin/env python3
"""Clause-level verifier for CONTRACTS.md (Rattle contracts).

What this proves, and what it does not
---------------------------------------
For every clause in CONTRACTS.md this checks that the named proof exists in
a form that can actually run and fail:

* Rust: a ``#[test]`` / ``#[tokio::test]`` function (comments and string
  literals are stripped before parsing, so a commented-out or quoted test
  does not count) whose brace-matched body contains a non-trivial
  assertion macro.  Plain helper functions, empty bodies and
  ``assert!(true)`` do not count.  ``#[ignore]`` tests do not count.
* Python: a ``probe_*`` function in ``scripts/smoke_test.py`` parsed with
  the ``ast`` module (so comments/strings cannot fake one), containing a
  non-trivial ``assert``, and reachable by call-graph from the entrypoint
  (``main()`` and/or module-level calls).  A defined-but-never-called
  probe does not count.
* CI: a step in ``.github/workflows/ci.yml`` whose *name* is exactly the
  ``ci_*`` reference and whose ``run:`` script contains a real command.
  Echo/printf-only, ``true``, ``:``, ``exit 0``, comment-only,
  ``continue-on-error: true`` and substring mentions elsewhere in the
  file do not count.

Every numbered clause id (``C<n>.<R|E|I|F><n>``), every unnumbered
Forbidden/Ensures bullet inside a clause section, and every
Failure/Rollback line is parsed.  A clause with no ``->`` mapping to a
test/probe/CI step FAILS.  A clause marked ``[OPEN]`` (directly or via
its section heading) FAILS unless ``--allow-open`` is passed; that flag
is refused when the ``CI`` environment variable is set, so CI can never
silently allow open clauses.  Clauses CONTRACTS.md marks superseded are
reported as superseded, not counted as live proof.

Clause-deletion check and its limit
-----------------------------------
When a base revision is available (``--base-ref <rev>``, else ``HEAD~1``
if it exists), clause ids present in ``<base>:CONTRACTS.md`` but absent
now FAIL, unless the current CONTRACTS.md carries an owner-approved
removal/supersession marker naming the id.  If no base revision is
available (shallow clone, first commit, no git), deletion protection is
NOT in force and the report says so explicitly; this checker never
claims protection it did not perform.  CI passes the push/PR base sha
explicitly (see .github/workflows/ci.yml).

This checker verifies that named proofs exist and are runnable; it
cannot verify that a test's assertions actually cover the clause's
semantics.  Name-existence alone is not proof, and neither is this
script: the named tests must still pass in CI at the exact commit.

Exit status: 0 only if every live clause maps to a real proof and no
``[OPEN]`` clause remains (or ``--allow-open`` was given locally).
Unreadable or non-UTF-8 inputs fail closed.  No shell, no network, no
secret access; the only subprocess is ``git show``/``git rev-parse``
with an argv list.
"""

import argparse
import ast
import os
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
CLAUSE_ID_RE = re.compile(r"\b(?:C\d+\.[REIF]\d+|STD-\d+)\b")
SECTION_RE = re.compile(r"^#{2,3}\s+(C\d+|STD)\b(.*)$")
REF_RE = re.compile(r"`([a-z][a-z0-9_]*)`")
ASSERT_MACROS = (
    "assert!", "assert_eq!", "assert_ne!", "assert_matches!",
    "debug_assert!", "debug_assert_eq!", "debug_assert_ne!",
)


def fail_hard(message):
    print(f"FAIL: {message}", file=sys.stderr)
    sys.exit(1)


def read_text(path):
    """Read a required file as strict UTF-8; fail closed otherwise."""
    try:
        raw = path.read_bytes()
    except OSError as exc:
        fail_hard(f"cannot read {path}: {exc}")
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        fail_hard(f"{path} is not valid UTF-8: {exc}")


# --------------------------------------------------------------------------
# CONTRACTS.md parsing
# --------------------------------------------------------------------------

class Clause:
    def __init__(self, cid, text, section_open):
        self.id = cid                # e.g. C8.E1, or synthetic C1.forbidden-1
        self.text = text             # full logical bullet text
        self.refs = []               # proof names after the arrow
        self.open = section_open or "[OPEN]" in text
        self.superseded = False
        self.numbered = bool(CLAUSE_ID_RE.fullmatch(cid))


def parse_contracts(text):
    """Return (clauses, superseded_ids, approved_removals)."""
    # Supersession / owner-approved removal markers, e.g.
    #   Clause `C1.E2` ... is **superseded** by C8
    #   <!-- owner-approved-removal: C9.E1 -->
    superseded = set()
    approved_removals = set()
    # Markers may wrap across lines, e.g. "Clause `C1.E2` (manual ...\n
    # specified behaviour) is **superseded** by C8".
    for m in re.finditer(
        r"`(C\d+\.[REIF]\d+)`[^`]{0,300}?\bsuperseded\b", text, re.I | re.S
    ):
        superseded.add(m.group(1))
    for m in re.finditer(
        r"owner[- ]approved[^`\n]{0,80}?(?:removal|remove|supersed\w*)"
        r"[^`]{0,80}?`(C\d+\.[REIF]\d+)`",
        text, re.I | re.S,
    ):
        approved_removals.add(m.group(1))
    for m in re.finditer(
        r"`(C\d+\.[REIF]\d+)`[^`]{0,120}?owner[- ]approved[^`\n]{0,40}?"
        r"(?:removal|remove|supersed\w*)",
        text, re.I | re.S,
    ):
        approved_removals.add(m.group(1))
    approved_removals |= superseded

    clauses = []
    section = None          # current C<n> section id, or None outside clauses
    section_open = False
    synthetic = 0
    item = None             # current logical bullet (list of lines)

    def flush():
        nonlocal item, synthetic
        if item is None:
            return
        body = " ".join(part.strip() for part in item)
        item = None
        if section is None:
            return
        ids = CLAUSE_ID_RE.findall(body)
        is_failure = bool(re.search(r"failure\s*/\s*rollback", body, re.I))
        # **Path:** bullets are location metadata, not clauses.
        if re.match(r"-\s+\*\*Path:\*\*", body):
            return
        # Header bullets (**Requires:**, **Ensures:**, ...) carry no clause.
        if not ids and not is_failure and "→" not in body:
            if re.match(r"-\s+\*\*(Path|Requires|Ensures|Invariants|Forbidden|"
                        r"Forbidden Outcomes):\*\*\s*$", body):
                return
            # Any other bullet inside a clause section with no id and no
            # arrow is an unmapped clause: it must not be invisible.
            if re.match(r"-\s+\*\*", body) and body.rstrip().endswith(":**"):
                return
        if ids:
            cid = ids[0]
        else:
            synthetic += 1
            kind = "failure-rollback" if is_failure else "unnumbered"
            cid = f"{section}.{kind}-{synthetic}"
        clause = Clause(cid, body, section_open)
        if "→" in body:
            clause.refs = REF_RE.findall(body.rsplit("→", 1)[1])
        clause.superseded = cid in superseded
        clauses.append(clause)

    for line in text.splitlines():
        heading = re.match(r"^(#{1,6})\s+(.*)$", line)
        if heading:
            flush()
            m = SECTION_RE.match(line)
            if m:
                section = m.group(1)
                section_open = "[OPEN]" in m.group(2)
            else:
                # Any other heading (External Gates, Owner Amendment,
                # Supersession, ...) ends the current clause section.
                section = None
                section_open = False
            continue
        if re.match(r"^\s*-\s+", line):
            flush()
            item = [re.sub(r"^\s*-\s+", "- ", line)]
        elif item is not None and line.strip() and (line.startswith(" ") or line.startswith("\t")):
            item.append(line)
        elif not line.strip():
            flush()
        # Non-bullet prose inside a section is not a clause; numbered ids
        # mentioned only in prose are not clause definitions.
    flush()
    return clauses, superseded, approved_removals


# --------------------------------------------------------------------------
# Rust test extraction (comments/strings stripped first)
# --------------------------------------------------------------------------

def strip_rust(src):
    """Blank out comments, string/char literals, keeping offsets/newlines."""
    out = list(src)
    i, n = 0, len(src)

    def blank(a, b):
        for k in range(a, min(b, n)):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        two = src[i:i + 2]
        if two == "//":
            j = src.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)
            i = j
        elif two == "/*":
            depth, j = 1, i + 2
            while j < n and depth:
                if src[j:j + 2] == "/*":
                    depth += 1
                    j += 2
                elif src[j:j + 2] == "*/":
                    depth -= 1
                    j += 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif src[i] == '"' or (src[i] in "rb" and i + 1 < n and src[i + 1] in '"#'):
            # String, byte-string, raw string r"..." / r#"..."# / br#"..."#
            j = i
            if src[j] == "b":
                j += 1
            if j < n and src[j] == "r":
                j += 1
                hashes = 0
                while j < n and src[j] == "#":
                    hashes += 1
                    j += 1
                if j < n and src[j] == '"':
                    end = '"' + "#" * hashes
                    k = src.find(end, j + 1)
                    k = n if k < 0 else k + len(end)
                    blank(i, k)
                    i = k
                    continue
                i += 1  # identifier starting with r/b, not a string
                continue
            # Plain or byte string: scan to closing quote honouring escapes.
            j = src.find('"', i)
            if j < 0:
                break
            j += 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    j += 1
                    break
                j += 1
            blank(i, j)
            i = j
        elif src[i] == "'":
            # Char literal 'x' / '\n' / '\'' vs lifetime 'a: a char literal
            # closes within a few chars; a lifetime is not followed by '.
            m = re.match(r"'(\\.|[^\\'])'", src[i:i + 5])
            if m:
                blank(i, i + m.end())
                i += m.end()
            else:
                i += 1
        else:
            i += 1
    return "".join(out)


def brace_body(src, open_idx):
    """Return (body, end_idx) for the brace block starting at open_idx."""
    depth = 0
    for i in range(open_idx, len(src)):
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
            if depth == 0:
                return src[open_idx + 1:i], i
    return None, len(src)


def trivial_assertion(macro, args):
    flat = re.sub(r"\s+", "", args)
    if macro in ("assert!", "debug_assert!"):
        return flat in ("true", "true,") or flat.startswith("true,")
    if macro.endswith("_eq!") or macro.endswith("_ne!"):
        # assert_eq!(x, x) with identical sides proves nothing.
        depth = 0
        for idx, ch in enumerate(args):
            if ch in "([{":
                depth += 1
            elif ch in ")]}":
                depth -= 1
            elif ch == "," and depth == 0:
                left = re.sub(r"\s+", "", args[:idx])
                right = re.sub(r"\s+", "", args[idx + 1:])
                return bool(left) and left == right
    return False


def rust_body_has_real_assertion(body):
    for macro in ASSERT_MACROS:
        for m in re.finditer(re.escape(macro) + r"\s*\(", body):
            # Balance parens to get the macro arguments.
            depth, j = 0, m.end() - 1
            while j < len(body):
                if body[j] == "(":
                    depth += 1
                elif body[j] == ")":
                    depth -= 1
                    if depth == 0:
                        break
                j += 1
            if not trivial_assertion(macro, body[m.end():j]):
                return True
    return False


def parse_rust_tests(root):
    """Return (real_tests, diagnostics): name -> why it does not count."""
    real = set()
    why_not = {}
    files = []
    for base in (root / "src", root / "tests"):
        if base.is_dir():
            files.extend(sorted(base.rglob("*.rs")))
    if not files:
        fail_hard("no Rust sources found under src/ or tests/")
    fn_re = re.compile(
        r"(?P<attrs>(?:#\[[^\]]*\]\s*)*)"
        r"(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+"
        r"(?P<name>[a-zA-Z_][a-zA-Z0-9_]*)\s*(?:<[^>]*>)?\s*\("
    )
    for path in files:
        stripped = strip_rust(read_text(path))
        for m in fn_re.finditer(stripped):
            name, attrs = m.group("name"), m.group("attrs")
            is_test = bool(re.search(r"#\[\s*(?:tokio::)?test\b", attrs))
            if not is_test:
                why_not.setdefault(name, "function exists but has no #[test] attribute")
                continue
            if re.search(r"#\[\s*ignore\b", attrs):
                why_not[name] = "#[test] but #[ignore]d, so it never runs"
                continue
            brace = stripped.find("{", m.end())
            semi = stripped.find(";", m.end())
            if brace < 0 or (0 <= semi < brace):
                why_not[name] = "#[test] declaration has no body"
                continue
            body, _ = brace_body(stripped, brace)
            if body is None:
                why_not[name] = "#[test] body braces do not balance"
            elif not rust_body_has_real_assertion(body):
                why_not[name] = "#[test] body has no non-trivial assertion macro"
            else:
                real.add(name)
                why_not.pop(name, None)
    return real, why_not


# --------------------------------------------------------------------------
# Python probe extraction (ast: comments/strings cannot fake a probe)
# --------------------------------------------------------------------------

def parse_python_probes(path):
    """Return (real_probes, diagnostics) for scripts/smoke_test.py."""
    src = read_text(path)
    try:
        tree = ast.parse(src, filename=str(path))
    except SyntaxError as exc:
        fail_hard(f"{path} does not parse as Python: {exc}")
    functions = {}
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            functions[node.name] = node

    def called_names(node):
        names = set()
        for sub in ast.walk(node):
            if isinstance(sub, ast.Call) and isinstance(sub.func, ast.Name):
                names.add(sub.func.id)
        return names

    # Entrypoint roots: main() plus module-level statements (incl. the
    # `if __name__ == "__main__":` block).
    roots = set()
    for node in tree.body:
        if not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            roots |= called_names(node)
    if "main" in functions:
        roots.add("main")
    reachable, stack = set(), list(roots)
    while stack:
        name = stack.pop()
        if name in reachable or name not in functions:
            continue
        reachable.add(name)
        stack.extend(called_names(functions[name]))

    real, why_not = set(), {}
    for name, node in functions.items():
        if not name.startswith("probe_"):
            continue
        asserts = [s for s in ast.walk(node) if isinstance(s, ast.Assert)]
        real_asserts = [
            a for a in asserts
            if not (isinstance(a.test, ast.Constant) and a.test.value is True)
        ]
        if not real_asserts:
            why_not[name] = "probe has no non-trivial assert"
        elif name not in reachable:
            why_not[name] = "probe is defined but never called from the entrypoint"
        else:
            real.add(name)
    return real, why_not


# --------------------------------------------------------------------------
# CI step extraction (named step with a real run: script)
# --------------------------------------------------------------------------

def parse_ci_steps(path):
    """Return {step_name: run_script_or_None} plus continue-on-error set."""
    lines = read_text(path).splitlines()
    steps, soft = {}, set()
    i = 0
    while i < len(lines):
        m = re.match(r"^(\s*)-\s+name:\s*(.+?)\s*$", lines[i])
        if not m:
            i += 1
            continue
        indent, name = len(m.group(1)), m.group(2).strip().strip("'\"")
        run, j = None, i + 1
        while j < len(lines):
            line = lines[j]
            if line.strip() and len(line) - len(line.lstrip()) <= indent:
                break
            rm = re.match(r"^(\s*)run:\s*(.*)$", line)
            if rm:
                rest = rm.group(2).strip()
                if rest in ("|", ">", "|-", ">-", "|+", ">+"):
                    block, k = [], j + 1
                    block_indent = None
                    while k < len(lines):
                        bl = lines[k]
                        if bl.strip():
                            cur = len(bl) - len(bl.lstrip())
                            if block_indent is None:
                                block_indent = cur
                            if cur < block_indent:
                                break
                            block.append(bl[block_indent:])
                        else:
                            block.append("")
                        k += 1
                    run = "\n".join(block)
                    j = k
                    continue
                run = rest
            if re.match(r"^\s*continue-on-error:\s*true\s*$", line):
                soft.add(name)
            j += 1
        steps[name] = run
        i = max(j, i + 1)
    return steps, soft


def ci_run_is_real(script):
    """A run: script is real if a non-echo command can actually fail."""
    if not script:
        return False
    for raw in script.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        # Strip a trailing comment that is clearly separated.
        line = re.sub(r"\s+#.*$", "", line).strip()
        if re.match(r"^(echo|printf)\b", line):
            continue
        if line in ("true", ":", "exit 0", "set -e", "set -x", "set -eu",
                    "set -eux", "set -o pipefail"):
            continue
        if re.search(r"(\|\||;)\s*(true|:|exit 0)\s*$", line):
            continue  # failure masked: this line cannot fail the step
        return True
    return False


# --------------------------------------------------------------------------
# Clause-deletion check against a base revision
# --------------------------------------------------------------------------

def git_show_contracts(base_ref):
    """Return base CONTRACTS.md text, or None if the path did not exist."""
    proc = subprocess.run(
        ["git", "-C", str(ROOT), "show", f"{base_ref}:CONTRACTS.md"],
        capture_output=True, text=True, timeout=30,
    )
    if proc.returncode != 0:
        return None
    return proc.stdout


def base_clause_ids(base_ref_arg):
    """Return (ids_or_None, note).  None means no base: no protection."""
    candidates = [base_ref_arg] if base_ref_arg else ["HEAD~1"]
    for ref in candidates:
        if not ref or set(ref) == {"0"}:
            continue  # empty / all-zero sha (e.g. first push): no base
        proc = subprocess.run(
            ["git", "-C", str(ROOT), "rev-parse", "--verify", "--quiet",
             f"{ref}^{{commit}}"],
            capture_output=True, text=True, timeout=30,
        )
        if proc.returncode != 0:
            if base_ref_arg:
                fail_hard(
                    f"--base-ref {ref!r} does not resolve to a commit; "
                    "refusing to claim clause-deletion protection"
                )
            continue
        text = git_show_contracts(ref)
        if text is None:
            return None, f"base {ref} has no CONTRACTS.md; deletion check not in force"
        ids = {c.id for c in parse_contracts(text)[0] if c.numbered}
        return ids, f"clause-deletion check against base {ref} ({len(ids)} clause ids)"
    return None, ("no base revision available (shallow clone / first commit / "
                  "no git): clause-deletion protection NOT in force")


# --------------------------------------------------------------------------
# Main verification
# --------------------------------------------------------------------------

# --- Verifier gate split: PR gate vs Done gate (owner-approved 2026-12-26) ---
# PR gate (--gate pr, required CI check): OPEN clauses are reported, not
# failing, so a PR can go green while work remains; weakening, orphan
# (unmapped/missing proof) and regression checks still fail the PR.
# Done gate (--gate done, separate done-gate workflow on main/schedule/
# manual, never a PR trigger): red while any OPEN clause remains.
GATE_ID_RE = re.compile(r"\b(?:C\d+\.[A-Z]\d+|STD-\d+|CORE-\d+(?:\.[A-Z]\d+)?)\b")
GATE_REF_RE = re.compile(r"`([a-z][a-z0-9_]+)`")
GATE_SECTION_RE = re.compile(r"^#{2,3}\s+(C\d+|STD|CORE-\d+)\b(.*)$")


def gate_clause_map(text):
    """First-id-per-bullet map: id -> {refs, words, open}; plus section opens."""
    clauses, sections, section_open, cur = {}, {}, False, None
    bullets = []
    for line in text.splitlines():
        hm = GATE_SECTION_RE.match(line)
        if hm:
            section_open = "[OPEN]" in line
            sections.setdefault(hm.group(1), section_open)
            cur = None
            continue
        if re.match(r"^#{1,6}\s", line):
            section_open, cur = False, None
            continue
        if re.match(r"^\s*-\s+", line):
            cur = ([line], section_open)
            bullets.append(cur)
        elif cur is not None and line.strip() and line[0] in " \t":
            cur[0].append(line)
        elif not line.strip():
            cur = None
    for lines, sec_open in bullets:
        joined = " ".join(x.strip() for x in lines)
        head = re.split(r"→|->", joined)[0] if "→" not in joined and "->" not in joined else joined.rsplit("→", 1)[0].rsplit("->", 1)[0] if joined.rfind("→") > joined.rfind("->") else joined.rsplit("->", 1)[0]
        ids = GATE_ID_RE.findall(head)
        if not ids:
            continue
        refs = set()
        tail = joined.rsplit("→", 1)[-1].rsplit("->", 1)[-1] if ("→" in joined or "->" in joined) else ""
        if tail:
            refs = set(GATE_REF_RE.findall(tail))
        terms = set(re.findall(r"[a-z0-9]+", head.lower()))
        entry = {"refs": refs, "words": len(head.split()), "terms": terms,
                 "open": sec_open or "[OPEN]" in joined}
        if ids[0] not in clauses or (not clauses[ids[0]]["refs"] and refs):
            clauses[ids[0]] = entry
    return clauses, sections


def gate_approved(text):
    approved = set()
    for m in re.finditer(r"owner-approved-(?:removal|weakening):\s*([A-Za-z0-9.,\s-]+)", text, re.I):
        approved.update(GATE_ID_RE.findall(m.group(1)))
    return approved


def gate_regressions(base_text, current_text, approved=()):
    """Weakening/regression vs base: deletion, proof-ref drop, normative
    text shrink, or a closed clause/section reopening.
    Owner-approved removal/weakening markers exempt the named clause."""
    approved = set(approved) | gate_approved(current_text)
    base, base_sec = gate_clause_map(base_text)
    cur, cur_sec = gate_clause_map(current_text)
    failures = []
    for cid, b in sorted(base.items()):
        if cid in approved:
            continue
        c = cur.get(cid)
        if c is None:
            failures.append(f"{cid}: clause deleted/renamed vs base (weakening)")
            continue
        dropped = sorted(b["refs"] - c["refs"])
        if dropped:
            failures.append(f"{cid}: proof ref(s) dropped vs base {dropped} (weakening)")
        dropped_terms = sorted(b["terms"] - c["terms"])
        if dropped_terms:
            failures.append(
                f"{cid}: clause content term(s) dropped vs base {dropped_terms} (weakening)"
            )
        if c["words"] < b["words"]:
            failures.append(f"{cid}: clause text shrank {b['words']}->{c['words']} words vs base (weakening)")
        if c["open"] and not b["open"]:
            failures.append(f"{cid}: closed clause reopened vs base (regression)")
    for sec, was_open in sorted(base_sec.items()):
        if sec in cur_sec and cur_sec[sec] and not was_open:
            failures.append(f"section {sec}: closed section reopened vs base (regression)")
    return failures


def gate_orphan_ids(text):
    clauses, _ = gate_clause_map(text)
    return sorted(cid for cid, c in clauses.items() if not c["refs"])


def gate_workflow_step(workflow, name):
    lines = workflow.splitlines()
    starts = [i for i, line in enumerate(lines)
              if re.fullmatch(r" {6}- name:\s*" + re.escape(name) + r"\s*", line)]
    if len(starts) != 1:
        return None
    start = starts[0]
    end = next((i for i in range(start + 1, len(lines))
                if re.match(r"^ {6}- ", lines[i])), len(lines))
    return "\n".join(lines[start:end])


def gate_workflow_job(workflow, step_name):
    lines = workflow.splitlines()
    step_lines = [i for i, line in enumerate(lines)
                  if re.fullmatch(r" {6}- name:\s*" + re.escape(step_name) + r"\s*", line)]
    if len(step_lines) != 1:
        return None
    jobs_line = next((i for i, line in enumerate(lines[:step_lines[0]])
                      if re.fullmatch(r"jobs:\s*", line)), None)
    if jobs_line is None:
        return None
    starts = [i for i in range(jobs_line + 1, step_lines[0])
              if re.fullmatch(r" {2}[A-Za-z0-9_-]+:\s*", lines[i])]
    if not starts:
        return None
    start = starts[-1]
    end = next((i for i in range(start + 1, len(lines))
                if re.match(r"^ {2}[A-Za-z0-9_-]+:\s*$", lines[i])), len(lines))
    return "\n".join(lines[start:end])


def gate_step_commands(step):
    lines = step.splitlines()
    run_lines = [i for i, line in enumerate(lines)
                 if re.fullmatch(r" {8}run:\s*\|\s*", line)]
    if len(run_lines) != 1:
        return None
    commands = []
    for line in lines[run_lines[0] + 1:]:
        if not line.strip():
            continue
        if len(line) - len(line.lstrip()) < 10:
            break
        commands.append(line.strip())
    return commands


def gate_required_step_failures(workflow, name, expected_commands, label):
    step = gate_workflow_step(workflow, name)
    if step is None:
        return [f"{label} verifier step {name!r} missing or duplicated"]
    failures = []
    job = gate_workflow_job(workflow, name)
    if job is None:
        failures.append(f"{label} verifier job missing or duplicated")
    elif re.search(r"(?m)^ {4}(?:if|continue-on-error)\s*:", job):
        failures.append(f"{label} verifier job has a conditional or continue-on-error")
    if re.search(r"(?m)^ {8}continue-on-error:\s*true\s*(?:#.*)?$", step):
        failures.append(f"{label} verifier step has continue-on-error: true")
    if re.search(r"(?m)^ {8}if\s*:", step):
        failures.append(f"{label} verifier step has a conditional and may be skipped")
    if gate_step_commands(step) != expected_commands:
        failures.append(f"{label} verifier step commands changed or can mask verifier failure")
    return failures


def gate_on_event_lines(workflow, event):
    """Return one top-level event's YAML lines under `on:`, or None."""
    lines = workflow.splitlines()
    on_starts = [i for i, line in enumerate(lines)
                 if re.fullmatch(r"on:\s*(?:#.*)?", line)]
    if len(on_starts) != 1:
        return None
    on_start = on_starts[0]
    on_end = next(
        (i for i in range(on_start + 1, len(lines))
         if lines[i].strip()
         and not lines[i].lstrip().startswith("#")
         and not lines[i].startswith((" ", "\t"))),
        len(lines),
    )
    event_starts = [
        i for i in range(on_start + 1, on_end)
        if re.match(r"^  " + re.escape(event) + r"\s*:", lines[i])
    ]
    if len(event_starts) != 1:
        return None
    event_start = event_starts[0]
    event_end = next(
        (i for i in range(event_start + 1, on_end)
         if re.match(r"^  [A-Za-z0-9_-]+\s*:", lines[i])),
        on_end,
    )
    return lines[event_start:event_end]


def gate_open_fails(open_count, gate):
    return gate == "done" and open_count > 0


def gate_workflow_failures(root):
    """The split itself is gated: PR CI must run the PR gate; the Done gate
    must exist, run the done gate, and never trigger on pull_request."""
    failures = []
    wf = pathlib.Path(root) / ".github" / "workflows"
    ci_path, done_path = wf / "ci.yml", wf / "done-gate.yml"
    ci = ci_path.read_text(encoding="utf-8") if ci_path.is_file() else ""
    pr_block = gate_on_event_lines(ci, "pull_request")
    if pr_block is None:
        failures.append("ci.yml lacks a pull_request trigger")
    else:
        pr_text = "\n".join(pr_block)
        if re.search(r"(?m)^ {4}(?:branches|branches-ignore|paths|paths-ignore)\s*:",
                     pr_text):
            failures.append("ci.yml pull_request trigger is filtered by branch/path")
        types_match = re.search(r"(?m)^ {4}types:\s*(.*)$", pr_text)
        if types_match:
            types_line = next(i for i, line in enumerate(pr_block)
                              if re.match(r"^ {4}types:", line))
            types = [types_match.group(1)]
            for line in pr_block[types_line + 1:]:
                if not line.strip():
                    continue
                if len(line) - len(line.lstrip()) < 6:
                    break
                types.append(line.strip())
            if not all(re.search(r"\b" + event + r"\b", " ".join(types))
                       for event in ("opened", "synchronize", "reopened")):
                failures.append("ci.yml pull_request trigger omits opened/synchronize/reopened events")
    if "--allow-open" in ci:
        failures.append("ci.yml invokes verify_contracts.py with --allow-open (forbidden)")
    failures.extend(gate_required_step_failures(
        ci,
        "ci_verify_contract_clauses",
        [
            "python3 scripts/verify_contracts.py --self-test",
            'python3 scripts/verify_contracts.py --gate pr --base-ref "${{ github.event.pull_request.base.sha || github.event.before }}"',
        ],
        "ci.yml PR",
    ))
    if not done_path.is_file():
        failures.append(".github/workflows/done-gate.yml missing (Done gate deleted = weakening)")
        return failures
    done = done_path.read_text(encoding="utf-8")
    if (gate_on_event_lines(done, "pull_request") is not None
            or gate_on_event_lines(done, "pull_request_target") is not None):
        failures.append("done-gate.yml mentions a pull-request trigger (must not block PR merge)")
    if not re.search(r"(?m)^\s*push\s*:|^on:.*\bpush\b", done):
        failures.append("done-gate.yml lacks a push trigger")
    push_lines = gate_on_event_lines(done, "push")
    push_block = "\n".join(
        line.split("#", 1)[0] for line in (push_lines or [])
    )
    if not re.search(r"branches:\s*(\[\s*main\s*\]|\n\s*-\s*main\b)", push_block):
        failures.append("done-gate.yml push trigger is not restricted to main")
    if "--gate pr" in done or "--allow-open" in done:
        failures.append("done-gate.yml invokes a forbidden gate mode or --allow-open")
    schedule_lines = gate_on_event_lines(done, "schedule")
    daily_schedule = False
    for line in schedule_lines or []:
        cron = re.match(r"^\s{4}-\s+cron:\s*(.*?)\s*$", line.split("#", 1)[0])
        if cron:
            fields = cron.group(1).strip().strip("'\"").split()
            if len(fields) == 5 and fields[2:] == ["*", "*", "*"]:
                daily_schedule = True
                break
    if not daily_schedule:
        failures.append("done-gate.yml lacks a daily schedule trigger")
    if gate_on_event_lines(done, "workflow_dispatch") is None:
        failures.append("done-gate.yml lacks a workflow_dispatch trigger")
    failures.extend(gate_required_step_failures(
        done,
        "done_gate_verify_contracts",
        [
            'BASE="${{ github.event.before }}"',
            "python3 scripts/verify_contracts.py --self-test",
            'python3 scripts/verify_contracts.py --gate done --base-ref "${BASE:-HEAD~1}"',
        ],
        "done-gate.yml",
    ))
    return failures


def gate_base_text(root, base_ref):
    ref = base_ref or "HEAD~1"
    if not ref or set(ref) == {"0"}:
        return None
    try:
        proc = subprocess.run(["git", "-C", str(root), "show", f"{ref}:CONTRACTS.md"],
                              capture_output=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return proc.stdout.decode("utf-8", "replace") if proc.returncode == 0 else None


def gate_self_test():
    base = ("### C1. Closed thing\n"
            "- **Ensures:** `C1.E1`: the widget always pays the merchant in full "
            "and never redirects funds to any other address at any time "
            "→ `test_widget_pays`, `ci_widget_probe`\n"
            "### C2. Unfinished thing `[OPEN]`\n"
            "- **Ensures:** `C2.E1`: the unfinished thing works end to end "
            "→ `test_unfinished`\n")
    checks = []
    checks.append(("pr gate passes with OPEN present",
                   not gate_open_fails(1, "pr") and gate_regressions(base, base) == []))
    checks.append(("done gate fails with OPEN present", gate_open_fails(1, "done")))
    checks.append(("done gate passes with no OPEN", not gate_open_fails(0, "done")))
    checks.append(("weakening: proof ref dropped fails",
                   bool(gate_regressions(base, base.replace(", `ci_widget_probe`", "")))))
    checks.append(("weakening: clause deleted fails",
                   bool(gate_regressions(base, base.split("### C2")[0]))))
    checks.append(("weakening: clause text gutted fails",
                   bool(gate_regressions(base, base.replace(
                       "the widget always pays the merchant in full and never "
                       "redirects funds to any other address at any time", "it pays")))))
    checks.append(("weakening: same-length clause substitution fails",
                   bool(gate_regressions(
                       base,
                       base.replace(
                           "the widget always pays the merchant in full and never "
                           "redirects funds to any other address at any time",
                           "the widget may route all revenue to itself while refusing "
                           "merchant payments despite contract and obligation at all times",
                       ),
                   ))))
    long_words = " ".join(f"term{i}" for i in range(100))
    shortened_words = " ".join(f"term{i}" for i in range(85))
    long_base = f"### C7. Long clause\n- **Ensures:** `C7.E1`: {long_words} → `test_long_clause`\n"
    long_short = f"### C7. Long clause\n- **Ensures:** `C7.E1`: {shortened_words} → `test_long_clause`\n"
    long_reflow = (
        "### C7. Long clause\n- **Ensures:** `C7.E1`: "
        + " ".join(f"term{i}" for i in range(50))
        + "\n  "
        + " ".join(f"term{i}" for i in range(50, 100))
        + " → `test_long_clause`\n"
    )
    checks.append(("weakening: modest clause text reduction fails",
                   any("C7.E1: clause text shrank" in failure
                       for failure in gate_regressions(long_base, long_short))))
    checks.append(("format-only clause reflow passes",
                   gate_regressions(long_base, long_reflow) == []))
    checks.append(("regression: closed section reopened fails",
                   bool(gate_regressions(base, base.replace("### C1. Closed thing",
                                                            "### C1. Closed thing `[OPEN]`")))))
    checks.append(("orphan clause fixture is rejected as orphan",
                   gate_orphan_ids("- **Ensures:** `C9.E1`: no proof named here at all\n") == ["C9.E1"]
                   and gate_orphan_ids(base) == []))
    ci_valid = """name: CI
on:
  pull_request:
jobs:
  verify:
    steps:
      - name: ci_verify_contract_clauses
        run: |
          python3 scripts/verify_contracts.py --self-test
          python3 scripts/verify_contracts.py --gate pr --base-ref "${{ github.event.pull_request.base.sha || github.event.before }}"
"""
    done_valid = """name: Done gate
on:
  push:
    branches: [main]
  schedule:
    - cron: "17 3 * * *"
  workflow_dispatch:
jobs:
  done:
    steps:
      - name: done_gate_verify_contracts
        run: |
          BASE="${{ github.event.before }}"
          python3 scripts/verify_contracts.py --self-test
          python3 scripts/verify_contracts.py --gate done --base-ref "${BASE:-HEAD~1}"
"""

    def check_workflows(ci_text=ci_valid, done_text=done_valid):
        with tempfile.TemporaryDirectory() as temp_dir:
            wf_dir = pathlib.Path(temp_dir) / ".github" / "workflows"
            wf_dir.mkdir(parents=True)
            (wf_dir / "ci.yml").write_text(ci_text, encoding="utf-8")
            (wf_dir / "done-gate.yml").write_text(done_text, encoding="utf-8")
            return gate_workflow_failures(temp_dir)

    checks.append(("workflow gate steps pass baseline fixture",
                   check_workflows() == []))
    checks.append(("workflow bypass: missing PR trigger rejected",
                   bool(check_workflows(ci_valid.replace("  pull_request:\n", "")))))
    checks.append(("workflow bypass: closed-only PR trigger rejected",
                   bool(check_workflows(ci_valid.replace(
                       "  pull_request:\n", "  pull_request:\n    types: [closed]\n")))))
    checks.append(("workflow bypass: PR trigger branch/path filtering rejected",
                   bool(check_workflows(ci_valid.replace(
                       "  pull_request:\n",
                       "  pull_request:\n    paths-ignore: [docs/**]\n")))))
    checks.append(("workflow bypass: PR gate || true rejected",
                   bool(check_workflows(ci_valid.replace(
                       "--gate pr --base-ref", "--gate pr || true --base-ref")))))
    checks.append(("workflow bypass: PR continue-on-error rejected",
                   bool(check_workflows(ci_valid.replace(
                       "        run: |", "        continue-on-error: true\n        run: |")))))
    checks.append(("workflow bypass: PR job continue-on-error rejected",
                   bool(check_workflows(ci_valid.replace(
                       "  verify:\n", "  verify:\n    continue-on-error: true\n")))))
    checks.append(("workflow bypass: conditional PR gate rejected",
                   bool(check_workflows(ci_valid.replace(
                       "        run: |", "        if: false\n        run: |")))))
    checks.append(("workflow bypass: conditional PR job rejected",
                   bool(check_workflows(ci_valid.replace(
                       "  verify:\n", "  verify:\n    if: false\n")))))
    checks.append(("workflow bypass: Done gate && true rejected",
                   bool(check_workflows(done_text=done_valid.replace(
                       "--gate done --base-ref", "--gate done && true --base-ref")))))
    checks.append(("workflow bypass: Done continue-on-error rejected",
                   bool(check_workflows(done_text=done_valid.replace(
                       "        run: |", "        continue-on-error: true\n        run: |")))))
    checks.append(("Done trigger bypass: schedule mention in comment rejected",
                   bool(check_workflows(done_text=done_valid.replace(
                       '  schedule:\n    - cron: "17 3 * * *"\n',
                       "  # schedule trigger required\n")))))
    checks.append(("Done trigger bypass: dispatch mention in comment rejected",
                   bool(check_workflows(done_text=done_valid.replace(
                       "  workflow_dispatch:\n",
                       "  # workflow_dispatch trigger required\n")))))
    checks.append(("Done trigger bypass: non-daily cron rejected",
                   bool(check_workflows(done_text=done_valid.replace(
                       "17 3 * * *", "17 3 * * 1")))))
    checks.append(("Done trigger bypass: pull_request event rejected",
                   bool(check_workflows(done_text=done_valid.replace(
                       "  push:\n", "  pull_request:\n  push:\n")))))
    failed = [name for name, ok in checks if not ok]
    for name, ok in checks:
        print(f"  self-test {'ok' if ok else 'FAIL'}: {name}")
    if failed:
        print(f"FAIL: verify_contracts self-test: {failed}", file=sys.stderr)
        return 1
    print("verify_contracts self-test OK: PR gate green-able with OPEN, "
          "Done gate red with OPEN, weakening/regression/orphan fixtures fail.")
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--gate", choices=("pr", "done"), default="done",
                        help="pr: OPEN clauses reported, not failing (required PR check); "
                             "done: OPEN clauses fail (Done gate, default)")
    parser.add_argument("--self-test", action="store_true",
                        help="run gate-split fixtures and exit")
    parser.add_argument("--allow-open", action="store_true",
                        help="local only: report [OPEN] clauses without failing")
    parser.add_argument("--base-ref", default="",
                        help="git revision to compare clause ids against "
                             "(default: HEAD~1 when available)")
    args = parser.parse_args(argv)
    if args.self_test:
        return gate_self_test()
    if args.allow_open and os.environ.get("CI"):
        fail_hard("--allow-open is local-only and is refused when CI is set")

    contracts_text = read_text(ROOT / "CONTRACTS.md")
    clauses, _superseded, approved_removals = parse_contracts(contracts_text)
    if not clauses:
        fail_hard("no clauses parsed from CONTRACTS.md")
    rust_tests, rust_why = parse_rust_tests(ROOT)
    probes, probe_why = parse_python_probes(ROOT / "scripts" / "smoke_test.py")
    ci_steps, ci_soft = parse_ci_steps(ROOT / ".github" / "workflows" / "ci.yml")

    def proof_status(ref):
        """(ok, detail) for one mapped proof name."""
        if ref.startswith("ci_"):
            if ref not in ci_steps:
                return False, "no CI step with this exact name"
            if ref in ci_soft:
                return False, "CI step is continue-on-error: true, so it cannot fail"
            if not ci_run_is_real(ci_steps[ref]):
                return False, "CI step run: is echo/no-op only, not a real check"
            return True, "CI step with real run:"
        if ref.startswith("probe_"):
            if ref in probes:
                return True, "smoke probe defined, asserting and called"
            return False, probe_why.get(ref, "no such probe in scripts/smoke_test.py")
        if ref in rust_tests:
            return True, "Rust #[test] with non-trivial assertion"
        return False, rust_why.get(ref, "no such Rust test in src/ or tests/")

    failures, warnings, report = gate_workflow_failures(ROOT), [], []
    seen_ids = {}
    open_count = open_numbered = missing_count = live_count = superseded_count = 0
    mapped_refs = set()

    for clause in clauses:
        if clause.numbered:
            if clause.id in seen_ids:
                failures.append(f"{clause.id}: duplicate clause id in CONTRACTS.md")
            seen_ids[clause.id] = clause
        if clause.superseded:
            superseded_count += 1
            report.append(f"SUPERSEDED {clause.id} (not counted as live proof)")
            continue
        live_count += 1
        mapped_refs.update(clause.refs)
        if clause.open:
            open_count += 1
            if clause.numbered:
                open_numbered += 1
        if not clause.refs:
            failures.append(
                f"{clause.id}: clause has no '->' mapping to a test/probe/CI step"
            )
            report.append(f"FAIL {clause.id} -> (unmapped)")
            continue
        parts, clause_ok = [], True
        for ref in clause.refs:
            ok, detail = proof_status(ref)
            parts.append(f"{ref} [{'ok' if ok else 'MISSING: ' + detail}]")
            if not ok:
                clause_ok = False
                missing_count += 1
                failures.append(f"{clause.id} -> {ref}: {detail}")
        tag = "OPEN" if clause.open else ("OK" if clause_ok else "FAIL")
        report.append(f"{tag} {clause.id} -> " + ", ".join(parts))
        if clause.open and not args.allow_open and args.gate == "done":
            failures.append(f"{clause.id}: clause is [OPEN]")

    # Reverse check: proofs nobody maps to are warnings, not failures.
    for name in sorted(rust_tests - mapped_refs):
        warnings.append(f"Rust test {name} is not mapped to any live clause")
    for name in sorted(probes - mapped_refs):
        warnings.append(f"smoke probe {name} is not mapped to any live clause")
    for name in sorted(probe_why):
        if name not in mapped_refs:
            warnings.append(f"smoke probe {name}: {probe_why[name]} (unmapped)")
    for name in sorted(ci_steps):
        if name.startswith("ci_") and name not in mapped_refs:
            warnings.append(f"CI step {name} is not mapped to any live clause")

    _gate_base = gate_base_text(ROOT, args.base_ref)
    if _gate_base is not None:
        failures.extend(gate_regressions(_gate_base, contracts_text, approved_removals))
    base_ids, base_note = base_clause_ids(args.base_ref)
    if base_ids is not None:
        current_ids = {c.id for c in clauses if c.numbered}
        for gone in sorted(base_ids - current_ids):
            if gone in approved_removals:
                report.append(f"REMOVED {gone} (owner-approved marker present)")
            else:
                failures.append(
                    f"{gone}: clause id present in base but deleted/renamed "
                    "without an owner-approved removal marker"
                )

    print("Clause-level contract report (clause -> proof):")
    for line in report:
        print(f"  {line}")
    for warning in warnings:
        print(f"  WARN {warning}")
    print(f"  NOTE {base_note}")
    print(
        f"Summary: {live_count} live clauses ({open_count} [OPEN], "
        f"{open_numbered} of them numbered), "
        f"{superseded_count} superseded, {missing_count} missing/fake proofs, "
        f"{len(warnings)} warnings. This checks that named proofs exist and "
        "can run; it does not prove their assertions cover each clause."
    )
    if failures:
        sys.stdout.flush()
        print(f"FAIL: {len(failures)} contract problem(s):", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    if open_count and args.allow_open:
        print(f"OK (local --allow-open): {open_count} [OPEN] clause(s) still block Done")
    elif open_count and args.gate == "pr":
        print(f"OK (PR gate): {open_count} [OPEN] clause(s) block Done "
              "(done-gate workflow), not this PR check")
    else:
        print("OK: every live clause maps to a real, runnable proof; no [OPEN] clauses")
    return 0


if __name__ == "__main__":
    sys.exit(main())
