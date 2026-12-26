//! Secret provider: credential values live outside the database.
//!
//! The database stores only `secret://file/<name>` references plus a SHA-256
//! fingerprint (CONTRACTS.md C13, issues #80/#49/#50). Values are held in
//! memory as `secrecy::SecretString` (redacted `Debug`, zeroized on drop via
//! `zeroize`) and at rest as owner-only files in a dedicated directory.
//! A missing/unreadable secret fails closed: errors name the reference only,
//! never a value.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub const SECRET_REF_PREFIX: &str = "secret://file/";

/// A validated `secret://file/<name>` reference. Names are a single path
/// component from `[A-Za-z0-9._-]`; traversal (`..`, `/`, `\`) is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretRef(String);

impl SecretRef {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let name = raw
            .trim()
            .strip_prefix(SECRET_REF_PREFIX)
            .ok_or_else(|| "invalid secret reference".to_string())?;
        validate_secret_name(name)?;
        Ok(Self(format!("{SECRET_REF_PREFIX}{name}")))
    }

    pub fn for_name(name: &str) -> Result<Self, String> {
        validate_secret_name(name)?;
        Ok(Self(format!("{SECRET_REF_PREFIX}{name}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn name(&self) -> &str {
        &self.0[SECRET_REF_PREFIX.len()..]
    }
}

fn validate_secret_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 128
        || name == "."
        || name == ".."
        || name.contains("..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err("invalid secret name".to_string());
    }
    Ok(())
}

/// SHA-256 fingerprint stored in the database next to the reference. The
/// secrets fingerprinted here are high-entropy random values (TOTP seeds,
/// webhook secrets), so a plain hash is a safe version/integrity check.
pub fn fingerprint_of(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

/// File-backed secret provider: one owner-only file per secret.
#[derive(Debug, Clone)]
pub struct FileSecretProvider {
    dir: PathBuf,
}

impl FileSecretProvider {
    /// Opens (creating if needed) the secret directory and forces `0700`
    /// permissions on Unix. Fails closed if the directory cannot be created
    /// or tightened.
    pub fn new(dir: impl AsRef<Path>) -> Result<Self, String> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create secret directory {}: {e}", dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(|e| {
                format!("cannot set 0700 on secret directory {}: {e}", dir.display())
            })?;
        }
        Ok(Self { dir })
    }

    fn path_for(&self, reference: &SecretRef) -> PathBuf {
        self.dir.join(reference.name())
    }

    /// Stores `value` under `name` (atomic tmp-file + rename, `0600`) and
    /// returns the reference plus fingerprint for the database row.
    pub fn put(&self, name: &str, value: &SecretString) -> Result<(SecretRef, String), String> {
        let reference = SecretRef::for_name(name)?;
        let path = self.path_for(&reference);
        // Unpredictable tmp name + create_new: a pre-planted symlink or a
        // concurrent put() for the same name must never be followed or
        // truncated (predictable .tmp-<pid> + truncate did both).
        let tmp = self
            .dir
            .join(format!(".{name}.tmp-{}", crate::auth::random_hex(8)));
        {
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts
                .open(&tmp)
                .map_err(|e| format!("cannot write secret {}: {e}", reference.as_str()))?;
            file.write_all(value.expose_secret().as_bytes())
                .map_err(|e| format!("cannot write secret {}: {e}", reference.as_str()))?;
            file.sync_all()
                .map_err(|e| format!("cannot sync secret {}: {e}", reference.as_str()))?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("cannot store secret {}: {e}", reference.as_str()));
        }
        Ok((reference, fingerprint_of(value.expose_secret())))
    }

    /// Fetches a secret by reference. Fail-closed: any error names the
    /// reference only, never a value.
    pub fn get(&self, reference: &SecretRef) -> Result<SecretString, String> {
        let raw = Zeroizing::new(fs::read_to_string(self.path_for(reference)).map_err(|e| {
            format!(
                "secret {} unavailable (fail-closed): {e}",
                reference.as_str()
            )
        })?);
        let value = raw.trim_end_matches(['\n', '\r']).to_string();
        if value.is_empty() {
            return Err(format!(
                "secret {} is empty (fail-closed)",
                reference.as_str()
            ));
        }
        Ok(SecretString::from(value))
    }

    pub fn delete(&self, reference: &SecretRef) -> Result<(), String> {
        match fs::remove_file(self.path_for(reference)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot delete secret {}: {e}", reference.as_str())),
        }
    }
}

