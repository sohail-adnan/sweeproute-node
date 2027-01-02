#!/usr/bin/env python3
"""Gate 6: token-based duplication detector (Type-2 clones). Stdlib only;
fails closed.

Tokenises production Rust (src/, crates/*/src/) and TypeScript/TSX
(web/src/), normalising identifiers to ID, numeric literals to NUM and
string/char literals to STR, so a copied block still matches after every
identifier and literal in it is renamed. A duplicated block is a maximal
run of >= THRESHOLD normalised tokens occurring at >= 2 non-overlapping
locations. Each group of k occurrences contributes k-1 extra copies.

Existing duplicates are frozen in duplication-baseline.json, one entry
per group, each naming the cleanup packet that will remove it.

PASS RULE — the aggregate ratchet (settled by Sohail, 2027-01-02,
packet N-D5; this replaced the original group-identity rule). The gate
passes only when ALL of these hold:
  (a) the baseline exactly matches the detected groups (same ids,
      tokens and occurrence counts): the baseline is regenerated in
      the same pull request as any change that alters the clone set,
      so a stale or hand-edited baseline fails;
  (b) no single clone group exceeds GROUP_CAP_TOKENS total tokens
      (tokens x occurrences, counting every copy);
  (c) vs the PR base ref, when the baseline changed at all, BOTH
      aggregate totals strictly fall: total duplicated tokens
      (sum of tokens x extra copies) AND total extra copies. A change
      that merely reshapes duplication without reducing both totals
      fails. When the baseline is unchanged vs the base ref there is
      no duplication change to judge and (a)+(b) decide.
      Totals are only comparable within one measurement version:
      when `measurement_version` differs from the base baseline's,
      the detector itself changed (version 2 = the N-D5 balanced-
      brace production extraction, which brought previously hidden
      production code into view and so raised the measured totals
      without any code getting worse), the strict-fall comparison
      is skipped for that transition. The version may never
      decrease, and — closing the escape hatch found by the N-D5
      audit (F1) — the baseline's `measurement_version` must equal
      this gate's MEASUREMENT_VERSION constant exactly, the way
      threshold_tokens and group_cap_tokens are already bound to
      their constants: a JSON-only edit of the version in
      duplication-baseline.json fails in check(), in ratchet_errors()
      and in main(), so skipping the strict-fall comparison by
      bumping one integer is impossible. A legitimate version
      transition changes the detector code (and with it the
      constant) and the baseline together in the same PR.
Why the rule changed (worked example, packet N-D1): a real dedup
moved groups 364 -> 388 while extra copies fell 915 -> 799. The old
identity ratchet read the new group ids as baseline growth and failed
a change that had genuinely reduced duplication; the aggregate totals
read it correctly. This is a measurement correction, not a weakening:
removals in one place can no longer hide growth in another beyond the
per-group cap in (b). Recording remaining handler similarity as
hand-rolled registry exceptions to make the old gate pass was
explicitly rejected by Sohail and is not done.

Scope decisions: tests are excluded (Rust files named tests.rs and
every #[cfg(test)] item wherever it sits in a file — see
scripts/gate_text.py, whose balanced-brace production extraction
replaced the old "cut at the first #[cfg(test)]" rule that hid
production code placed after an early test item; *.test.* / *.spec.* /
*.d.ts on the TS side) because production code is the priority;
generated files (a GENERATED / do-not-edit banner in the first lines,
*.generated.*) are excluded because their source of truth is the
generator.

No external clone tool (jscpd, PMD/CPD) is used: every gate script in
scripts/ is stdlib-only Python and CI installs nothing new without
owner approval, so the detector follows the same convention.
"""
import argparse, hashlib, json, pathlib, re, subprocess, sys, tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import gate_text

THRESHOLD = 50  # normalised tokens; see PR body for the justification

