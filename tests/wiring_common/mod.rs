//! Shared helpers for the wiring centralization gates
//! (`tests/env_centralization_gate.rs` and `tests/wiring_gate.rs`).

#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct AllowlistEntry {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
pub struct WiringAllowlist {
    pub env_reads: Vec<AllowlistEntry>,
    pub db_queries: Vec<AllowlistEntry>,
    pub rbac_checks: Vec<AllowlistEntry>,
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn load_allowlist() -> WiringAllowlist {
    let raw = fs::read_to_string(repo_root().join("config/wiring-allowlist.json"))
        .expect("read config/wiring-allowlist.json");
    serde_json::from_str(&raw).expect("parse config/wiring-allowlist.json")
}

pub fn is_allowlisted(entries: &[AllowlistEntry], rel: &str) -> bool {
    entries.iter().any(|entry| {
        if entry.path.ends_with('/') {
            rel.starts_with(&entry.path)
        } else {
            rel == entry.path
        }
    })
}

pub fn read_tree(dir: &Path, out: &mut Vec<(String, String)>) {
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

pub fn is_test_file(rel: &str) -> bool {
    rel.split('/')
        .any(|part| part == "tests" || part == "rbac_tests")
        || rel.ends_with("tests.rs")
        || rel.ends_with("_tests.rs")
}

/// Push the blanked form of one char: a space run of the same
/// byte length, keeping a newline readable. Byte length is
/// preserved throughout the blanking, so offsets in the blanked
/// text are offsets in the original.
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

fn blank_span(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        blank_char(&mut out, c);
    }
    out
}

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

/// Blank comments (and optionally string/char literal contents)
/// while preserving byte offsets.
fn blank_lexical(text: &str, blank_strings: bool) -> String {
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
                        if blank_strings {
                            blank_char(&mut out, chars[i]);
                        } else {
                            out.push(chars[i]);
                        }
                        i += 1;
                    }
                    if i < chars.len() {
                        if blank_strings {
                            blank_char(&mut out, chars[i]);
                        } else {
                            out.push(chars[i]);
                        }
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
                    if blank_strings {
                        blank_char(&mut out, *c);
                    } else {
                        out.push(*c);
                    }
                }
                i = end;
            }
            ('\'', _) => {
                if let Some(end) = char_literal_end(&chars, i) {
                    for c in &chars[i..end] {
                        if blank_strings {
                            blank_char(&mut out, *c);
                        } else {
                            out.push(*c);
                        }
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

fn blank_cfg_test_mods(mut cleaned: String) -> String {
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

/// Production view of a source file: comments and literals
/// blanked, and every `#[cfg(test)] mod ... { ... }` block
/// blanked with them.
pub fn production_text(text: &str) -> String {
    blank_cfg_test_mods(blank_lexical(text, true))
}

/// Production view with string literals preserved (comments and
/// `#[cfg(test)] mod ... { ... }` blocks blanked).
pub fn production_text_with_strings(text: &str) -> String {
    blank_cfg_test_mods(blank_lexical(text, false))
}

pub fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Find `needle` in `haystack` with identifier boundary on the left
/// (and optionally on the right).
pub fn find_ident_bounded(
    haystack: &str,
    needle: &str,
    bound_left: bool,
    bound_right: bool,
) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let mut search = 0;
    while let Some(rel) = haystack[search..].find(needle) {
        let at = search + rel;
        let end = at + needle.len();
        let left_ok = !bound_left || at == 0 || !is_ident_char(bytes[at - 1]);
        let right_ok = !bound_right || end >= bytes.len() || !is_ident_char(bytes[end]);
        if left_ok && right_ok {
            return Some(at);
        }
        search = at + 1;
    }
    None
}