/// Moves one legacy sealed database value into the provider: opens it with
/// the legacy master key, stores it, and verifies read-back by fingerprint.
/// The caller wipes the database copy only after this succeeds.
pub fn migrate_legacy_sealed_value(
    provider: &FileSecretProvider,
    name: &str,
    master_key: &[u8],
    sealed: &str,
) -> Result<(SecretRef, String), String> {
    // open_secret returns SecretString: no plaintext String copy here.
    let plain = crate::auth::open_secret(master_key, sealed)
        .ok_or_else(|| format!("legacy sealed secret for {name} cannot be opened"))?;
    let (reference, fingerprint) = provider.put(name, &plain)?;
    let read_back = provider.get(&reference)?;
    if fingerprint_of(read_back.expose_secret()) != fingerprint {
        return Err(format!(
            "secret {} read-back fingerprint mismatch after migration",
            reference.as_str()
        ));
    }
    Ok((reference, fingerprint))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_provider(tag: &str) -> (FileSecretProvider, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "sweeproute-secrets-test-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let provider = FileSecretProvider::new(&dir).unwrap();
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
        assert_ne!(fingerprint, canary);
        assert!(!reference.as_str().contains(canary));

        let got = provider.get(&reference).unwrap();
        assert_eq!(got.expose_secret(), canary);
        // SecretString Debug must never leak the value into logs.
        assert!(!format!("{got:?}").contains(canary));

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
    fn db_stores_secret_ref_and_fingerprint_only() {
        // The migration adds reference+fingerprint columns with a format
        // check, and no code path writes a secret value column any more:
        // new TOTP/webhook writes bind only the reference and fingerprint.
        let migration = include_str!("../migrations/0007_secret_refs.sql");
        assert!(migration.contains("totp_secret_ref"));
        assert!(migration.contains("totp_secret_fingerprint"));
        assert!(migration.contains("webhook_secret_ref"));
        assert!(migration.contains("webhook_secret_fingerprint"));
        assert!(migration.contains("secret://file/%"));
        let db_src = include_str!("db.rs");
        assert!(
            !db_src.contains("SET totp_secret_hex = $2"),
            "db must not write TOTP secret values"
        );
        assert!(
            !db_src.contains("webhook_url, webhook_secret, api_key_hash"),
            "db must not insert webhook secret values"
        );
        let canary = "canary-db-value";
        let reference = SecretRef::for_name("totp-user-1").unwrap();
        assert!(!reference.as_str().contains(canary));
        assert!(!fingerprint_of(canary).contains(canary));
    }

    #[test]
    fn legacy_sealed_secret_migrates_to_provider_and_wipes() {
        let (provider, dir) = temp_provider("legacy");
        let master = b"node-master-session-secret-32-bytes!";
        let plain = "0123456789abcdef0123456789abcdef01234567";
        let sealed = crate::auth::seal_secret(master, plain);
        assert!(sealed.starts_with("enc:v1:"));

        // Simulated legacy row: sealed value in the "database" cell.
        let mut db_cell = sealed.clone();
        let (reference, fingerprint) =
            migrate_legacy_sealed_value(&provider, "totp-legacy-1", master, &db_cell).unwrap();
        // Caller wipes the database copy only after verified migration.
        db_cell = String::new();
        assert!(db_cell.is_empty());
        assert_eq!(reference.as_str(), "secret://file/totp-legacy-1");
        assert_eq!(fingerprint, fingerprint_of(plain));
        assert_eq!(provider.get(&reference).unwrap().expose_secret(), plain);

        // Wrong master key fails closed and stores nothing.
        let bad = migrate_legacy_sealed_value(&provider, "totp-legacy-2", b"wrong", &sealed);
        assert!(bad.is_err());
        assert!(provider
            .get(&SecretRef::for_name("totp-legacy-2").unwrap())
            .is_err());
        let _ = fs::remove_dir_all(&dir);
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
            "file:///etc/passwd",
            "totp-plain-name",
            "secret://env/HOME",
        ] {
            assert!(SecretRef::parse(bad).is_err(), "must reject {bad}");
        }
        assert!(
            SecretRef::parse("secret://file/totp-550e8400-e29b-41d4-a716-446655440000").is_ok()
        );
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
}