# Per-group size cap (aggregate ratchet rule (b), packet N-D5): a
# single clone group's total size, tokens x occurrences counting every
# copy, may not exceed this. Set from the fully visible distribution
# measured when the rule landed (2027-01-02, after the cfg(test)
# visibility fix): largest group 4,644 tokens, second largest 1,550,
# median 146. 5,000 sits just above the one outlier group and more
# than 3x above every other group, so the cap binds exactly the
# failure mode it exists for — one giant clone family growing unseen
# behind aggregate reductions elsewhere. Raising it requires owner
# approval (the ratchet below fails if the baseline records a higher
# cap than this constant).
GROUP_CAP_TOKENS = 5000

# Measurement version: 1 = the original detector (file cut at its
# first #[cfg(test)]); 2 = balanced-brace production extraction
# (gate_text.production_text, packet N-D5). Totals are only compared
# within one version; see the pass rule in the module docstring.
MEASUREMENT_VERSION = 2

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASELINE = ROOT / "duplication-baseline.json"

RUST_KEYWORDS = set("as break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while async await dyn abstract become box do final macro override priv typeof unsized virtual yield try".split())
TS_KEYWORDS = set("break case catch class const continue debugger default delete do else export extends false finally for function if import in instanceof new return super switch this throw true try typeof var void while with yield let static enum implements interface package private protected public abstract async await of type readonly declare namespace module get set from is as keyof infer never unknown any string number boolean object symbol undefined null".split())

_IDENT = re.compile(r"[A-Za-z_$][A-Za-z0-9_$]*")
_NUMBER = re.compile(r"[0-9][0-9A-Za-z_.]*")


def _scan_quoted(text, i, quote):
    """Index just past the quoted literal starting at i (handles escapes)."""
    j = i + 1
    while j < len(text):
        if text[j] == "\\":
            j += 2
            continue
        if text[j] == quote:
            return j + 1
        j += 1
    return len(text)


def _scan_template(text, i):
    """Index just past the template literal starting at i (backtick)."""
    j = i + 1
    depth = 0
    while j < len(text):
        c = text[j]
        if c == "\\":
            j += 2
            continue
        if depth == 0 and c == "`":
            return j + 1
        if c == "$" and j + 1 < len(text) and text[j + 1] == "{":
            depth += 1
            j += 2
            continue
        if depth and c == "{":
            depth += 1
        elif depth and c == "}":
            depth -= 1
        j += 1
    return len(text)


def _scan_rust_raw_string(text, i):
    """If text[i:] starts a raw string r#*\"...\"#*, return its end index."""
    m = re.match(r"r(#+)\"", text[i:])
    if not m:
        return None
    close = '"' + m.group(1)
    end = text.find(close, i + m.end())
    return len(text) if end < 0 else end + len(close)


def tokenize(text, lang):
    """Return (tokens, lines): normalised token strings + 1-based line per token."""
    keywords = RUST_KEYWORDS if lang == "rs" else TS_KEYWORDS
    toks, lines = [], []
    i, line, n = 0, 1, len(text)
    prev_sig = ""  # previous significant token, for the TS regex heuristic
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
            continue
        if c in " \t\r":
            i += 1
            continue
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
            continue
        if text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    if text[j] == "\n":
                        line += 1
                    j += 1
            i = j
            continue
        start_line = line
        if lang == "rs" and c == "r" and (end := _scan_rust_raw_string(text, i)) is not None:
            toks.append("STR")
            lines.append(start_line)
            line += text.count("\n", i, end)
            i = end
            prev_sig = "STR"
            continue
        if c in "\"'" or (lang == "ts" and c == "`"):
            if lang == "ts" and c == "`":
                end = _scan_template(text, i)
            elif lang == "rs" and c == "'":
                # char literal vs lifetime: 'x' or '\n' is a char, else lifetime tick
                m = re.match(r"'(\\.|[^\\'])'", text[i:])
                if not m:
                    toks.append("'")
                    lines.append(start_line)
                    i += 1
                    prev_sig = "'"
                    continue
                end = i + m.end()
            else:
                end = _scan_quoted(text, i, c)
            toks.append("STR")
            lines.append(start_line)
            line += text.count("\n", i, end)
            i = end
            prev_sig = "STR"
            continue
        if lang == "ts" and c == "/" and prev_sig not in ("ID", "NUM", "STR", ")", "]", "}"):
            end = _scan_quoted(text, i, "/")
            if end <= n and "\n" not in text[i:end]:
                j = end
                while j < n and text[j].isalpha():
                    j += 1
                toks.append("STR")
                lines.append(start_line)
                i = j
                prev_sig = "STR"
                continue
        m = _IDENT.match(text, i)
        if m:
            word = m.group(0)
            if lang == "rs" and word == "r" and text.startswith("#", m.end()):
                m2 = _IDENT.match(text, m.end() + 1)  # raw identifier r#name
                if m2:
                    toks.append("ID")
                    lines.append(start_line)
                    i = m2.end()
                    prev_sig = "ID"
                    continue
            toks.append(word if word in keywords else "ID")
            lines.append(start_line)
            prev_sig = "ID" if word not in keywords else word
            i = m.end()
            continue
        m = _NUMBER.match(text, i)
        if m:
            toks.append("NUM")
            lines.append(start_line)
            prev_sig = "NUM"
            i = m.end()
            continue
        toks.append(c)
        lines.append(start_line)
        prev_sig = c
        i += 1
    return toks, lines


