#!/usr/bin/env python3
"""Shared source-text helper for the node's Python gates.

`production_text` returns a Rust file's production code with every
`#[cfg(test)]` item (and the test-only variants `#[cfg(all(test, ...))]`
/ `#[cfg(any(test, ...))]`) blanked out, wherever the item sits in the
file. This replaces the old "cut the file at its first #[cfg(test)]"
rule, which hid all production code placed after an early test item
(the Gate 6 blind spot fixed by packet N-D5): spans are found by
balanced-brace matching over a masked copy of the source (comments
and literal contents blanked, length and newlines preserved), so a
test module in the middle of a file no longer hides the production
items that follow it, and braces inside strings or comments cannot
unbalance the matching. Blanking replaces removed characters with
spaces (newlines kept), so line numbers never shift.

Stdlib only. Used by check_duplication_gate.py,
check_core_duplication.py and check_dead_code_gate.py; the gates run
as `python3 scripts/<gate>.py`, which puts this directory on
sys.path.
"""
import re

_CFG_START = re.compile(r"#\[\s*cfg\s*\(")
_WORD = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_CHAR_LITERAL = re.compile(r"'(?:\\.|[^\\'])'")


def _blank(text, start, end, out):
    for i in range(start, end):
        if text[i] != "\n":
            out[i] = " "


def mask_noncode(text):
    """Return `text` with comment and literal contents replaced by
    spaces (same length, newlines preserved). Delimiters are kept so
    offsets still line up with the original."""
    out = list(text)
    i, n = 0, len(text)
    while i < n:
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            _blank(text, i + 2, j, out)
            i = j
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
                    j += 1
            _blank(text, i + 2, max(i + 2, j - 2), out)
            i = j
            continue
        # Raw strings: r"..." / r#"..."# / br#"..."# (prefix included).
        m = re.match(r"(?:br?|r)(#+)?\"", text[i:])
        if m and (m.group(0).startswith("r") or m.group(0).startswith("br")):
            hashes = m.group(1) or ""
            start_body = i + m.end()
            close = '"' + hashes
            end = text.find(close, start_body)
            end = n if end < 0 else end + len(close)
            _blank(text, start_body, max(start_body, end - len(close)), out)
            i = end
            continue
        if text[i] == '"' or (text[i] == "b" and text[i + 1:i + 2] == '"'):
            start = i + 2 if text[i] == "b" else i + 1
            j = start
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == '"':
                    j += 1
                    break
                j += 1
            _blank(text, start, max(start, j - 1), out)
            i = j
            continue
        if text[i] == "'":
            m = _CHAR_LITERAL.match(text, i)
            if m:  # char / byte-char literal; otherwise a lifetime
                _blank(text, i + 1, m.end() - 1, out)
                i = m.end()
                continue
            i += 1
            continue
        if text[i] == "b" and text[i + 1:i + 2] == "'":
            m = _CHAR_LITERAL.match(text, i + 1)
            if m:
                _blank(text, i + 2, m.end() - 1, out)
                i = m.end()
                continue
            i += 1
            continue
        i += 1
    return "".join(out)


def _matching(text, open_idx, open_ch, close_ch):
    """Index just past the bracket balancing the one at open_idx."""
    depth, i, n = 0, open_idx, len(text)
    while i < n:
        if text[i] == open_ch:
            depth += 1
        elif text[i] == close_ch:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return n


def _is_test_cfg(inner):
    """True when a cfg(...) body is test-only: `test`, or an
    all(...)/any(...) whose first argument is `test`."""
    inner = inner.strip()
    if re.fullmatch(r"test", inner):
        return True
    m = re.match(r"(?:all|any)\s*\(\s*test\b", inner)
    return bool(m)


def _item_end(masked, pos):
    """End index of the item whose header starts at `pos` in masked
    text (just after its cfg attribute and any following attributes
    or qualifiers)."""
    n = len(masked)
    i = pos
    # Skip further attributes and item qualifiers.
    while True:
        while i < n and masked[i] in " \t\r\n":
            i += 1
        if masked.startswith("#[", i):
            i = _matching(masked, i + 1, "[", "]")
            continue
        m = _WORD.match(masked, i)
        if m and m.group(0) in (
            "pub", "async", "unsafe", "default", "const", "extern",
            "final", "abstract",
        ):
            i = m.end()
            if masked[i:i + 1] == "(":  # pub(crate), extern "C" handled below
                i = _matching(masked, i, "(", ")")
            if m.group(0) == "extern":
                while i < n and masked[i] in " \t":
                    i += 1
                if masked[i:i + 1] == '"':
                    j = masked.find('"', i + 1)
                    i = n if j < 0 else j + 1
            continue
        break
    item_start = i
    m = _WORD.match(masked, i)
    first_word = m.group(0) if m else ""
    # Scan the header for its terminator at bracket depth zero.
    depth_paren = depth_brack = 0
    j = item_start
    while j < n:
        c = masked[j]
        if c == "(":
            depth_paren += 1
        elif c == ")":
            depth_paren -= 1
        elif c == "[":
            depth_brack += 1
        elif c == "]":
            depth_brack -= 1
        elif depth_paren == 0 and depth_brack == 0:
            if c == "{":
                if first_word == "use":  # use-tree braces; item ends at ';'
                    j += 1
                    continue
                return _matching(masked, j, "{", "}")
            if c == ";":
                return j + 1
            if c == ",":
                return j + 1
        j += 1
    return n


def production_text(text):
    """`text` with every test-only cfg item blanked out (spaces,
    newlines preserved). Production code before, between and after
    test items stays in view."""
    masked = mask_noncode(text)
    spans = []
    for m in _CFG_START.finditer(masked):
        open_paren = masked.index("(", m.start())
        close_paren = _matching(masked, open_paren, "(", ")")
        inner = masked[open_paren + 1:close_paren - 1]
        if not _is_test_cfg(inner):
            continue
        attr_end = close_paren
        if masked[attr_end:attr_end + 1] == "]":
            attr_end += 1
        spans.append((m.start(), _item_end(masked, attr_end)))
    if not spans:
        return text
    out = list(text)
    for start, end in spans:
        _blank(text, start, end, out)
    return "".join(out)


def _self_test():
    src = (
        "pub fn before() -> i32 { 1 }\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    #[test]\n"
        "    fn it_works() { assert_eq!(2 + 2, 4); } // } brace in comment\n"
        "}\n"
        "pub fn after() -> i32 { let s = \"#[cfg(test)]\"; 2 }\n"
        "#[cfg(test)]\n"
        "fn helper() -> i32 { 3 }\n"
        "pub fn last() -> i32 { 4 }\n"
        "#[cfg(all(test, feature = \"x\"))]\n"
        "mod gated;\n"
        "pub fn tail() -> i32 { 5 }\n"
    )
    prod = production_text(src)
    assert "before" in prod and "after" in prod and "last" in prod and "tail" in prod, prod
    assert "it_works" not in prod and "helper" not in prod and "gated" not in prod, prod
    assert prod.count("\n") == src.count("\n"), "line numbers must not shift"
    # A cfg(not(test)) item is production and stays.
    src2 = "#[cfg(not(test))]\npub fn kept() -> i32 { 6 }\n"
    assert "kept" in production_text(src2)
    print("gate_text self-test OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(_self_test())
