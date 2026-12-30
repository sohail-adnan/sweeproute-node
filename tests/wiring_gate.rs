//! Wiring centralization gate (GATE-1-NODE, sibling to
//! `tests/env_centralization_gate.rs`):
//!
//! 1. Database queries (`sqlx` use outside `sqlx::Error` type
//!    annotations) must live only in `src/db.rs`, `src/db/`, or an
//!    allowlisted home in `config/wiring-allowlist.json`.
//! 2. Inline role/permission checks outside `src/rbac.rs` / `src/rbac/`
//!    (Casbin wiring) must not bypass the enforcer: direct `casbin::` /
//!    `Enforcer::` / `.enforce(` calls, `Role::` variant checks,
//!    `claims.role` equality/match checks, and `==`/`!=` against role
//!    string literals in `src/api/` fail this gate unless allowlisted.
//! 3. `config/wiring-allowlist.json` is the single checked-in allowlist:
//!    every entry must name a real path and a non-empty reason, and
//!    every allowlisted `db_queries` / `rbac_checks` file outside the
//!    primary module must still actively use that capability (no stale
//!    entries).
//!
//! Limits, stated plainly: this is a lexical scan over `src/`
//! (excluding `tests` files and `#[cfg(test)] mod` blocks). It does
//! not catch indirect/aliased role helpers or custom permission
//! strings, nor does it prove that every HTTP route calls
//! `crate::rbac::authorize*` (public routes intentionally do not).
//! Request-payload validation (e.g. `body.role` in `src/api/account.rs`
//! after `authorize_tenant`) is intentionally not flagged.

mod wiring_common;

use std::collections::BTreeSet;

use wiring_common::{
    find_ident_bounded, is_allowlisted, is_ident_char, is_test_file, load_allowlist,
    production_text, production_text_with_strings, read_tree, repo_root,
};

/// Returns the first non-`sqlx::Error` `sqlx` usage in `prod`, if any.
fn find_sqlx_query_or_pool(prod: &str) -> Option<&'static str> {
    let bytes = prod.as_bytes();
    let mut search = 0;
    while let Some(rel) = prod[search..].find("sqlx::") {
        let at = search + rel;
        let left_ok = at == 0 || !is_ident_char(bytes[at - 1]);
        if left_ok {
            let after = &prod[at + "sqlx::".len()..];
            let is_error_type = after
                .strip_prefix("Error")
                .is_some_and(|rest| rest.as_bytes().first().is_none_or(|b| !is_ident_char(*b)));
            if !is_error_type {
                return Some("sqlx:: (non-Error database/query/pool usage)");
            }
        }
        search = at + "sqlx::".len();
    }

    // Also catch `use sqlx;` or `use sqlx as ...`
    if find_ident_bounded(prod, "use sqlx;", true, false).is_some()
        || find_ident_bounded(prod, "use sqlx ", true, false).is_some()
    {
        return Some("use sqlx");
    }

    None
}

/// Returns the first inline RBAC/role bypass pattern in `prod` / `prod_with_strings`, if any.
fn find_inline_rbac_bypass(rel: &str, prod: &str, prod_with_strings: &str) -> Option<&'static str> {
    for (pat, label) in [
        ("casbin::", "direct casbin:: usage outside src/rbac"),
        ("Enforcer::", "direct Enforcer:: usage outside src/rbac"),
        (".enforce(", "direct .enforce() call outside src/rbac"),
        ("Role::Root", "direct Role::Root check outside src/rbac"),
        (
            "Role::OperatorAdmin",
            "direct Role::OperatorAdmin check outside src/rbac",
        ),
        (
            "Role::MerchantAdmin",
            "direct Role::MerchantAdmin check outside src/rbac",
        ),
        (
            "Role::ProjectLead",
            "direct Role::ProjectLead check outside src/rbac",
        ),
        ("Role::Viewer", "direct Role::Viewer check outside src/rbac"),
    ] {
        if find_ident_bounded(prod, pat, !pat.starts_with('.'), true).is_some() {
            return Some(label);
        }
    }

    // Check `claims.role` direct comparisons (allowing `.parse::<Role>()`
    // and JSON serialization `"role": claims.role`).
    let mut search = 0;
    while let Some(rel_at) = prod[search..].find("claims.role") {
        let at = search + rel_at;
        let before = prod[..at].trim_end();
        let after = prod[at + "claims.role".len()..].trim_start();
        if before.ends_with("==")
            || before.ends_with("!=")
            || before.ends_with("matches!(")
            || after.starts_with("==")
            || after.starts_with("!=")
            || after.starts_with(".eq(")
            || after.starts_with(".eq_ignore_ascii_case(")
            || after.starts_with(".as_str() ==")
            || after.starts_with(".as_str() !=")
            || after.starts_with(".as_str().eq(")
        {
            return Some("direct claims.role comparison outside src/rbac");
        }
        search = at + "claims.role".len();
    }

    // In API handlers, also catch `== "role_literal"` / `!= "role_literal"`.
    if rel.starts_with("src/api/") {
        for role in [
            "root",
            "operator_admin",
            "merchant_admin",
            "project_lead",
            "viewer",
            "admin",
        ] {
            let quoted = format!("\"{role}\"");
            let mut q_search = 0;
            while let Some(rel_at) = prod_with_strings[q_search..].find(&quoted) {
                let at = q_search + rel_at;
                let before = prod_with_strings[..at].trim_end();
                let after = prod_with_strings[at + quoted.len()..].trim_start();
                if before.ends_with("==")
                    || before.ends_with("!=")
                    || after.starts_with("==")
                    || after.starts_with("!=")
                {
                    return Some("inline role string comparison in src/api/");
                }
                q_search = at + quoted.len();
            }
        }
    }

    None
}