def collect_sources(root):
    """Production source files as (relative path, language), gate scope."""
    out = []
    for p in sorted(root.rglob("*.rs")):
        rel = p.relative_to(root)
        if "target" in rel.parts or p.name == "tests.rs":
            continue
        if rel.parts[0] == "src" or (rel.parts[0] == "crates" and "src" in rel.parts):
            out.append((rel, "rs"))
    web = root / "web" / "src"
    if web.is_dir():
        for p in sorted(web.rglob("*")):
            if p.suffix not in (".ts", ".tsx") or not p.is_file():
                continue
            name = p.name
            if ".test." in name or ".spec." in name or name.endswith(".d.ts") or ".generated." in name:
                continue
            head = p.read_text(errors="replace")[:400].lower()
            if "generated" in head and "do not edit" in head:
                continue
            out.append((p.relative_to(root), "ts"))
    return out


def load_file_tokens(root, rel, lang):
    text = (root / rel).read_text(errors="replace")
    if lang == "rs":
        # Production code only: every #[cfg(test)] item blanked
        # wherever it sits (gate_text), so production code after an
        # early test item stays in view (N-D5 blind-spot fix).
        text = gate_text.production_text(text)
    return tokenize(text, lang)


def find_clones(root, threshold=THRESHOLD):
    """Return clone groups: dicts with signature, tokens, occurrences
    [(rel_path, line), ...] and extra_copies = occurrences - 1."""
    files = []  # (rel str, token id list, line list, token strings)
    vocab = {}
    for rel, lang in collect_sources(root):
        toks, lines = load_file_tokens(root, rel, lang)
        ids = []
        for t in toks:
            if t not in vocab:
                vocab[t] = len(vocab)
            ids.append(vocab[t])
        files.append((str(rel), ids, lines, toks))
    base, mask = 1000003, (1 << 64) - 1
    powb = pow(base, threshold - 1, 1 << 64)
    windows = {}
    for fi, (_, ids, _, _) in enumerate(files):
        if len(ids) < threshold:
            continue
        h = 0
        for k in range(threshold):
            h = (h * base + ids[k] + 1) & mask
        windows.setdefault(h, []).append((fi, 0))
        for s in range(1, len(ids) - threshold + 1):
            h = ((h - (ids[s - 1] + 1) * powb) * base + ids[s + threshold - 1] + 1) & mask
            windows.setdefault(h, []).append((fi, s))
    runs = {}
    for positions in windows.values():
        if len(positions) < 2:
            continue
        first = positions[0]
        ref = files[first[0]][1][first[1]:first[1] + threshold]
        occ = [(fi, s) for fi, s in positions if files[fi][1][s:s + threshold] == ref]
        if len(occ) < 2:
            continue
        # extend backward then forward while every occurrence agrees
        while all(s > 0 for _, s in occ) and len({files[fi][1][s - 1] for fi, s in occ}) == 1:
            occ = [(fi, s - 1) for fi, s in occ]
        length = threshold
        while all(s + length < len(files[fi][1]) for fi, s in occ) and \
                len({files[fi][1][s + length] for fi, s in occ}) == 1:
            length += 1
        # drop occurrences overlapping an earlier kept one in the same file
        kept = []
        for fi, s in sorted(occ):
            if any(kfi == fi and s < ks + length and ks < s + length for kfi, ks in kept):
                continue
            kept.append((fi, s))
        if len(kept) < 2:
            continue
        runs[(tuple(kept), length)] = kept
    groups = []
    # Greedy largest-first covering: accept a run only for occurrences
    # whose token ranges do not overlap a run already accepted, so one
    # copied region is reported once instead of once per shifted window.
    ordered = sorted(runs.items(),
                     key=lambda kv: (-kv[0][1] * (len(kv[1]) - 1), -kv[0][1]))
    covered = {}
    kept_runs = []
    for (_, length), occ in ordered:
        free = [(fi, s) for fi, s in occ
                if not any(s < e and cs < s + length for cs, e in covered.get(fi, []))]
        if len(free) < 2:
            continue
        for fi, s in free:
            covered.setdefault(fi, []).append((s, s + length))
        kept_runs.append((free, length))
    for occ, length in kept_runs:
        fi0, s0 = occ[0]
        seq = files[fi0][3][s0:s0 + length]
        sig = hashlib.sha256("\x00".join(seq).encode()).hexdigest()[:16]
        groups.append({
            "id": sig,
            "tokens": length,
            "occurrences": len(occ),
            "extra_copies": len(occ) - 1,
            "locations": sorted(f"{files[fi][0]}:{files[fi][2][s]}" for fi, s in occ),
        })
    return sorted(groups, key=lambda g: g["id"])


