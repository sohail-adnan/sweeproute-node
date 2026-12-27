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
        for (index, line) in text.lines().enumerate() {
            if is_unconditional_dead_code_allow(line) {
                offenders.push(format!("{}:{}", file.display(), index + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "unconditional #[allow(dead_code)] found; gate the item with \
         #[cfg(test)] or a feature cfg_attr instead: {offenders:?}"
    );
}

/// True for any allowance of dead code that is not feature-gated.
/// Catches combined lints, trailing comments, crate-level inner
/// attributes, always-on `cfg_attr(all(), ...)`, and same-line items.
/// The one legal form is `cfg_attr(not(feature = ...), allow(...))`,
/// where the item is live in the default build.
fn is_unconditional_dead_code_allow(line: &str) -> bool {
    let line = line.trim();
    if line.starts_with("//") || !line.contains("allow(") || !line.contains("dead_code") {
        return false;
    }
    !(line.contains("cfg_attr(not(feature") || line.contains("cfg_attr(not (feature"))
}

#[test]
fn gate_predicate_catches_unconditional_forms() {
    for bad in [
        "#[allow(dead_code)]",
        "    #[allow(dead_code, unused)]",
        "#[allow(dead_code)] // comment",
        "#![allow(dead_code)]",
        "#[cfg_attr(all(), allow(dead_code))]",
        "#[allow(dead_code)] pub fn foo() {}",
    ] {
        assert!(is_unconditional_dead_code_allow(bad), "{bad}");
    }
    for good in [
        "#[cfg_attr(not(feature = \"watcher\"), allow(dead_code))]",
        "// #[allow(dead_code)] mentioned in a comment",
        "#[allow(unused)]",
        "pub fn foo() {}",
    ] {
        assert!(!is_unconditional_dead_code_allow(good), "{good}");
    }
}
