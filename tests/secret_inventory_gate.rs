//! Secret inventory gate (Lane E): every secret-bearing surface in the
//! node must be named here with its handling class, or this test fails.
//! Adding a new secret env var / column without inventorying it (and
//! putting it behind a `secret://` reference) breaks the build.

use std::{collections::BTreeSet, fs, path::PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_tree(dir: &str, ext: &str, out: &mut Vec<(String, String)>) {
    let root = repo_root().join(dir);
    let mut stack = vec![root];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).expect("read source dir") {
            let entry = entry.expect("dir entry");
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e == ext) {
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

/// Env vars that carry (or may embed) a secret value, and how each is
/// handled. `ref` = value may be a `secret://file/<name>` reference (or
/// the `<VAR>_REF` form) resolved through the encrypted provider;
/// `bootstrap` = import-once value the provider itself needs;
/// `hash`/`public` = not a secret value.
const INVENTORY: &[(&str, &str)] = &[
    ("DATABASE_URL", "ref"),       // embeds DB password
    ("SESSION_SECRET", "ref"),     // session signing key
    ("SETUP_TOKEN", "ref"),        // one-time, burned after setup
    ("RELAYER_AUTH_TOKEN", "ref"), // bearer for external relayer
    ("BASE_RPC_URL", "ref"),       // RPC URLs may embed API keys
    ("BASE_SEPOLIA_RPC_URL", "ref"),
    ("BSC_RPC_URL", "ref"),
    ("BSC_TESTNET_RPC_URL", "ref"),
    ("SECRET_MASTER_KEY", "bootstrap"),      // provider master key
    ("SECRET_MASTER_KEY_FILE", "bootstrap"), // 0600 file holding it
    ("SECRET_MASTER_KEY_OLD", "bootstrap"),  // rotation window only
    ("SECRET_MASTER_KEY_OLD_FILE", "bootstrap"),
    ("OPERATOR_KEY_SECRET_REF", "ref"), // cloud config-read key, reference only
    ("CLOUD_CONFIG_PUBLIC_KEY_HEX", "public"),
];

const NOT_ENV: &[&str] = &[
    "CLOUD_CONFIG_KEY_ID", // identifier of the public key, not a value
    "SECRET_DIR",          // directory path, holds no value itself
    "OPERATOR_KEY_ID",     // key identifier, not the key value
    "SECRET_PATH_MARKER",  // path marker constant, not configuration
];

fn looks_secret_bearing(name: &str) -> bool {
    [
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "DATABASE_URL",
        "RPC_URL",
        "_KEY",
    ]
    .iter()
    .any(|needle| name.contains(needle))
        && !name.ends_with("_REF")
}

#[test]
fn secret_inventory_every_secret_env_is_classified() {
    let mut files = Vec::new();
    read_tree("src", "rs", &mut files);
    // Only quoted literals count: env var names are read as strings,
    // while Rust constants (ACCESS_TOKEN_TTL_SECS and friends) are not
    // configuration and must not need inventory entries.
    let mut found = BTreeSet::new();
    for (_, text) in &files {
        for literal in text.split('"').skip(1).step_by(2) {
            if literal.len() >= 4
                && literal
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                && looks_secret_bearing(literal)
                && !NOT_ENV.contains(&literal)
            {
                found.insert(literal.to_string());
            }
        }
    }
    let known: BTreeSet<&str> = INVENTORY.iter().map(|(name, _)| *name).collect();
    // Test-only names are not runtime configuration.
    let unclassified: Vec<&String> = found
        .iter()
        .filter(|name| !known.contains(name.as_str()) && !name.contains("TEST"))
        .collect();
    assert!(
        unclassified.is_empty(),
        "secret-bearing env vars missing from inventory (put behind secret:// reference first): {unclassified:?}"
    );
    // Every inventoried ref-class var must have a reference path in code:
    // either the generic resolver or an explicit `<VAR>_REF` lookup.
    let all_src: String = files.iter().map(|(_, t)| t.as_str()).collect();
    for (name, class) in INVENTORY {
        if *class == "ref" {
            assert!(
                all_src.contains(&format!("{name}_REF"))
                    || all_src.contains("resolve_config_secret"),
                "{name} has no secret:// reference path"
            );
        }
    }
}

#[test]
fn secret_inventory_no_legacy_value_columns_in_code() {
    let mut files = Vec::new();
    read_tree("src", "rs", &mut files);
    // Smoke probes query the live schema too: a dropped column
    // reference there breaks CI exactly like live code.
    read_tree("scripts", "py", &mut files);
    for (path, text) in &files {
        if path.starts_with("scripts") {
            // The absence check names the columns to prove they are
            // gone; any other mention is a live query against them.
            let stripped = text
                .replace("column_name = 'totp_secret_hex'", "")
                .replace("column_name = 'webhook_secret'", "")
                .replace("column_name='totp_secret_hex'", "")
                .replace("column_name='webhook_secret'", "");
            assert!(
                !stripped.contains("totp_secret_hex") && !stripped.contains("webhook_secret IS"),
                "{path} still queries a legacy secret-value column"
            );
            continue;
        }
        // The drop migration is the only place the names may remain,
        // plus historical migrations. Live code must not touch them.
        assert!(
            !text.contains("totp_secret_hex"),
            "{path} still touches legacy totp_secret_hex value column"
        );
        // SQL context only: a local variable named webhook_secret is
        // fine, a column reference in a query is not.
        if path.starts_with("src/db") || path.contains("tests") {
            assert!(
                !text.contains("webhook_secret FROM")
                    && !text.contains("webhook_secret = '")
                    && !text.contains("webhook_secret, api_key_hash"),
                "{path} still touches legacy webhook_secret value column"
            );
        }
    }
    let drop =
        fs::read_to_string(repo_root().join("migrations/0010_drop_legacy_secret_columns.sql"))
            .expect("0010 drop migration exists");
    assert!(
        drop.contains("DROP COLUMN"),
        "0010 must drop legacy columns"
    );
    assert!(
        drop.contains("RAISE EXCEPTION"),
        "0010 must fail closed if unmigrated legacy values remain"
    );
}

#[test]
fn secret_inventory_provider_is_encrypted_with_rotation() {
    let secrets = fs::read_to_string(repo_root().join("src/secrets.rs")).expect("secrets.rs");
    for needle in [
        "trait SecretProvider",
        "EncryptedFileSecretProvider",
        "XChaCha20Poly1305",
        "rotate_master_key",
        "canary",
        "migrate_plaintext_files",
    ] {
        assert!(secrets.contains(needle), "secrets.rs missing {needle}");
    }
}