def entry_totals(entries):
    """Aggregate totals for a list of baseline entries / detected
    groups: (total duplicated tokens on the extra-copies basis, total
    extra copies)."""
    dup_tokens = sum(e["tokens"] * e["extra_copies"] for e in entries)
    extra = sum(e["extra_copies"] for e in entries)
    return dup_tokens, extra


def _entries_signature(baseline):
    return {
        e["id"]: (e["tokens"], e["occurrences"])
        for e in baseline.get("entries", [])
    }


def ratchet_errors(base, cur):
    """Aggregate ratchet vs the base ref (settled rule, N-D5): when
    the baseline changed at all, BOTH totals must strictly fall; a
    reshape without reduction fails. An unchanged baseline has no
    duplication change to judge and passes this check."""
    errs = []
    if cur.get("threshold_tokens", THRESHOLD) > base.get("threshold_tokens", THRESHOLD):
        errs.append(f"baseline weakened: threshold_tokens {base.get('threshold_tokens', THRESHOLD)} -> {cur.get('threshold_tokens', THRESHOLD)} (owner approval required)")
    if cur.get("group_cap_tokens", GROUP_CAP_TOKENS) > base.get("group_cap_tokens", GROUP_CAP_TOKENS):
        errs.append(f"baseline weakened: group_cap_tokens {base.get('group_cap_tokens', GROUP_CAP_TOKENS)} -> {cur.get('group_cap_tokens', GROUP_CAP_TOKENS)} (owner approval required)")
    b_ver = base.get("measurement_version", 1)
    c_ver = cur.get("measurement_version", 1)
    if c_ver != MEASUREMENT_VERSION:
        # F1: the current baseline's version is bound to the gate's
        # constant. Without this, any future PR could bump the one
        # integer in the JSON, make c_ver != b_ver, and have the
        # strict-fall comparison below skipped while duplication
        # rises. A legitimate transition bumps the constant in this
        # file (with the detector change) and the baseline together.
        errs.append(f"baseline measurement_version {cur.get('measurement_version')} != gate MEASUREMENT_VERSION {MEASUREMENT_VERSION} (a JSON-only version bump cannot skip the aggregate ratchet; change the detector and the constant together, with owner approval)")
    if c_ver < b_ver:
        errs.append(f"baseline weakened: measurement_version {b_ver} -> {c_ver} (the measurement may only move forward)")
    if _entries_signature(base) == _entries_signature(cur):
        return errs
    if c_ver != b_ver:
        # The detector changed between the two baselines, so the
        # totals are not comparable; the strict-fall check applies
        # from the first same-version change onward. The per-group
        # cap and the exact-match rule still bind this PR.
        print(f"note: measurement_version {b_ver} -> {c_ver}; aggregate strict-fall comparison skipped for the instrument transition (audit checks the version bump)")
        return errs
    b_tokens, b_extra = entry_totals(base.get("entries", []))
    c_tokens, c_extra = entry_totals(cur.get("entries", []))
    if not c_tokens < b_tokens:
        errs.append(f"aggregate ratchet: total duplicated tokens must strictly fall when the baseline changes: {b_tokens} -> {c_tokens} (a reshape without reduction fails)")
    if not c_extra < b_extra:
        errs.append(f"aggregate ratchet: total extra copies must strictly fall when the baseline changes: {b_extra} -> {c_extra} (a reshape without reduction fails)")
    return errs


