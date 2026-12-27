//! Dead-code gate: production code must not hide unused helpers behind
//! an unconditional allowance. Feature-gated allowances
//! (`cfg_attr(not(feature = ...), allow(dead_code))`) stay legal because
//! the item is live in the default build; test-only helpers must be
//! `#[cfg(test)]` so they leave the production binary entirely.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_unconditional_allow_dead_code_in_production_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("crates"), &mut files);
    assert!(!files.is_empty(), "gate scanned no sources");

    let mut offenders = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("read source");
        if unconditional_dead_code_allows(&text) > 0 {
            offenders.push(file.display().to_string());
        }
    }
    assert!(
        offenders.is_empty(),
        "unconditional allow(dead_code) (or unused/warnings group) found; \
         gate the item with #[cfg(test)] or a feature cfg_attr instead: {offenders:?}"
    );
}

/// Count dead-code allowances that are not feature-gated.
///
/// `unused` and `warnings` are lint groups that include `dead_code`,
/// so unconditional allowances of those count too; specific lints such
/// as `unused_variables` or `clippy::unused_self` do not include it and
/// stay legal, so a lint name only counts as a whole list entry.
/// Comments (line, block, and nested block) are stripped and string,
/// raw-string, and char-literal contents are blanked first, and all
/// whitespace is removed, so multi-line attributes, combined lints,
/// trailing comments, crate-level inner attributes, always-on
/// `cfg_attr(all(), ...)`, same-line items, a legal-looking comment
/// after an unconditional allowance, and a `"//"` string, raw string,
/// or `'"'` char before the attribute cannot slip through. Each lint
/// occurrence is legal only when its own attribute segment, from the
/// last `#[` before it, is exactly the feature-gated form
/// `cfg_attr(not(feature="..."),allow(`.
fn unconditional_dead_code_allows(text: &str) -> usize {
    let compact: String = strip_comments_and_strings(text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();

    let mut count = 0;
    for lint in ["dead_code", "unused", "warnings"] {
        let mut search_from = 0;
        while let Some(found) = compact[search_from..].find(lint) {
            let at = search_from + found;
            search_from = at + lint.len();
            // Only whole lint-list entries count: `unused_variables`
            // and `clippy::unused_self` are not the `unused` group.
            let before_ok = at > 0 && matches!(compact.as_bytes()[at - 1], b'(' | b',');
            let after_ok = compact
                .as_bytes()
                .get(at + lint.len())
                .is_some_and(|b| matches!(b, b',' | b')'));
            if !before_ok || !after_ok {
                continue;
            }
            // Only lint allowances count, not identifiers or strings
            // that merely mention the lint outside an allow(...).
            let Some(allow_at) = compact[..at].rfind("allow(") else {
                continue;
            };
            if compact[allow_at..at].contains(')') {
                continue;
            }
            let segment_start = compact[..allow_at].rfind("#[").map_or(0, |i| i + 2);
            let segment = &compact[segment_start..allow_at];
            let legal = segment.starts_with("cfg_attr(not(feature=\"")
                && segment.ends_with("\"),")
                && !segment.contains(")]");
            if !legal {
                count += 1;
            }
        }
    }
    count
}

/// Remove line and (nested) block comments; blank string, raw-string,
/// and char-literal contents so a `"//"`, `"/*"`, raw string, or `'"'`
/// char cannot hide following code, while `feature = "..."` keeps its
/// quoted shape for the segment check.
fn strip_comments_and_strings(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        match (chars[i], chars.get(i + 1)) {
            ('/', Some('/')) => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            ('/', Some('*')) => {
                let mut depth = 1_usize;
                i += 2;
                while i < chars.len() && depth > 0 {
                    if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            ('"', _) => {
                out.push('"');
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                out.push('x');
                if i < chars.len() {
                    out.push('"');
                    i += 1;
                }
            }
            ('\'', _) => {
                if let Some(end) = char_literal_end(&chars, i) {
                    out.push_str("'x'");
                    i = end;
                } else {
                    out.push('\'');
                    i += 1;
                }
            }
            ('r', _) if raw_string_hashes(&chars, i, 1).is_some() => {
                out.push_str("\"x\"");
                i = raw_string_end(&chars, i, 1);
            }
            ('b', Some('r')) if raw_string_hashes(&chars, i, 2).is_some() => {
                out.push_str("\"x\"");
                i = raw_string_end(&chars, i, 2);
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// End index (exclusive) of the char literal starting at `i`, or
/// `None` when the quote starts a lifetime instead.
fn char_literal_end(chars: &[char], i: usize) -> Option<usize> {
    if chars.get(i + 1) == Some(&'\\') {
        let mut j = i + 1;
        while j < chars.len() {
            match chars[j] {
                '\\' => j += 2,
                '\'' => return Some(j + 1),
                '\n' => return None,
                _ => j += 1,
            }
        }
        None
    } else if chars.get(i + 2) == Some(&'\'') && chars.get(i + 1).is_some_and(|c| *c != '\n') {
        Some(i + 3)
    } else {
        None
    }
}

/// Hash count when a raw string starts at `i` after a `prefix`-char
/// `r` or `br` marker, else `None`.
fn raw_string_hashes(chars: &[char], i: usize, prefix: usize) -> Option<usize> {
    if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
        return None;
    }
    let mut hashes = 0;
    while chars.get(i + prefix + hashes) == Some(&'#') {
        hashes += 1;
    }
    if chars.get(i + prefix + hashes) == Some(&'"') {
        Some(hashes)
    } else {
        None
    }
}

/// End index (exclusive) of the raw string starting at `i`.
fn raw_string_end(chars: &[char], i: usize, prefix: usize) -> usize {
    let Some(hashes) = raw_string_hashes(chars, i, prefix) else {
        return i + prefix;
    };
    let mut k = i + prefix + hashes + 1;
    while k < chars.len() {
        if chars[k] == '"' && (0..hashes).all(|h| chars.get(k + 1 + h) == Some(&'#')) {
            return k + 1 + hashes;
        }
        k += 1;
    }
    chars.len()
}

#[test]
fn gate_catches_unconditional_forms() {
    for bad in [
        "#[allow(dead_code)]",
        "    #[allow(dead_code, unused)]",
        "#[allow(dead_code)] // comment",
        "#![allow(dead_code)]",
        "#[cfg_attr(all(), allow(dead_code))]",
        "#[allow(dead_code)] pub fn foo() {}",
        "#[allow(\n dead_code\n)]",
        "#[allow( dead_code )]",
        "#[allow(dead_code)] // cfg_attr(not(feature = \"x\"), allow(dead_code))",
        "#[cfg_attr(not(feature = \"x\"), allow(dead_code))] #[allow(dead_code)]",
        "#[cfg_attr(any(not(feature = \"x\"), all()), allow(dead_code))]",
        "#[allow(unused)]",
        "#[allow(warnings)]",
        "#[allow/**/(dead_code)]",
        "let s = \"//\"; #[allow(dead_code)]",
        "let c = '\"'; #[allow(dead_code)]",
        "let s = r#\"//\"#; #[allow(dead_code)]",
    ] {
        assert!(unconditional_dead_code_allows(bad) >= 1, "{bad}");
    }
    for good in [
        "#[cfg_attr(not(feature = \"watcher\"), allow(dead_code))]",
        "#[cfg_attr(\n not(feature = \"watcher\"),\n allow(dead_code)\n)]",
        "// #[allow(dead_code)] mentioned in a comment",
        "#[allow(unused_variables)]",
        "#[allow(unused_imports)]",
        "#[allow(clippy::unused_self)]",
        "/* /* */ #[allow(dead_code)] */",
        "let s = r#\"#[allow(dead_code)]\"#;",
        "let c = '\"'; pub fn foo() {}",
        "let c = '\\''; pub fn foo() {}",
        "fn foo<'a>(x: &'a str) {}",
        "pub fn foo() {}",
    ] {
        assert_eq!(unconditional_dead_code_allows(good), 0, "{good}");
    }
}
