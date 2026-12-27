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
/// Comments are stripped and all whitespace is removed first, so
/// multi-line attributes, combined lints, trailing comments,
/// crate-level inner attributes, always-on `cfg_attr(all(), ...)`,
/// same-line items, and a legal-looking comment after an
/// unconditional allowance cannot slip through. Each `dead_code`
/// occurrence is legal only when its own attribute segment, from the
/// last `#[` before it, is exactly the feature-gated form
/// `cfg_attr(not(feature="..."),allow(` (possibly with other lints
/// before `dead_code` inside the same `allow(...)`).
fn unconditional_dead_code_allows(text: &str) -> usize {
    let stripped: String = text
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let compact: String = stripped.chars().filter(|c| !c.is_whitespace()).collect();

    let mut count = 0;
    let mut search_from = 0;
    while let Some(found) = compact[search_from..].find("dead_code") {
        let at = search_from + found;
        search_from = at + "dead_code".len();
        // Only lint allowances count, not identifiers or strings that
        // merely mention dead_code outside an allow(...).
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
    count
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
    ] {
        assert_eq!(unconditional_dead_code_allows(bad), 1, "{bad}");
    }
    for good in [
        "#[cfg_attr(not(feature = \"watcher\"), allow(dead_code))]",
        "#[cfg_attr(\n not(feature = \"watcher\"),\n allow(dead_code)\n)]",
        "// #[allow(dead_code)] mentioned in a comment",
        "#[allow(unused)]",
        "pub fn foo() {}",
    ] {
        assert_eq!(unconditional_dead_code_allows(good), 0, "{good}");
    }
}
