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
        "unconditional allow(dead_code) found; gate the item with \
         #[cfg(test)] or a feature cfg_attr instead: {offenders:?}"
    );
}

/// Count dead-code allowances that are not feature-gated.
///
/// `unused` and `warnings` are lint groups that include `dead_code`,
/// so unconditional allowances of those count too. Comments (line and
/// block) are stripped and string contents are blanked first, and all
/// whitespace is removed, so multi-line attributes, combined lints,
/// trailing comments, crate-level inner attributes, always-on
/// `cfg_attr(all(), ...)`, same-line items, a legal-looking comment
/// after an unconditional allowance, and a `"//"` string before the
/// attribute cannot slip through. Each lint occurrence is legal only
/// when its own attribute segment, from the last `#[` before it, is
/// exactly the feature-gated form `cfg_attr(not(feature="..."),allow(`.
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

/// Remove line and block comments; blank string contents to `x` so a
/// `"//"` or `"/*"` inside a string cannot hide following code, while
/// `feature = "..."` keeps its quoted shape for the segment check.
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
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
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
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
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
    ] {
        assert!(unconditional_dead_code_allows(bad) >= 1, "{bad}");
    }
    for good in [
        "#[cfg_attr(not(feature = \"watcher\"), allow(dead_code))]",
        "#[cfg_attr(\n not(feature = \"watcher\"),\n allow(dead_code)\n)]",
        "// #[allow(dead_code)] mentioned in a comment",
        "pub fn foo() {}",
    ] {
        assert_eq!(unconditional_dead_code_allows(good), 0, "{good}");
    }
}
