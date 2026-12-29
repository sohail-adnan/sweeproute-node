//! Environment centralization gate: application settings are
//! declared once in `src/config.rs` (typed Figment fields) and
//! consumed through `config::settings()`. A direct environment
//! read anywhere else in production `src/` fails this test, so a
//! new variable can only land as a central declaration.
//!
//! The named exceptions are bootstrap reads — values a component
//! needs before, or instead of, the snapshot it cannot itself
//! supply: the secret provider's selection, master-key import and
//! by-name secret resolver in `src/secrets.rs`, and the OpenBao
//! provider's own token import in `src/openbao.rs`. Each entry
//! names the file, the function and the exact variable names (or
//! the dynamic-name machinery) allowed there; anything else, and
//! any stale entry, fails. Test code keeps its own reads: files
//! under a `tests` path and everything from a `#[cfg(test)]`
//! marker onward are out of scope.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_tree(dir: &Path, out: &mut Vec<(String, String)>) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).expect("read source dir") {
            let entry = entry.expect("dir entry");
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e == "rs") {
                let rel = p
                    .strip_prefix(repo_root())
                    .expect("under root")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, fs::read_to_string(&p).expect("read source")));
            }
        }
    }
}

fn is_test_file(rel: &str) -> bool {
    rel.split('/')
        .any(|part| part == "tests" || part == "rbac_tests")
        || rel.ends_with("tests.rs")
        || rel.ends_with("_tests.rs")
}

/// Push the blanked form of one char: a space run of the same
/// byte length, keeping a newline readable. Byte length is
/// preserved throughout the blanking, so offsets in the blanked
/// text are offsets in the original (the scan runs on the blanked
/// text; literal extraction reads the original at the same
/// offsets).
fn blank_char(out: &mut String, c: char) {
    if c == '\n' {
        out.push('\n');
        for _ in 1..c.len_utf8() {
            out.push(' ');
        }
    } else {
        for _ in 0..c.len_utf8() {
            out.push(' ');
        }
    }
}

