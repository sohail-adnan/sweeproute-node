//! Environment centralization gate: application settings are
//! declared once in `src/config.rs` (typed Figment fields) and
//! consumed through `config::settings()`. A direct environment
//! read anywhere else in production `src/` fails this test, so a
//! new variable can only land as a central declaration.
//!
//! Allowed locations are named in `config/wiring-allowlist.json`
//! (`env_reads`). Named bootstrap exceptions (if any) list the file,
//! function and exact variable names allowed there; anything else,
//! and any stale entry, fails. Test code keeps its own reads: files
//! under a `tests` path and everything from a `#[cfg(test)]`
//! marker onward are out of scope.

mod wiring_common;

use std::{collections::BTreeSet, fs};

use wiring_common::{
    is_allowlisted, is_test_file, load_allowlist, production_text, read_tree, repo_root,
};

/// One bootstrap exception: reads inside `fn_name` in `file` may
/// use only `literals` as variable names; `dynamic` additionally
/// allows a computed name (a parameter or a `format!` template).
struct Bootstrap {
    file: &'static str,
    fn_name: &'static str,
    literals: &'static [&'static str],
    dynamic: bool,
}

const BOOTSTRAP: &[Bootstrap] = &[];

/// Name of the function enclosing byte offset `at`: the last
/// `fn <name>` before it.
fn enclosing_fn(text: &str, at: usize) -> Option<String> {
    let mut found = None;
    let mut search = 0;
    while let Some(rel) = text[search..at].find("fn ") {
        let start = search + rel + 3;
        let name: String = text[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            found = Some(name);
        }
        search = start;
    }
    found
}

/// The variable name a read uses, when it is a plain literal;
/// `None` for a computed (dynamic) name.
fn literal_arg(text: &str, at: usize) -> Option<String> {
    let rest = &text[at..];
    let rest = rest.strip_prefix("env::var_os").unwrap_or(rest);
    let rest = rest.strip_prefix("env::var")?;
    let rest = rest.trim_start().strip_prefix('(')?.trim_start();
    let rest = rest.strip_prefix('&').unwrap_or(rest).trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut name = String::new();
    let mut chars = rest[1..].chars();
    loop {
        match chars.next() {
            Some('\\') => {
                chars.next();
            }
            Some('"') | None => break,
            Some(c) => name.push(c),
        }
    }
    Some(name)
}

#[test]
fn env_reads_live_only_in_central_config_or_named_bootstrap() {
    let allowlist = load_allowlist();
    let mut files = Vec::new();
    read_tree(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty(), "gate scanned no sources");

    let mut used: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut used_allowlist: BTreeSet<String> = BTreeSet::new();
    let mut violations: Vec<String> = Vec::new();

    for (rel, text) in &files {
        if is_test_file(rel) {
            continue;
        }
        let prod = production_text(text);
        if is_allowlisted(&allowlist.env_reads, rel) {
            if prod.contains("env::var") {
                for entry in &allowlist.env_reads {
                    if (entry.path.ends_with('/') && rel.starts_with(&entry.path))
                        || rel == &entry.path
                    {
                        used_allowlist.insert(entry.path.clone());
                    }
                }
            }
            continue;
        }
        // The legacy dynamic-key helpers are gone; a call outside
        // the central module would bypass typed fields entirely.
        for helper in ["env_non_empty(", "env_number_or(", "env_bool_true("] {
            if prod.contains(helper) {
                violations.push(format!("{rel}: legacy environment helper {helper} used"));
            }
        }
        let mut search = 0;
        while let Some(rel_at) = prod[search..].find("env::var") {
            let at = search + rel_at;
            search = at + "env::var".len();
            let fn_name = enclosing_fn(&prod, at).unwrap_or_default();
            // Blanking preserves byte offsets, so the literal is
            // read from the original text at the same position.
            let literal = literal_arg(text, at);
            let entry = BOOTSTRAP
                .iter()
                .find(|b| b.file == rel && b.fn_name == fn_name);
            match entry {
                Some(entry) => {
                    used.insert((entry.file, entry.fn_name));
                    match &literal {
                        Some(name) if !entry.literals.contains(&name.as_str()) => {
                            violations.push(format!(
                                "{rel}: bootstrap read of {name} is not named for {fn_name}"
                            ));
                        }
                        None if !entry.dynamic => {
                            violations.push(format!(
                                "{rel}: dynamic environment read in {fn_name} is not named bootstrap"
                            ));
                        }
                        _ => {}
                    }
                }
                None => {
                    violations.push(format!(
                        "{rel}: direct environment read in {fn_name} (declare the setting in src/config.rs instead)"
                    ));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "environment centralization violations:\n{}",
        violations.join("\n")
    );
    for entry in &allowlist.env_reads {
        assert!(
            used_allowlist.contains(&entry.path),
            "stale env_reads allowlist entry {} (no env::var reads left; remove it)",
            entry.path
        );
    }
    // No stale exceptions: every named bootstrap read must exist.
    for entry in BOOTSTRAP {
        assert!(
            used.contains(&(entry.file, entry.fn_name)),
            "stale bootstrap entry {}::{} (no reads left; remove it)",
            entry.file,
            entry.fn_name
        );
    }
}

#[test]
fn central_config_exposes_the_snapshot_every_consumer_uses() {
    let config = fs::read_to_string(repo_root().join("src/config.rs")).expect("config.rs");
    for needle in [
        "pub fn settings()",
        "pub fn init(",
        "pub fn legacy_setup_token()",
        "RELAYER_MIN_GAS_WEI",
        "PLATFORM_COLLECTOR_8453",
        "WATCHER_START_BLOCK_8453",
    ] {
        assert!(config.contains(needle), "src/config.rs missing {needle}");
    }
}
