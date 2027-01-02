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
    ("SECRET_PROVIDER", "config"),      // provider selection, compiled-in only
    ("SECRET_BACKUP_PASSPHRASE_FILE", "bootstrap"), // owner-only passphrase file
    ("SECRET_BACKUP_AGE_RECIPIENT", "public"), // age public key, not a secret
    ("SECRET_BACKUP_AGE_IDENTITY_FILE", "bootstrap"), // owner-only age identity file
    ("SECRET_ROTATION_MAX_AGE_DAYS", "config"), // rotation-due warning age
    ("OPERATOR_API_KEY", "tool"),       // cloud-outage proof tool only, never node config
    ("OPERATOR_BEARER", "tool"),        // cloud-outage proof tool only, never node config
    ("CLOUD_CONFIG_PUBLIC_KEY_HEX", "public"),
    ("BASE_MAINNET_TOKEN", "public"), // mainnet token address pin, not a secret value
    ("BSC_MAINNET_TOKEN", "public"),  // mainnet token address pin, not a secret value
    ("OPENBAO_TOKEN", "bootstrap"),   // OpenBao provider token (secret-openbao builds only)
    ("BAO_TOKEN", "bootstrap"),       // alias of OPENBAO_TOKEN
    ("VAULT_TOKEN", "bootstrap"),     // alias of OPENBAO_TOKEN
];

const NOT_ENV: &[&str] = &[
    "CLOUD_CONFIG_KEY_ID",       // identifier of the public key, not a value
    "SECRET_DIR",                // directory path, holds no value itself
    "OPERATOR_KEY_ID",           // key identifier, not the key value
    "SECRET_PATH_MARKER",        // path marker constant, not configuration
    "SECRET_", // prefix pattern in the config surface group classifier (story N9), not a variable name
    "MASTER_KEY_FILE", // entrypoint-local path variable, classified via SECRET_MASTER_KEY_FILE
    "SECRETS_SRC", // restore-script-local archive path variable
    "HAVE_SECRETS", // restore-script-local boolean flag
    "CREATION_WAIT_PER_KEY_CAP", // a count of waiting creations per API key (C43), not a key value
    "RUST_KEYWORDS", // the Gate 6 tokeniser's Rust reserved-word table in scripts/check_duplication_gate.py, not configuration
    "TS_KEYWORDS", // the Gate 6 tokeniser's TypeScript reserved-word table in the same script, not configuration
    "GROUP_CAP_TOKENS", // the Gate 6 aggregate ratchet's per-group duplication cap (a token count) in the same script, not a secret value
    "TOKEN_LITERALS", // the core duplication gate's pinned token-address table name in scripts/check_core_duplication.py, not a secret value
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
    let secrets = [
        "src/secrets.rs",
        "src/secrets/bulk.rs",
        "src/secrets/backup.rs",
    ]
    .iter()
    .map(|f| fs::read_to_string(repo_root().join(f)).expect("secrets module file"))
    .collect::<String>();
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

#[test]
fn secret_inventory_syncs_env_docs_scripts_and_provider_flag() {
    // Inventory must stay in sync with every surface an operator or a
    // tool reads: .env.example, the operator guide, container scripts
    // and smoke/observability tools. A var classified in code but
    // missing from docs/env example (or a legacy value column named by
    // a tool after migration 0010 dropped it) fails here.
    let root = repo_root();
    let env_example = fs::read_to_string(root.join(".env.example")).expect(".env.example");
    let guide = fs::read_to_string(root.join("docs/SECRET-MANAGER.md")).expect("guide");
    for (name, _) in INVENTORY {
        assert!(
            env_example.contains(name),
            "{name} missing from .env.example"
        );
        assert!(
            guide.contains(name),
            "{name} missing from docs/SECRET-MANAGER.md"
        );
    }
    for extra in [
        "SECRET_PROVIDER",
        "SECRET_BACKUP_PASSPHRASE_FILE",
        "SECRET_ROTATION_MAX_AGE_DAYS",
    ] {
        assert!(
            env_example.contains(extra),
            "{extra} missing from .env.example"
        );
        assert!(guide.contains(extra), "{extra} missing from guide");
    }
    // Tools/scripts must not name dropped legacy value columns, and any
    // secret-bearing name they use must be classified above.
    let known: BTreeSet<&str> = INVENTORY.iter().map(|(n, _)| *n).collect();
    for dir in ["docker", "scripts"] {
        for entry in fs::read_dir(root.join(dir)).expect("tool dir") {
            let path = entry.expect("entry").path();
            if !path.is_file() {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap_or_default();
            // The schema-absence check may name the dropped column;
            // any other mention is a live query against it.
            let stripped = text.replace("column_name = 'totp_secret_hex'", "");
            assert!(
                !stripped.contains("totp_secret_hex"),
                "{} names dropped legacy column totp_secret_hex",
                path.display()
            );
            for token in
                text.split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
            {
                if token.len() >= 4
                    && token.contains('_')
                    && looks_secret_bearing(token)
                    && !known.contains(token)
                    && !NOT_ENV.contains(&token)
                    && !token.contains("TEST")
                    && ![
                        "SECRET_PROVIDER",
                        "SECRET_BACKUP_PASSPHRASE_FILE",
                        "SECRET_ROTATION_MAX_AGE_DAYS",
                    ]
                    .contains(&token)
                {
                    panic!(
                        "{} uses unclassified secret-bearing name {token}",
                        path.display()
                    );
                }
            }
        }
    }
    // Provider is a compile-time feature, on by default; runtime can
    // never enable a provider that was not compiled in.
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        cargo.contains("encrypted-file-secrets"),
        "provider feature missing"
    );
    let secrets = fs::read_to_string(root.join("src/secrets.rs")).expect("secrets.rs");
    assert!(secrets.contains("validate_provider_selection"));
    assert!(secrets.contains("SECRET_PROVIDER"));
}
