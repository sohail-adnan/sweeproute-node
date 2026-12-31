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
per group, each naming the cleanup packet that will remove it. The gate
fails when:
  (a) a duplicated block appears that is not in the baseline;
  (b) a baseline entry is found with more occurrences than recorded;
  (c) vs the PR base ref, the baseline grows: more entries, more total
      extra copies, a recorded count raised, or the threshold raised
      (the ratchet may only shrink, mirroring quality_gate.py).

Scope decisions: tests are excluded (Rust files named tests.rs and the
part of a file from the first #[cfg(test)] on, *.test.* / *.spec.* /
*.d.ts on the TS side) because production code is the priority and the
existing quality gate uses the same production scope; generated files
(a GENERATED / do-not-edit banner in the first lines, *.generated.*)
are excluded because their source of truth is the generator.

No external clone tool (jscpd, PMD/CPD) is used: every gate script in
scripts/ is stdlib-only Python and CI installs nothing new without
owner approval, so the detector follows the same convention.
"""
import argparse, hashlib, json, pathlib, re, subprocess, sys, tempfile

THRESHOLD = 50  # normalised tokens; see PR body for the justification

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
        text = text.split("#[cfg(test)]", 1)[0]  # production part only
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


def ratchet_errors(base, cur):
    """Baseline may only shrink vs base (mirrors quality_gate.py)."""
    errs = []
    if cur.get("threshold_tokens", THRESHOLD) > base.get("threshold_tokens", THRESHOLD):
        errs.append(f"baseline weakened: threshold_tokens {base.get('threshold_tokens', THRESHOLD)} -> {cur.get('threshold_tokens', THRESHOLD)} (owner approval required)")
    bmap = {e["id"]: e for e in base.get("entries", [])}
    cmap = {e["id"]: e for e in cur.get("entries", [])}
    if len(cmap) > len(bmap):
        errs.append(f"baseline grew: entries {len(bmap)} -> {len(cmap)} (ratchet may only shrink)")
    btot = sum(e["extra_copies"] for e in bmap.values())
    ctot = sum(e["extra_copies"] for e in cmap.values())
    if ctot > btot:
        errs.append(f"baseline grew: total extra_copies {btot} -> {ctot} (ratchet may only shrink)")
    for eid, e in cmap.items():
        if eid in bmap and e["occurrences"] > bmap[eid]["occurrences"]:
            errs.append(f"baseline entry {eid} raised: occurrences {bmap[eid]['occurrences']} -> {e['occurrences']}")
    return errs


def check(baseline, groups):
    """Compare detected groups against the baseline; return errors."""
    errs = []
    bmap = {}
    for e in baseline.get("entries", []):
        if not str(e.get("cleanup_packet", "")).strip():
            errs.append(f"baseline entry {e.get('id', '?')} names no cleanup packet")
        bmap[e["id"]] = e
    seen = set()
    for g in groups:
        seen.add(g["id"])
        e = bmap.get(g["id"])
        if e is None:
            errs.append(f"new duplicate not in baseline: {g['tokens']} tokens x{g['occurrences']} at {', '.join(g['locations'][:4])} (extract the shared code or, for pre-existing debt, add a baseline entry naming its cleanup packet)")
        elif g["occurrences"] > e["occurrences"]:
            errs.append(f"baseline entry {g['id']} grew: {e['occurrences']} -> {g['occurrences']} occurrences at {', '.join(g['locations'][:4])}")
    for eid in bmap:
        if eid not in seen:
            print(f"note: baseline entry {eid} no longer found; remove it (baseline may only shrink)")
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
        clean = {"threshold_tokens": THRESHOLD, "entries": []}
        assert check(clean, groups), "duplicates with an empty baseline must fail"
        frozen = {"threshold_tokens": THRESHOLD, "entries": [
            {**g, "cleanup_packet": "cleanup: self-test dedup"} for g in groups]}
        assert not check(frozen, groups), "frozen baseline must pass"
        grown_entry = dict(frozen["entries"][0])
        shrunk = {"threshold_tokens": THRESHOLD, "entries": [dict(grown_entry, occurrences=grown_entry["occurrences"] - 1)]}
        assert check(shrunk, groups), "occurrences beyond the recorded count must fail"
        assert ratchet_errors(frozen, {"threshold_tokens": THRESHOLD, "entries": frozen["entries"] + [dict(grown_entry, id="deadbeefdeadbeef")]}), "grown baseline must fail the ratchet"
        assert ratchet_errors(frozen, {"threshold_tokens": THRESHOLD + 1, "entries": []}), "raised threshold must fail the ratchet"
        assert not ratchet_errors(frozen, frozen), "equal baseline must pass the ratchet"
        assert not ratchet_errors(frozen, {"threshold_tokens": THRESHOLD, "entries": []}), "shrunk baseline must pass the ratchet"
        (root / "src" / "b.rs").write_text("fn unique_b() -> u32 { 2 }\nfn other() -> u32 { 3 }\n")
        assert not find_clones(root), "clean tree must report no duplicates"
        assert not check(clean, find_clones(root)), "clean tree must pass"
    print("duplication gate self-test OK")
    return 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-ref", default="")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return _self_test()
    if not BASELINE.is_file():
        print("DUPLICATION GATE FAILED:\n - duplication-baseline.json missing (fails closed)")
        return 1
    baseline = json.loads(BASELINE.read_text())
    if baseline.get("threshold_tokens", THRESHOLD) != THRESHOLD:
        print(f"DUPLICATION GATE FAILED:\n - baseline threshold_tokens {baseline.get('threshold_tokens')} != detector threshold {THRESHOLD} (lower the detector threshold or re-baseline with owner approval)")
        return 1
    groups = find_clones(ROOT)
    errors = check(baseline, groups)
    extra = sum(g["extra_copies"] for g in groups)
    print(f"duplicated blocks >= {THRESHOLD} tokens: {len(groups)} groups, {extra} extra copies (baseline entries {len(baseline.get('entries', []))})")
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
