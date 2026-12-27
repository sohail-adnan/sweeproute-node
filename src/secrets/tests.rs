use super::*;

const TEST_MASTER: &str = "test-master-key-material-32-chars!!";
const TEST_MASTER_2: &str = "rotated-master-key-material-32-chars";

fn temp_provider(tag: &str) -> (EncryptedFileSecretProvider, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "sweeproute-secrets-test-{}-{}-{}",
        tag,
        std::process::id(),
        crate::auth::random_hex(4)
    ));
    let _ = fs::remove_dir_all(&dir);
    let provider = EncryptedFileSecretProvider::with_master_key(
        &dir,
        &SecretString::from(TEST_MASTER.to_string()),
    )
    .unwrap();
    (provider, dir)
}

#[test]
fn secret_ref_file_provider_roundtrip_owner_only() {
    let (provider, dir) = temp_provider("roundtrip");
    let canary = "canary-secret-value-never-in-db";
    let (reference, fingerprint) = provider
        .put("webhook-test-1", &SecretString::from(canary.to_string()))
        .unwrap();
    assert_eq!(reference.as_str(), "secret://file/webhook-test-1");
    assert_eq!(fingerprint, fingerprint_of(canary));
    // Ciphertext at rest: the value is nowhere in the file bytes.
    let raw = fs::read_to_string(dir.join("webhook-test-1")).unwrap();
    assert!(raw.starts_with(ENCRYPTED_PREFIX), "stored form: {raw}");
    assert!(!raw.contains(canary));

    let got = provider.get(&reference).unwrap();
    assert!(got.expose_secret() == canary);
    assert!(!format!("{got:?}").contains(canary));
    assert!(!format!("{provider:?}").contains(TEST_MASTER));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = fs::metadata(dir.join("webhook-test-1"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600, "secret file must be owner-only");
        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "secret directory must be owner-only");
    }

    provider.delete(&reference).unwrap();
    assert!(provider.get(&reference).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn encrypted_provider_wrong_master_tamper_and_swap_fail_closed() {
    let (provider, dir) = temp_provider("tamper");
    let canary = "distinct-canary-secret-value";
    let (reference, fingerprint) = provider
        .put("alpha-1", &SecretString::from(canary.to_string()))
        .unwrap();
    provider
        .put("beta-1", &SecretString::from("other-value-123".to_string()))
        .unwrap();

    // Wrong master key decrypts nothing and echoes nothing.
    let wrong = EncryptedFileSecretProvider::with_master_key(
        &dir,
        &SecretString::from(TEST_MASTER_2.to_string()),
    )
    .unwrap();
    let err = wrong.get(&reference).unwrap_err();
    assert!(!err.contains(canary), "{err}");

    // Swapping files between secrets fails: name is associated data.
    let alpha = fs::read(dir.join("alpha-1")).unwrap();
    let beta = fs::read(dir.join("beta-1")).unwrap();
    fs::write(dir.join("alpha-1"), &beta).unwrap();
    fs::write(dir.join("beta-1"), &alpha).unwrap();
    assert!(provider.get(&reference).is_err());
    fs::write(dir.join("alpha-1"), &alpha).unwrap();
    assert!(provider.get_verified(&reference, &fingerprint).is_ok());

    // One flipped ciphertext byte fails closed.
    let mut raw = fs::read_to_string(dir.join("alpha-1")).unwrap();
    let last = raw.pop().unwrap();
    raw.push(if last == '0' { '1' } else { '0' });
    fs::write(dir.join("alpha-1"), raw).unwrap();
    let err = provider.get_verified(&reference, &fingerprint).unwrap_err();
    assert!(!err.contains(canary), "{err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn master_key_rotation_and_canary_proof() {
    let (provider, dir) = temp_provider("rotation");
    let canary = "rotation-canary-value-123456";
    let (reference, fingerprint) = provider
        .put("rotate-me-1", &SecretString::from(canary.to_string()))
        .unwrap();
    assert!(provider.canary().is_ok());

    // Rotation window: new key writes, old key still reads.
    let rotating = EncryptedFileSecretProvider::with_master_keys(
        &dir,
        &[
            SecretString::from(TEST_MASTER_2.to_string()),
            SecretString::from(TEST_MASTER.to_string()),
        ],
    )
    .unwrap();
    assert_eq!(rotating.rotate_master_key().unwrap(), 1);
    assert!(rotating.canary().is_ok());

    // New key alone reads it; old key alone no longer does.
    let new_only = EncryptedFileSecretProvider::with_master_key(
        &dir,
        &SecretString::from(TEST_MASTER_2.to_string()),
    )
    .unwrap();
    assert!(new_only.get_verified(&reference, &fingerprint).is_ok());
    assert!(provider.get(&reference).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn plaintext_files_migrate_to_encrypted_and_value_rotation() {
    let (provider, dir) = temp_provider("plaintext");
    // Legacy provider file: plaintext value, owner-only.
    fs::write(dir.join("legacy-1"), "legacy-plaintext-value").unwrap();
    assert_eq!(provider.migrate_plaintext_files().unwrap(), 1);
    let raw = fs::read_to_string(dir.join("legacy-1")).unwrap();
    assert!(raw.starts_with(ENCRYPTED_PREFIX));
    assert!(!raw.contains("legacy-plaintext-value"));
    let reference = SecretRef::for_name("legacy-1").unwrap();
    assert_eq!(
        provider.get(&reference).unwrap().expose_secret(),
        "legacy-plaintext-value"
    );
    assert_eq!(provider.migrate_plaintext_files().unwrap(), 0);

    // Value rotation keeps the reference, changes the fingerprint.
    let (_, new_fp) = provider
        .put(
            reference.name(),
            &SecretString::from("rotated-value-456".to_string()),
        )
        .unwrap();
    assert_eq!(new_fp, fingerprint_of("rotated-value-456"));
    assert!(provider.get_verified(&reference, &new_fp).is_ok());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn config_secret_reference_resolution() {
    let (provider, dir) = temp_provider("configref");
    provider
        .put(
            "database-url",
            &SecretString::from("postgres://example.invalid/db".to_string()),
        )
        .unwrap();
    let resolved = resolve_config_secret(&provider, "secret://file/database-url").unwrap();
    assert_eq!(resolved.expose_secret(), "postgres://example.invalid/db");
    // Legacy plain import still resolves; empty fails closed.
    assert_eq!(
        resolve_config_secret(&provider, "plain-import-value")
            .unwrap()
            .expose_secret(),
        "plain-import-value"
    );
    assert!(resolve_config_secret(&provider, "  ").is_err());
    assert!(resolve_config_secret(&provider, "secret://file/missing-1").is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn provider_rejects_fingerprint_mismatch_without_echoing_value() {
    let (provider, dir) = temp_provider("fingerprint");
    let canary = "distinct-canary-secret-value";
    let (reference, fingerprint) = provider
        .put(
            "fingerprint-test-1",
            &SecretString::from(canary.to_string()),
        )
        .unwrap();
    assert!(provider.get_verified(&reference, &fingerprint).is_ok());
    provider
        .put(
            "fingerprint-test-1",
            &SecretString::from("tampered-secret-value".to_string()),
        )
        .unwrap();
    let error = provider.get_verified(&reference, &fingerprint).unwrap_err();
    assert!(error.contains(reference.as_str()));
    assert!(!error.contains(canary));
    assert!(!error.contains("tampered-secret-value"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn db_stores_secret_ref_and_fingerprint_only() {
    let migration = include_str!("../../migrations/0007_secret_refs.sql");
    assert!(migration.contains("totp_secret_ref"));
    assert!(migration.contains("webhook_secret_ref"));
    let drop = include_str!("../../migrations/0010_drop_legacy_secret_columns.sql");
    assert!(drop.contains("DROP COLUMN"));
    assert!(drop.contains("RAISE EXCEPTION"));
    let db_src = concat!(
        include_str!("../db.rs"),
        include_str!("../db/users.rs"),
        include_str!("../db/records.rs")
    );
    assert!(db_src.contains("totp_pending_secret_fingerprint"));
    assert!(db_src.contains("previous_webhook_secret_ref"));
    // Legacy value columns are gone from live code (0010 dropped them).
    assert!(!db_src.contains("legacy value column name"));
    let canary = "canary-db-value";
    let reference = SecretRef::for_name("totp-user-1").unwrap();
    assert!(!reference.as_str().contains(canary));
    assert!(!fingerprint_of(canary).contains(canary));
}

#[test]
fn missing_secret_fails_closed_naming_ref_not_value() {
    let (provider, dir) = temp_provider("missing");
    let reference = SecretRef::parse("secret://file/totp-does-not-exist").unwrap();
    let err = provider.get(&reference).unwrap_err();
    assert!(
        err.contains("secret://file/totp-does-not-exist"),
        "got: {err}"
    );
    assert!(err.contains("fail-closed"), "got: {err}");
    // Short master keys are refused.
    assert!(EncryptedFileSecretProvider::with_master_key(
        &dir,
        &SecretString::from("short".to_string())
    )
    .is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn secret_ref_rejects_traversal() {
    for bad in [
        "secret://file/../etc-passwd",
        "secret://file/a/b",
        "secret://file/..",
        "secret://file/",
        "secret://file/a\\b",
        " secret://file/valid-name",
        "secret://file/valid-name ",
        "file:///etc/passwd",
        "credential-value-that-is-not-a-reference",
        "secret://env/HOME",
    ] {
        let err = SecretRef::parse(bad).unwrap_err();
        assert!(!err.contains("credential-value"), "{err}");
    }
    assert!(SecretRef::parse("secret://file/totp-550e8400-e29b-41d4-a716-446655440000").is_ok());
}

#[test]
fn invalid_secret_reference_error_does_not_echo_input() {
    for candidate in [
        "credential-value-that-is-not-a-reference",
        "secret://file/credential-value/../outside",
    ] {
        let error = SecretRef::parse(candidate).unwrap_err();
        assert!(!error.contains(candidate));
        assert!(!error.contains("credential-value"));
    }
}

#[test]
fn legacy_sealed_secret_migrates_to_provider_and_wipes() {
    // The sealed-in-database era is over: migration 0010 verify-then-drops
    // the legacy columns, and any legacy plaintext provider file is
    // re-encrypted in place with its value preserved by fingerprint.
    let drop = include_str!("../../migrations/0010_drop_legacy_secret_columns.sql");
    assert!(drop.contains("RAISE EXCEPTION"));
    assert!(drop.contains("DROP COLUMN"));
    let (provider, dir) = temp_provider("legacy-wipe");
    fs::write(dir.join("totp-legacy-1"), "legacy-plaintext-value").unwrap();
    assert_eq!(provider.migrate_plaintext_files().unwrap(), 1);
    let reference = SecretRef::for_name("totp-legacy-1").unwrap();
    let fingerprint = fingerprint_of("legacy-plaintext-value");
    assert!(provider.get_verified(&reference, &fingerprint).is_ok());
    let raw = fs::read_to_string(dir.join("totp-legacy-1")).unwrap();
    assert!(!raw.contains("legacy-plaintext-value"));
    let _ = fs::remove_dir_all(&dir);
}