/// Blank comments and string/char literal contents so mentions
/// inside them never look like code.
fn blank_comments_and_strings(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        match (chars[i], chars.get(i + 1)) {
            ('/', Some('/')) => {
                while i < chars.len() && chars[i] != '\n' {
                    blank_char(&mut out, chars[i]);
                    i += 1;
                }
            }
            ('/', Some('*')) => {
                let mut depth = 1_usize;
                blank_char(&mut out, '/');
                blank_char(&mut out, '*');
                i += 2;
                while i < chars.len() && depth > 0 {
                    if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                        depth += 1;
                        blank_char(&mut out, '/');
                        blank_char(&mut out, '*');
                        i += 2;
                    } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        blank_char(&mut out, '*');
                        blank_char(&mut out, '/');
                        i += 2;
                    } else {
                        blank_char(&mut out, chars[i]);
                        i += 1;
                    }
                }
            }
            ('"', _) => {
                out.push('"');
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        blank_char(&mut out, chars[i]);
                        i += 1;
                    }
                    if i < chars.len() {
                        blank_char(&mut out, chars[i]);
                        i += 1;
                    }
                }
                if i < chars.len() {
                    out.push('"');
                    i += 1;
                }
            }
            ('r', _) if raw_string_hashes(&chars, i).is_some() => {
                let end = raw_string_end(&chars, i);
                for c in &chars[i..end] {
                    blank_char(&mut out, *c);
                }
                i = end;
            }
            ('\'', _) => {
                if let Some(end) = char_literal_end(&chars, i) {
                    for c in &chars[i..end] {
                        blank_char(&mut out, *c);
                    }
                    i = end;
                } else {
                    out.push('\'');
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

/// Hash count when a raw string starts at `i`, else `None`.
fn raw_string_hashes(chars: &[char], i: usize) -> Option<usize> {
    if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
        return None;
    }
    let mut hashes = 0;
    while chars.get(i + 1 + hashes) == Some(&'#') {
        hashes += 1;
    }
    if chars.get(i + 1 + hashes) == Some(&'"') {
        Some(hashes)
    } else {
        None
    }
}

/// End index (exclusive) of the raw string starting at `i`.
fn raw_string_end(chars: &[char], i: usize) -> usize {
    let Some(hashes) = raw_string_hashes(chars, i) else {
        return i + 1;
    };
    let mut k = i + 1 + hashes + 1;
    while k < chars.len() {
        if chars[k] == '"' && (0..hashes).all(|h| chars.get(k + 1 + h) == Some(&'#')) {
            return k + 1 + hashes;
        }
        k += 1;
    }
    chars.len()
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

/// Blank one span of text, byte-length preserving.
fn blank_span(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        blank_char(&mut out, c);
    }
    out
}

/// Production view of a source file: comments and literals
/// blanked, and every `#[cfg(test)] mod ... { ... }` block
/// blanked with them (test modules are out of scope; a lone
/// test-only helper item stays visible, as it should).
fn production_text(text: &str) -> String {
    let mut cleaned = blank_comments_and_strings(text);
    let mut search = 0;
    while let Some(rel) = cleaned[search..].find("#[cfg(test)]") {
        let attr_at = search + rel;
        let after = attr_at + "#[cfg(test)]".len();
        let rest = cleaned[after..].trim_start();
        if !rest.starts_with("mod ") && !rest.starts_with("mod\t") {
            search = after;
            continue;
        }
        let prefix = cleaned[after..].len() - rest.len();
        let Some(open_rel) = rest.find('{') else {
            break;
        };
        let open = after + prefix + open_rel;
        let mut depth = 0_usize;
        let mut end = cleaned.len();
        for (off, c) in cleaned[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + off + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        let blanked = blank_span(&cleaned[attr_at..end]);
        cleaned.replace_range(attr_at..end, &blanked);
        search = end;
    }
    cleaned
}

/// One bootstrap exception: reads inside `fn_name` in `file` may
/// use only `literals` as variable names; `dynamic` additionally
/// allows a computed name (a parameter or a `format!` template),
/// which is the secret resolver's by-name machinery.
struct Bootstrap {
    file: &'static str,
    fn_name: &'static str,
    literals: &'static [&'static str],
    dynamic: bool,
}

const BOOTSTRAP: &[Bootstrap] = &[
    // Provider selection: the provider resolves the snapshot's
    // secret references, so it cannot be chosen by the snapshot.
    Bootstrap {
        file: "src/secrets.rs",
        fn_name: "provider_from_env",
        literals: &["SECRET_PROVIDER"],
        dynamic: false,
    },
    // Provider construction re-validates the selection and probes
    // for a rotation-window master key by name.
    Bootstrap {
        file: "src/secrets.rs",
        fn_name: "from_env",
        literals: &["SECRET_PROVIDER"],
        dynamic: true,
    },
    // Master-key import: the provider's own key, read from the
    // file/value variable pair it is handed.
    Bootstrap {
        file: "src/secrets.rs",
        fn_name: "master_from_named_env",
        literals: &[
            "SECRET_MASTER_KEY_FILE",
            "SECRET_MASTER_KEY",
            "SECRET_MASTER_KEY_OLD_FILE",
            "SECRET_MASTER_KEY_OLD",
        ],
        dynamic: true,
    },
    // The by-name secret resolver itself: values are resolved per
    // caller-named variable and never stored in typed config.
    Bootstrap {
        file: "src/secrets.rs",
        fn_name: "env_secret",
        literals: &[],
        dynamic: true,
    },
    Bootstrap {
        file: "src/secrets.rs",
        fn_name: "env_secret_or_plain",
        literals: &[],
        dynamic: true,
    },
    // The OpenBao provider's own token: a provider cannot fetch
    // its credential through itself.
    Bootstrap {
        file: "src/openbao.rs",
        fn_name: "from_env",
        literals: &["OPENBAO_TOKEN", "BAO_TOKEN", "VAULT_TOKEN"],
        dynamic: false,
    },
];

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
    let mut files = Vec::new();
    read_tree(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty(), "gate scanned no sources");

    let mut used: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut violations: Vec<String> = Vec::new();

    for (rel, text) in &files {
        if is_test_file(rel) {
            continue;
        }
        let prod = production_text(text);
        // The central module is the one allowed reader.
        if rel == "src/config.rs" {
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