def check(baseline, groups):
    """Compare detected groups against the baseline under the
    aggregate rule: the baseline must match detection exactly (it is
    regenerated in the same PR as any clone-set change) and no group
    may exceed the per-group cap."""
    errs = []
    if baseline.get("measurement_version") != MEASUREMENT_VERSION:
        errs.append(f"baseline measurement_version {baseline.get('measurement_version')} != gate MEASUREMENT_VERSION {MEASUREMENT_VERSION} (a JSON-only version bump cannot skip the aggregate ratchet; change the detector and the constant together, with owner approval)")
    if baseline.get("group_cap_tokens", GROUP_CAP_TOKENS) != GROUP_CAP_TOKENS:
        errs.append(f"baseline group_cap_tokens {baseline.get('group_cap_tokens')} != gate cap {GROUP_CAP_TOKENS} (raising the cap requires owner approval)")
    recorded = baseline.get("totals")
    if recorded is not None:
        dup_tokens, extra = entry_totals(baseline.get("entries", []))
        if recorded.get("total_duplicated_tokens") != dup_tokens or recorded.get("total_extra_copies") != extra:
            errs.append(f"baseline totals block does not match its entries: recorded {recorded} vs computed duplicated_tokens={dup_tokens} extra_copies={extra} (regenerate the baseline)")
    bmap = {}
    for e in baseline.get("entries", []):
        if not str(e.get("cleanup_packet", "")).strip():
            errs.append(f"baseline entry {e.get('id', '?')} names no cleanup packet")
        bmap[e["id"]] = e
    seen = set()
    for g in groups:
        seen.add(g["id"])
        size = g["tokens"] * g["occurrences"]
        if size > GROUP_CAP_TOKENS:
            errs.append(f"clone group {g['id']} exceeds the per-group cap: {g['tokens']} tokens x{g['occurrences']} occurrences = {size} > {GROUP_CAP_TOKENS} total tokens at {', '.join(g['locations'][:4])}")
        e = bmap.get(g["id"])
        if e is None:
            errs.append(f"new duplicate not in baseline: {g['tokens']} tokens x{g['occurrences']} at {', '.join(g['locations'][:4])} (extract the shared code or regenerate the baseline in the same PR; the aggregate ratchet vs the base ref then judges the change)")
        elif g["occurrences"] != e["occurrences"] or g["tokens"] != e["tokens"]:
            errs.append(f"baseline entry {g['id']} does not match detection: recorded {e['tokens']} tokens x{e['occurrences']} occurrences, found {g['tokens']} x{g['occurrences']} at {', '.join(g['locations'][:4])} (regenerate the baseline in the same PR)")
    for eid in bmap:
        if eid not in seen:
            errs.append(f"baseline entry {eid} no longer found in the tree (regenerate the baseline in the same PR; stale entries are not carried)")
    return errs