#[test]
fn allowlist_entries_are_valid_and_exist() {
    let allowlist = load_allowlist();
    assert!(
        !allowlist.env_reads.is_empty(),
        "env_reads allowlist must not be empty"
    );
    assert!(
        !allowlist.db_queries.is_empty(),
        "db_queries allowlist must not be empty"
    );
    assert!(
        !allowlist.rbac_checks.is_empty(),
        "rbac_checks allowlist must not be empty"
    );

    let root = repo_root();
    for entry in allowlist
        .env_reads
        .iter()
        .chain(allowlist.db_queries.iter())
        .chain(allowlist.rbac_checks.iter())
    {
        assert!(
            !entry.path.trim().is_empty(),
            "allowlist entry path must not be empty"
        );
        assert!(
            !entry.reason.trim().is_empty(),
            "allowlist entry {} must include a non-empty reason",
            entry.path
        );
        assert!(
            root.join(&entry.path).exists(),
            "allowlist entry {} does not exist on disk",
            entry.path
        );
    }
}

#[test]
fn db_queries_live_only_in_db_module_or_allowlist() {
    let allowlist = load_allowlist();
    let mut files = Vec::new();
    read_tree(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty(), "gate scanned no sources");

    let mut used_allowlist: BTreeSet<String> = BTreeSet::new();
    let mut violations: Vec<String> = Vec::new();

    for (rel, text) in &files {
        if is_test_file(rel) {
            continue;
        }
        let prod = production_text(text);
        if let Some(kind) = find_sqlx_query_or_pool(&prod) {
            if is_allowlisted(&allowlist.db_queries, rel) {
                for entry in &allowlist.db_queries {
                    if (entry.path.ends_with('/') && rel.starts_with(&entry.path))
                        || rel == &entry.path
                    {
                        used_allowlist.insert(entry.path.clone());
                    }
                }
            } else {
                violations.push(format!(
                    "{rel}: {kind} outside src/db (move queries into src/db/ or allowlist in config/wiring-allowlist.json)"
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "database centralization violations:\n{}",
        violations.join("\n")
    );

    for entry in &allowlist.db_queries {
        assert!(
            used_allowlist.contains(&entry.path),
            "stale db_queries allowlist entry {} (no sqlx usage left; remove it)",
            entry.path
        );
    }
}

#[test]
fn rbac_checks_live_only_in_policy_module_or_allowlist() {
    let allowlist = load_allowlist();
    let mut files = Vec::new();
    read_tree(&repo_root().join("src"), &mut files);
    assert!(!files.is_empty(), "gate scanned no sources");

    let mut violations: Vec<String> = Vec::new();

    for (rel, text) in &files {
        if is_test_file(rel) {
            continue;
        }
        if is_allowlisted(&allowlist.rbac_checks, rel) {
            continue;
        }
        let prod = production_text(text);
        let prod_with_strings = production_text_with_strings(text);
        if let Some(kind) = find_inline_rbac_bypass(rel, &prod, &prod_with_strings) {
            violations.push(format!(
                "{rel}: {kind} (route authorization through crate::rbac::authorize*)"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "RBAC centralization violations:\n{}",
        violations.join("\n")
    );
}
