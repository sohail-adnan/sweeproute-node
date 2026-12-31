//! Surface tests (story N9): the read report's secret discipline,
//! the write path's persistence, and the named exclusions. These
//! run without a database; the facts the production path gathers
//! from the process are stated directly here.

use std::collections::BTreeMap;

use super::super::{Config, ENV_KEYS};
use super::{apply_write_at, build_report, excluded_key, EXCLUDED_GROUPS};

fn entry<'a>(report: &'a super::ConfigSurfaceReport, key: &str) -> &'a super::ConfigSurfaceEntry {
    report
        .entries
        .iter()
        .find(|entry| entry.key == key)
        .unwrap_or_else(|| panic!("entry {key} missing"))
}

#[test]
fn report_never_carries_a_secret_value() {
    // Plant secret-shaped values in the snapshot: a DSN with an
    // embedded key, and secret references naming manager entries.
    let cfg = Config {
        sentry_dsn: Some("https://planted-secret-key@o0.ingest.example/42".to_string()),
        setup_token_ref: Some("secret://file/planted-setup-token".to_string()),
        shopify_client_secret_ref: Some("secret://file/planted-shopify-secret".to_string()),
        allowed_origin: Some("https://operator.example".to_string()),
        ..Config::default()
    };
    let report = build_report(&cfg, &[], None).expect("report builds");
    let rendered = serde_json::to_string(&report).expect("report serializes");
    for planted in [
        "planted-secret-key",
        "planted-setup-token",
        "planted-shopify-secret",
        "secret://file/planted",
    ] {
        assert!(
            !rendered.contains(planted),
            "report leaked a secret-bearing value: {planted}"
        );
    }
    // The secret-bearing keys are present by name and set state.
    let dsn = entry(&report, "SENTRY_DSN");
    assert!(dsn.secret && dsn.is_set && dsn.value.is_none());
    let reference = entry(&report, "SETUP_TOKEN_REF");
    assert!(reference.secret && reference.is_set && reference.value.is_none());
    // A plain value is reported with its source.
    let origin = entry(&report, "ALLOWED_ORIGIN");
    assert!(!origin.secret);
    assert_eq!(origin.value.as_deref(), Some("https://operator.example"));
    assert_eq!(origin.source, "default");
    assert_eq!(origin.applies_at, "restart");
}

#[test]
fn report_attributes_sources_and_pending_values() {
    let cfg = Config {
        port: 9100,
        backup_dir: Some("/srv/backups".to_string()),
        ..Config::default()
    };
    let mut file = BTreeMap::new();
    file.insert("port".to_string(), "9200".to_string());
    file.insert("backup_dir".to_string(), "/srv/backups".to_string());
    let report = build_report(&cfg, &["PORT"], Some(("node.toml", &file))).expect("report builds");
    // The environment wins over the file, and the file's differing
    // value is reported as pending rather than hidden.
    let port = entry(&report, "PORT");
    assert_eq!(port.source, "environment");
    assert_eq!(port.value.as_deref(), Some("9100"));
    assert_eq!(port.pending_value.as_deref(), Some("9200"));
    assert!(!port.writable);
    // A file value equal to the effective value is not pending.
    let backup = entry(&report, "BACKUP_DIR");
    assert_eq!(backup.source, "file");
    assert_eq!(backup.pending_value, None);
    assert!(backup.writable);
    // An untouched key reports the default source.
    let origin = entry(&report, "ALLOWED_ORIGIN");
    assert_eq!(origin.source, "default");
    assert!(!origin.is_set);
}

#[test]
fn write_persists_and_a_fresh_load_sees_it() {
    let dir = std::env::temp_dir().join(format!("n9-surface-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("node.toml");
    std::fs::write(
        &path,
        "port = 8080\n# operator note stays\nbackup_dir = \"/srv/backups\"\n",
    )
    .expect("seed file");

    let outcome = apply_write_at(&path, "BACKUP_DIR", "/srv/backups-2").expect("write succeeds");
    assert_eq!(outcome.entry.value.as_deref(), Some("/srv/backups-2"));
    assert_eq!(outcome.entry.source, "file");
    assert_eq!(outcome.entry.pending_value, None);

    // A fresh merged load — what the next boot runs — sees it, and
    // the unrelated key and the comment survived the edit.
    let fresh = Config::load_with_file(&path).expect("fresh load");
    assert_eq!(fresh.backup_dir.as_deref(), Some("/srv/backups-2"));
    assert_eq!(fresh.port, 8080);
    let text = std::fs::read_to_string(&path).expect("read back");
    assert!(
        text.contains("# operator note stays"),
        "comment lost: {text}"
    );

    // A typed key writes a TOML integer, not a string.
    let outcome = apply_write_at(&path, "PORT", "9101").expect("typed write succeeds");
    assert_eq!(outcome.entry.value.as_deref(), Some("9101"));
    let text = std::fs::read_to_string(&path).expect("read back");
    assert!(text.contains("port = 9101"), "typed value: {text}");

    // A value the merged load rejects restores the file.
    let before = std::fs::read_to_string(&path).expect("read back");
    let err = apply_write_at(&path, "PORT", "70000").expect_err("out-of-range port refused");
    assert!(
        err.message.contains("rejected"),
        "unexpected error: {err:?}"
    );
    assert_eq!(std::fs::read_to_string(&path).expect("read back"), before);

    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn excluded_groups_are_neither_listed_nor_writable() {
    let report = build_report(&Config::default(), &[], None).expect("report builds");
    assert_eq!(report.excluded_groups.len(), 3);
    for group in EXCLUDED_GROUPS {
        assert!(group.reason.contains("owner's decision"));
        for key in group.keys {
            assert!(excluded_key(key), "{key} must be excluded");
            assert!(
                report.entries.iter().all(|entry| entry.key != *key),
                "{key} must not appear as an entry"
            );
        }
    }
    // The exclusion is complete: every env key is either an entry
    // or a named exclusion, never silently dropped.
    for key in ENV_KEYS {
        let listed = report.entries.iter().any(|entry| entry.key == *key);
        assert!(listed || excluded_key(key), "{key} unaccounted for");
    }
    // Writes to excluded keys are refused before any file exists.
    let dir = std::env::temp_dir().join(format!("n9-excluded-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("node.toml");
    std::fs::write(&path, "port = 8080\n").expect("seed file");
    for key in [
        "SWEEPROUTE_ENABLED_MODULES",
        "CREATION_WAIT_MAX_SECS",
        "BASE_RPC_URL",
    ] {
        let err = apply_write_at(&path, key, "x").expect_err("excluded write refused");
        assert!(
            err.message.contains("not writable") || err.message.contains("unknown"),
            "{key}: {err:?}"
        );
    }
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn secret_and_presence_keys_refuse_writes() {
    let dir = std::env::temp_dir().join(format!("n9-secret-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("node.toml");
    std::fs::write(&path, "port = 8080\n").expect("seed file");
    let err = apply_write_at(&path, "SETUP_TOKEN_REF", "secret://file/other")
        .expect_err("secret reference write refused");
    assert!(err.message.contains("Secret-bearing"), "{err:?}");
    let err = apply_write_at(&path, "OPENBAO_SKIP_VERIFY", "true")
        .expect_err("presence key write refused");
    assert!(err.message.contains("Presence alone"), "{err:?}");
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