def _self_test():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        (root / "src").mkdir()
        block = (
            "fn compute_total(items: Vec<u32>, factor: u32) -> u32 {\n"
            "    let mut acc = 0;\n"
            "    for item in items.iter() {\n"
            "        if *item > factor { acc += item * factor; } else { acc += item; }\n"
            "    }\n"
            "    acc + factor\n"
            "}\n")
        (root / "src" / "a.rs").write_text(block + "fn unique_a() -> u32 { 1 }\n")
        # planted duplicate: same block, every identifier and literal renamed
        renamed = (
            "fn tally_scores(entries: Vec<u32>, weight: u32) -> u32 {\n"
            "    let mut running = 41;\n"
            "    for entry in entries.iter() {\n"
            "        if *entry > weight { running += entry * weight; } else { running += entry; }\n"
            "    }\n"
            "    running + weight\n"
            "}\n")
        (root / "src" / "b.rs").write_text(renamed + "fn unique_b() -> u32 { 2 }\n")
        groups = find_clones(root)
        assert groups, "planted renamed duplicate must be caught"
        assert any(g["occurrences"] >= 2 for g in groups), "planted duplicate must have >=2 occurrences"
        clean = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": []}
        assert check(clean, groups), "duplicates with an empty baseline must fail"
        frozen = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": [
            {**g, "cleanup_packet": "cleanup: self-test dedup"} for g in groups]}
        assert not check(frozen, groups), "frozen baseline must pass"
        grown_entry = dict(frozen["entries"][0])
        shrunk = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": [dict(grown_entry, occurrences=grown_entry["occurrences"] - 1)]}
        assert check(shrunk, groups), "occurrences beyond the recorded count must fail"
        assert ratchet_errors(frozen, {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": frozen["entries"] + [dict(grown_entry, id="deadbeefdeadbeef")]}), "grown baseline must fail the ratchet"
        assert ratchet_errors(frozen, {"threshold_tokens": THRESHOLD + 1, "measurement_version": MEASUREMENT_VERSION, "entries": []}), "raised threshold must fail the ratchet"
        assert not ratchet_errors(frozen, frozen), "equal baseline must pass the ratchet"
        assert not ratchet_errors(frozen, {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": []}), "shrunk baseline must pass the ratchet"
        # Aggregate rule (N-D5): a reshape that keeps the same group
        # count but does not reduce BOTH totals must fail, even
        # though every group id is new (the old identity ratchet's
        # blind spot in reverse: churn is not reduction).
        def entry(eid, tokens, occ):
            return {"id": eid, "tokens": tokens, "occurrences": occ,
                    "extra_copies": occ - 1, "locations": ["src/a.rs:1"],
                    "cleanup_packet": "cleanup: self-test dedup"}
        agg_base = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": [
            entry("1111111122222222", 100, 3), entry("3333333344444444", 100, 3),
        ]}  # totals: 400 duplicated tokens, 4 extra copies
        reshaped = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": [
            entry("aaaaaaaabbbbbbbb", 100, 3), entry("ccccccccdddddddd", 100, 3),
        ]}  # all-new ids, identical totals: churn, not reduction
        assert ratchet_errors(agg_base, reshaped), "reshape without reduction must fail the aggregate ratchet"
        tokens_only = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": [
            entry("aaaaaaaabbbbbbbb", 90, 3), entry("ccccccccdddddddd", 100, 3),
        ]}  # tokens fall but extra copies do not: still a fail
        assert ratchet_errors(agg_base, tokens_only), "reduction in only one total must fail the aggregate ratchet"
        reduced = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": [
            entry("aaaaaaaabbbbbbbb", 90, 2),
        ]}  # totals: 90 duplicated tokens, 1 extra copy — both fall
        assert not ratchet_errors(agg_base, reduced), "a genuine aggregate reduction must pass even with all-new group ids"
        # Measurement transition: totals may rise across a version
        # bump (the detector changed, not the code), but a version
        # decrease is a weakening and fails.
        bumped = {"threshold_tokens": THRESHOLD, "measurement_version": 2,
                  "entries": [entry("aaaaaaaabbbbbbbb", 500, 3)]}
        assert not ratchet_errors({**agg_base, "measurement_version": 1}, bumped), "instrument transition must skip the strict-fall comparison"
        lowered = {"threshold_tokens": THRESHOLD, "measurement_version": 0,
                   "entries": agg_base["entries"]}
        assert ratchet_errors({**agg_base, "measurement_version": 2}, lowered), "measurement_version decrease must fail"
        # F1 (audit): a JSON-only version bump — the baseline's
        # version edited to a value the gate's constant does not
        # have, with no detector change — must FAIL even when the
        # rising totals would otherwise be hidden by the
        # version-transition skip above. Both check() and
        # ratchet_errors() bind the version to the constant.
        json_only_bump = {"threshold_tokens": THRESHOLD,
                          "measurement_version": MEASUREMENT_VERSION + 1,
                          "entries": [entry("aaaaaaaabbbbbbbb", 500, 3)]}
        assert ratchet_errors(agg_base, json_only_bump), "JSON-only version bump with rising totals must fail the ratchet (F1)"
        version_errs = check(json_only_bump, [entry("aaaaaaaabbbbbbbb", 500, 3)])
        assert any("measurement_version" in e for e in version_errs), f"JSON-only version bump must fail check(): {version_errs}"
        # Per-group cap (N-D5): one group over the cap fails even
        # when it is baselined at its recorded count.
        big = {"id": "eeeeeeeeffffffff", "tokens": GROUP_CAP_TOKENS // 2 + 1,
               "occurrences": 2, "extra_copies": 1,
               "locations": ["src/a.rs:1", "src/b.rs:1"],
               "cleanup_packet": "cleanup: self-test dedup"}
        cap_base = {"threshold_tokens": THRESHOLD, "measurement_version": MEASUREMENT_VERSION, "entries": [big]}
        cap_errs = check(cap_base, [big])
        assert any("per-group cap" in e for e in cap_errs), f"over-cap group must fail: {cap_errs}"
        # Visibility (N-D5): production code after a #[cfg(test)]
        # module is scanned — the same block placed after a test
        # module in one file and in plain view in another is a clone.
        (root / "src" / "a.rs").write_text(
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { assert!(true); }\n}\n" + block)
        (root / "src" / "b.rs").write_text(renamed + "fn unique_b() -> u32 { 2 }\n")
        vis_groups = find_clones(root)
        assert vis_groups, "production code after a #[cfg(test)] module must be in view"
        # And the test module's own contents are not production: the
        # block existing only inside a test module is not a clone.
        (root / "src" / "a.rs").write_text(
            "#[cfg(test)]\nmod tests {\n" + block + "}\nfn unique_a() -> u32 { 1 }\n")
        assert not find_clones(root), "code inside a #[cfg(test)] module must stay out of view"
        (root / "src" / "b.rs").write_text("fn unique_b() -> u32 { 2 }\nfn other() -> u32 { 3 }\n")
        assert not find_clones(root), "clean tree must report no duplicates"
        assert not check(clean, find_clones(root)), "clean tree must pass"
    print("duplication gate self-test OK")
    return 0


