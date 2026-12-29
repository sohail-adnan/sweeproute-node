//! Encrypted secret backup/restore (see docs/SECRET-MANAGER.md).

#[allow(clippy::wildcard_imports)]
use super::*;

impl EncryptedFileSecretProvider {
    /// Encrypted backup archive: master key + every readable entry's
    /// ciphertext, sealed under an operator passphrase (Argon2id KDF,
    /// XChaCha20-Poly1305). The archive bytes never contain a plain
    /// value or the plain master key. Bad entries are isolated/reported.
    pub fn export_encrypted_backup(
        &self,
        passphrase: &SecretString,
    ) -> Result<EncryptedBackup, String> {
        if passphrase.expose_secret().len() < 12 {
            return Err("backup passphrase too short (need at least 12 characters)".to_string());
        }
        let (names, mut failed) = self.list_entries()?;
        let mut body = Zeroizing::new(format!("master:{}\n", hex::encode(&*self.masters[0])));
        for name in names {
            let reference = SecretRef::for_name(&name)?;
            // read_entry upgrades legacy plaintext and proves decryptability.
            match self.read_entry(&reference) {
                Ok(_) => match read_owner_only_file(&self.path_for(&reference)) {
                    Ok(stored) => {
                        use std::fmt::Write as _;
                        let _ = writeln!(*body, "entry:{name}:{}", hex::encode(stored));
                    }
                    Err(_) => failed.push(name),
                },
                Err(_) => failed.push(name),
            }
        }
        let archive = seal_backup(passphrase, body.as_bytes())?;
        Ok(EncryptedBackup { archive, failed })
    }

    /// Restores an encrypted backup: the archived master decrypts each
    /// entry, which is re-encrypted under this provider's master key
    /// with metadata preserved. Bad entries are isolated/reported;
    /// nothing is ever written in plain form.
    pub fn import_encrypted_backup(
        &self,
        archive: &[u8],
        passphrase: &SecretString,
    ) -> Result<BulkOutcome, String> {
        let body = unseal_backup(passphrase, archive)?;
        let body = Zeroizing::new(
            String::from_utf8(body.to_vec())
                .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?,
        );
        let mut archived_master: Option<Zeroizing<Vec<u8>>> = None;
        let mut entries: Vec<(String, String)> = Vec::new();
        for line in body.lines() {
            if let Some(hex_master) = line.strip_prefix("master:") {
                let bytes = hex::decode(hex_master)
                    .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?;
                archived_master = Some(Zeroizing::new(bytes));
            } else if let Some(rest) = line.strip_prefix("entry:") {
                let (name, hex_stored) = rest
                    .split_once(':')
                    .ok_or_else(|| "backup archive is corrupt (fail-closed)".to_string())?;
                let stored = String::from_utf8(
                    hex::decode(hex_stored)
                        .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?,
                )
                .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?;
                entries.push((name.to_string(), stored));
            } else if !line.is_empty() {
                return Err("backup archive is corrupt (fail-closed)".to_string());
            }
        }
        let archived_master = archived_master
            .ok_or_else(|| "backup archive has no master key (fail-closed)".to_string())?;
        let masters = vec![archived_master];
        let mut outcome = BulkOutcome::default();
        for (name, stored) in entries {
            let imported = SecretRef::for_name(&name).and_then(|reference| {
                let (value, meta) = Self::decrypt_entry(&masters, &reference, &stored)
                    .ok_or_else(|| "undecryptable backup entry".to_string())?;
                self.store(&name, &value, meta).map(|_| ())
            });
            match imported {
                Ok(()) => outcome.imported += 1,
                Err(_) => outcome.failed.push(name),
            }
        }
        Ok(outcome)
    }
}

#[cfg(feature = "encrypted-file-secrets")]
fn backup_key(passphrase: &SecretString, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    use argon2::{Algorithm, Argon2, Params, Version};
    let params = Params::new(19_456, 2, 1, Some(32))
        .map_err(|_| "backup key derivation failed".to_string())?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.expose_secret().as_bytes(), salt, &mut *key)
        .map_err(|_| "backup key derivation failed".to_string())?;
    Ok(key)
}

fn seal_backup(passphrase: &SecretString, body: &[u8]) -> Result<Vec<u8>, String> {
    #[cfg(not(feature = "encrypted-file-secrets"))]
    {
        let _ = (passphrase, body);
        Err("encrypted-file secret provider was not compiled in (fail-closed)".to_string())
    }
    #[cfg(feature = "encrypted-file-secrets")]
    {
        let mut salt = [0u8; 16];
        let mut nonce = [0u8; 24];
        OsRng.fill_bytes(&mut salt);
        OsRng.fill_bytes(&mut nonce);
        let key = backup_key(passphrase, &salt)?;
        let ciphertext = XChaCha20Poly1305::new(Key::from_slice(&*key))
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: body,
                    aad: BACKUP_PREFIX.as_bytes(),
                },
            )
            .map_err(|_| "cannot encrypt backup archive".to_string())?;
        Ok(format!(
            "{BACKUP_PREFIX}{}:{}:{}",
            hex::encode(salt),
            hex::encode(nonce),
            hex::encode(ciphertext)
        )
        .into_bytes())
    }
}

fn unseal_backup(passphrase: &SecretString, archive: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    #[cfg(not(feature = "encrypted-file-secrets"))]
    {
        let _ = (passphrase, archive);
        Err("encrypted-file secret provider was not compiled in (fail-closed)".to_string())
    }
    #[cfg(feature = "encrypted-file-secrets")]
    {
        let text = std::str::from_utf8(archive)
            .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?;
        let rest = text
            .trim()
            .strip_prefix(BACKUP_PREFIX)
            .ok_or_else(|| "backup archive is corrupt (fail-closed)".to_string())?;
        let mut parts = rest.split(':');
        let salt = hex::decode(parts.next().unwrap_or_default())
            .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?;
        let nonce = hex::decode(parts.next().unwrap_or_default())
            .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?;
        let ciphertext = hex::decode(parts.next().unwrap_or_default())
            .map_err(|_| "backup archive is corrupt (fail-closed)".to_string())?;
        if salt.len() != 16 || nonce.len() != 24 || parts.next().is_some() {
            return Err("backup archive is corrupt (fail-closed)".to_string());
        }
        let key = backup_key(passphrase, &salt)?;
        XChaCha20Poly1305::new(Key::from_slice(&*key))
            .decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad: BACKUP_PREFIX.as_bytes(),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| {
                "backup archive cannot be decrypted (wrong passphrase or tampered, fail-closed)"
                    .to_string()
            })
    }
}

/// Backup passphrase from the file named by the central
/// `SECRET_BACKUP_PASSPHRASE_FILE` setting (owner-only, no
/// symlink). Never accepted as a plain environment value.
pub fn backup_passphrase_from_env() -> Result<SecretString, String> {
    let path = crate::config::settings()
        .secret_backup_passphrase_file
        .clone()
        .ok_or_else(|| {
            "set SECRET_BACKUP_PASSPHRASE_FILE to an owner-only passphrase file (fail-closed)"
                .to_string()
        })?;
    let value = read_owner_only_file(Path::new(path.trim())).map_err(|_| {
        "SECRET_BACKUP_PASSPHRASE_FILE unreadable, symlinked or not owner-only (fail-closed)"
            .to_string()
    })?;
    Ok(SecretString::from(value.trim().to_string()))
}
