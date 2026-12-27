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
            if line.trim() == "#[allow(dead_code)]" {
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