def _packet_for(location):
    """Cleanup-packet label for a newly baselined group, following
    the existing baseline's area naming."""
    rel = location.rsplit(":", 1)[0]
    if rel.startswith("src/api/fiat") or rel.startswith("src/fiat"):
        return "cleanup: fiat rails dedup"
    if rel.startswith("src/db"):
        return "cleanup: db layer dedup"
    if rel.startswith("src/api"):
        return "cleanup: api handlers dedup"
    if rel.startswith("web/"):
        return "cleanup: dashboard pages dedup"
    return f"cleanup: extract shared helper for the duplicated block in {rel}"


def generate_baseline(root, baseline_path):
    """Rewrite the baseline from the current tree (the settled rule
    requires regeneration inside the same PR as any clone-set
    change), preserving cleanup-packet names for groups that already
    exist and recording the aggregate totals and the group cap."""
    groups = find_clones(root)
    existing = {}
    if baseline_path.is_file():
        try:
            existing = {e["id"]: e for e in json.loads(baseline_path.read_text()).get("entries", [])}
        except (ValueError, KeyError):
            existing = {}
    entries = []
    for g in groups:
        packet = existing.get(g["id"], {}).get("cleanup_packet") or _packet_for(g["locations"][0])
        entries.append({**g, "cleanup_packet": packet})
    dup_tokens, extra = entry_totals(entries)
    data = {
        "note": (
            "Gate 6 token-based duplication baseline (threshold "
            f"{THRESHOLD} normalised tokens, production Rust + web TS, "
            "cfg(test) items excluded by balanced-brace extraction). "
            "Aggregate ratchet (settled 2027-01-02, packet N-D5): the "
            "baseline is regenerated in the same PR as any clone-set "
            "change, and vs the PR base ref both totals must strictly "
            "fall; no group may exceed group_cap_tokens total tokens. "
            "Every entry names its cleanup packet."
        ),
        "threshold_tokens": THRESHOLD,
        "measurement_version": MEASUREMENT_VERSION,
        "group_cap_tokens": GROUP_CAP_TOKENS,
        "totals": {
            "groups": len(entries),
            "total_duplicated_tokens": dup_tokens,
            "total_extra_copies": extra,
        },
        "entries": entries,
    }
    baseline_path.write_text(json.dumps(data, indent=2) + "\n")
    print(f"BASELINE WRITTEN: {len(entries)} entries, {dup_tokens} duplicated tokens, {extra} extra copies to {baseline_path}")
    return 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-ref", default="")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--generate-baseline", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return _self_test()
    if args.generate_baseline:
        return generate_baseline(ROOT, BASELINE)
    if not BASELINE.is_file():
        print("DUPLICATION GATE FAILED:\n - duplication-baseline.json missing (fails closed)")
        return 1
    baseline = json.loads(BASELINE.read_text())
    if baseline.get("threshold_tokens", THRESHOLD) != THRESHOLD:
        print(f"DUPLICATION GATE FAILED:\n - baseline threshold_tokens {baseline.get('threshold_tokens')} != detector threshold {THRESHOLD} (lower the detector threshold or re-baseline with owner approval)")
        return 1
    if baseline.get("measurement_version") != MEASUREMENT_VERSION:
        print(f"DUPLICATION GATE FAILED:\n - baseline measurement_version {baseline.get('measurement_version')} != gate MEASUREMENT_VERSION {MEASUREMENT_VERSION} (a JSON-only version bump cannot skip the aggregate ratchet; change the detector and the constant together, with owner approval)")
        return 1
    groups = find_clones(ROOT)
    errors = check(baseline, groups)
    dup_tokens, extra = entry_totals(groups)
    print(f"duplicated blocks >= {THRESHOLD} tokens: {len(groups)} groups, {extra} extra copies, {dup_tokens} duplicated tokens (baseline entries {len(baseline.get('entries', []))}, group cap {GROUP_CAP_TOKENS})")
    if args.base_ref and set(args.base_ref) != {"0"}:
        r = subprocess.run(["git", "show", f"{args.base_ref}:duplication-baseline.json"],
                           cwd=ROOT, capture_output=True, text=True)
        if r.returncode == 0:
            errors += ratchet_errors(json.loads(r.stdout), baseline)
        else:
            print(f"note: no duplication-baseline.json at base {args.base_ref[:12]} (first introduction); ratchet base-diff skipped")
    if errors:
        print("DUPLICATION GATE FAILED:")
        for e in errors:
            print(" -", e)
        return 1
    print("DUPLICATION GATE OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
