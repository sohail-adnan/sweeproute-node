//! Secret manager: credential values live outside the database, encrypted.
//!
//! The database and configuration store only `secret://file/<name>`
//! references plus a SHA-256 fingerprint (CONTRACTS.md C13). Values are
//! held in memory as `secrecy::SecretString` (redacted `Debug`, zeroized
//! on drop) and at rest as XChaCha20-Poly1305 ciphertext in owner-only
//! files, each bound to its reference name as associated data so files
//! cannot be swapped between secrets. The master key comes from
//! `SECRET_MASTER_KEY_FILE` (preferred) or `SECRET_MASTER_KEY`; without
//! one the provider fails closed. Errors name the reference only, never
//! a value. See `docs/SECRET-MANAGER.md` for the full inventory.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    Key, XChaCha20Poly1305, XNonce,
};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub const SECRET_REF_PREFIX: &str = "secret://file/";
const ENCRYPTED_PREFIX: &str = "enc:v2:";
const MASTER_KEY_LABEL: &[u8] = b"sweeproute:secret-provider:v2";

/// A validated `secret://file/<name>` reference. Names are a single path
/// component from `[A-Za-z0-9._-]`; traversal (`..`, `/`, `\`) is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretRef(String);

impl SecretRef {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let name = raw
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

/// SHA-256 fingerprint stored next to the reference. The secrets
/// fingerprinted here are high-entropy random values (TOTP seeds,
/// webhook secrets, generated tokens), so a plain hash is a safe
/// version/integrity check.
pub fn fingerprint_of(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

/// The secret provider contract. Implementations store values outside
/// the database; callers keep only the returned reference + fingerprint.
pub trait SecretProvider: Send + Sync {
    fn put(&self, name: &str, value: &SecretString) -> Result<(SecretRef, String), String>;
    fn get(&self, reference: &SecretRef) -> Result<SecretString, String>;
    fn delete(&self, reference: &SecretRef) -> Result<(), String>;

    /// Fetches and verifies against the fingerprint stored with the
    /// reference. A mismatch fails closed without exposing content.
    fn get_verified(
        &self,
        reference: &SecretRef,
        expected_fingerprint: &str,
    ) -> Result<SecretString, String> {
        let value = self.get(reference)?;
        let fingerprint = fingerprint_of(value.expose_secret());
        let valid_format = expected_fingerprint.len() == 64
            && expected_fingerprint.bytes().all(|b| b.is_ascii_hexdigit());
        if !valid_format
            || fingerprint
                .as_bytes()
                .ct_eq(expected_fingerprint.as_bytes())
                .unwrap_u8()
                != 1
        {
            return Err(format!(
                "secret {} fingerprint mismatch (fail-closed)",
                reference.as_str()
            ));
        }
        Ok(value)
    }

    /// Rotates one secret value in place: writes the new value, verifies
    /// read-back by fingerprint, returns the fingerprint to store next
    /// to the unchanged reference.
    fn rotate_value(
        &self,
        reference: &SecretRef,
        new_value: &SecretString,
    ) -> Result<String, String> {
        let (_, fingerprint) = self.put(reference.name(), new_value)?;
        self.get_verified(reference, &fingerprint)?;
        Ok(fingerprint)
    }

    fn exists(&self, reference: &SecretRef) -> bool {
        self.get(reference).is_ok()
    }
}

/// Encrypted file provider: one owner-only ciphertext file per secret.
///
/// Holds one or more master keys. Writes always use the first key;
/// reads try every key, which is the master-key rotation window: start
/// with `[new, old]`, call `rotate_master_key`, then restart with only
/// the new key.
pub struct EncryptedFileSecretProvider {
    dir: PathBuf,
    masters: Vec<Zeroizing<Vec<u8>>>,
}

/// Compatibility name: the file provider is encrypted since Lane E.
pub type FileSecretProvider = EncryptedFileSecretProvider;

impl std::fmt::Debug for EncryptedFileSecretProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncryptedFileSecretProvider")
            .field("dir", &self.dir)
            .field("masters", &"<redacted>")
            .finish()
    }
}

fn open_secret_dir(dir: &Path) -> Result<PathBuf, String> {
    let dir = dir.to_path_buf();
    fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create secret directory {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("cannot set 0700 on secret directory {}: {e}", dir.display()))?;
    }
    Ok(dir)
}

fn validate_master(master: &SecretString) -> Result<Zeroizing<Vec<u8>>, String> {
    let bytes = master.expose_secret().trim().as_bytes();
    if bytes.len() < 32 {
        return Err(
            "secret master key too short (need at least 32 characters, fail-closed)".to_string(),
        );
    }
    Ok(Zeroizing::new(bytes.to_vec()))
}

/// Master key from the environment: `SECRET_MASTER_KEY_FILE` (a `0600`
/// file, preferred) or `SECRET_MASTER_KEY`. Names only in errors.
fn master_from_env() -> Result<SecretString, String> {
    if let Ok(path) = std::env::var("SECRET_MASTER_KEY_FILE") {
        let path = path.trim();
        if !path.is_empty() {
            let value = fs::read_to_string(path)
                .map_err(|_| "SECRET_MASTER_KEY_FILE unreadable (fail-closed)".to_string())?;
            return Ok(SecretString::from(value.trim().to_string()));
        }
    }
    match std::env::var("SECRET_MASTER_KEY") {
        Ok(value) if !value.trim().is_empty() => Ok(SecretString::from(value)),
        _ => Err(
            "no secret master key: set SECRET_MASTER_KEY_FILE or SECRET_MASTER_KEY (fail-closed)"
                .to_string(),
        ),
    }
}

/// Default secret directory: `$SECRET_DIR`, else `$DATA_DIR/secrets`,
/// else `./secrets`. One definition for every caller.
pub fn default_secret_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("SECRET_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir.trim());
        }
    }
    if let Ok(data) = std::env::var("DATA_DIR") {
        if !data.trim().is_empty() {
            return PathBuf::from(data.trim()).join("secrets");
        }
    }
    PathBuf::from("secrets")
}

impl EncryptedFileSecretProvider {
    /// Opens the provider with the master key from the environment.
    /// Fails closed when no master key is configured.
    pub fn new(dir: impl AsRef<Path>) -> Result<Self, String> {
        Self::with_master_key(dir, &master_from_env()?)
    }

    /// Opens the provider from the default directory and env master key.
    pub fn from_env() -> Result<Self, String> {
        Self::new(default_secret_dir())
    }

    pub fn with_master_key(dir: impl AsRef<Path>, master: &SecretString) -> Result<Self, String> {
        Self::with_master_keys(dir, std::slice::from_ref(master))
    }

    /// Rotation window: first key writes, every key reads.
    pub fn with_master_keys(
        dir: impl AsRef<Path>,
        masters: &[SecretString],
    ) -> Result<Self, String> {
        if masters.is_empty() {
            return Err("no secret master key (fail-closed)".to_string());
        }
        let masters = masters
            .iter()
            .map(validate_master)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            dir: open_secret_dir(dir.as_ref())?,
            masters,
        })
    }

    fn path_for(&self, reference: &SecretRef) -> PathBuf {
        self.dir.join(reference.name())
    }

    fn cipher(master: &[u8]) -> XChaCha20Poly1305 {
        // HMAC accepts any key length; the fallback is unreachable in
        // practice and still derives a deterministic 32-byte key.
        let derived = match <Hmac<Sha256> as Mac>::new_from_slice(master) {
            Ok(mut mac) => {
                mac.update(MASTER_KEY_LABEL);
                Zeroizing::new(<[u8; 32]>::from(mac.finalize().into_bytes()))
            }
            Err(_) => {
                let mut hasher = Sha256::new();
                hasher.update(master);
                hasher.update(MASTER_KEY_LABEL);
                Zeroizing::new(<[u8; 32]>::from(hasher.finalize()))
            }
        };
        XChaCha20Poly1305::new(Key::from_slice(&*derived))
    }

    fn encrypt(&self, reference: &SecretRef, value: &SecretString) -> Result<String, String> {
        let mut nonce = [0u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let ciphertext = Self::cipher(&self.masters[0])
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: value.expose_secret().as_bytes(),
                    aad: reference.as_str().as_bytes(),
                },
            )
            .map_err(|_| format!("cannot encrypt secret {}", reference.as_str()))?;
        Ok(format!(
            "{ENCRYPTED_PREFIX}{}:{}",
            hex::encode(nonce),
            hex::encode(ciphertext)
        ))
    }

    fn decrypt(&self, reference: &SecretRef, stored: &str) -> Option<SecretString> {
        let rest = stored.strip_prefix(ENCRYPTED_PREFIX)?;
        let (nonce_hex, ct_hex) = rest.split_once(':')?;
        let nonce = hex::decode(nonce_hex).ok()?;
        let ciphertext = hex::decode(ct_hex).ok()?;
        if nonce.len() != 24 {
            return None;
        }
        for master in &self.masters {
            if let Ok(plain) = Self::cipher(master).decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad: reference.as_str().as_bytes(),
                },
            ) {
                let plain = Zeroizing::new(plain);
                if let Ok(text) = String::from_utf8(plain.to_vec()) {
                    return Some(SecretString::from(text));
                }
                return None;
            }
        }
        None
    }

    fn write_file(&self, reference: &SecretRef, contents: &str) -> Result<(), String> {
        let path = self.path_for(reference);
        // Unpredictable tmp name + create_new: a pre-planted symlink or a
        // concurrent put() must never be followed or truncated.
        let tmp = self.dir.join(format!(
            ".{}.tmp-{}",
            reference.name(),
            crate::auth::random_hex(8)
        ));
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
                .map_err(|_| format!("cannot write secret {}", reference.as_str()))?;
            if file.write_all(contents.as_bytes()).is_err() || file.sync_all().is_err() {
                drop(file);
                let _ = fs::remove_file(&tmp);
                return Err(format!("cannot write secret {}", reference.as_str()));
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).is_err() {
                let _ = fs::remove_file(&tmp);
                return Err(format!("cannot secure secret {}", reference.as_str()));
            }
        }
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(format!("cannot store secret {}", reference.as_str()));
        }
        Ok(())
    }

    /// Stores `value` encrypted under `name` (atomic tmp-file + rename,
    /// `0600`) and returns the reference plus fingerprint.
    pub fn put(&self, name: &str, value: &SecretString) -> Result<(SecretRef, String), String> {
        let reference = SecretRef::for_name(name)?;
        if value.expose_secret().is_empty() {
            return Err(format!(
                "secret {} is empty (fail-closed)",
                reference.as_str()
            ));
        }
        let stored = self.encrypt(&reference, value)?;
        self.write_file(&reference, &stored)?;
        Ok((reference, fingerprint_of(value.expose_secret())))
    }

    /// Fetches a secret by reference. A legacy plaintext file (pre-Lane-E
    /// provider) is read once and re-encrypted in place; failure to
    /// re-encrypt fails closed rather than leaving plaintext at rest.
    pub fn get(&self, reference: &SecretRef) -> Result<SecretString, String> {
        let path = self.path_for(reference);
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| format!("secret {} unavailable (fail-closed)", reference.as_str()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(format!(
                "secret {} is not a regular file (fail-closed)",
                reference.as_str()
            ));
        }
        let stored = fs::read_to_string(&path)
            .map_err(|_| format!("secret {} unavailable (fail-closed)", reference.as_str()))?;
        if stored.is_empty() {
            return Err(format!(
                "secret {} is empty (fail-closed)",
                reference.as_str()
            ));
        }
        if stored.starts_with(ENCRYPTED_PREFIX) {
            return self.decrypt(reference, &stored).ok_or_else(|| {
                format!(
                    "secret {} cannot be decrypted (wrong master key or tampered, fail-closed)",
                    reference.as_str()
                )
            });
        }
        // Legacy plaintext: upgrade in place before returning the value.
        let value = SecretString::from(stored);
        self.put(reference.name(), &value)?;
        Ok(value)
    }

    pub fn get_verified(
        &self,
        reference: &SecretRef,
        expected_fingerprint: &str,
    ) -> Result<SecretString, String> {
        <Self as SecretProvider>::get_verified(self, reference, expected_fingerprint)
    }

    pub fn delete(&self, reference: &SecretRef) -> Result<(), String> {
        match fs::remove_file(self.path_for(reference)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(format!("cannot delete secret {}", reference.as_str())),
        }
    }

    fn list_names(&self) -> Result<Vec<String>, String> {
        let mut names = Vec::new();
        let entries = fs::read_dir(&self.dir)
            .map_err(|_| "secret directory unreadable (fail-closed)".to_string())?;
        for entry in entries {
            let entry =
                entry.map_err(|_| "secret directory unreadable (fail-closed)".to_string())?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || validate_secret_name(&name).is_err() {
                continue;
            }
            if entry
                .file_type()
                .is_ok_and(|t| t.is_file() && !t.is_symlink())
            {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    /// Re-encrypts every legacy plaintext file. Returns how many files
    /// were migrated. Encrypted files are left untouched.
    pub fn migrate_plaintext_files(&self) -> Result<usize, String> {
        let mut migrated = 0;
        for name in self.list_names()? {
            let reference = SecretRef::for_name(&name)?;
            let stored = fs::read_to_string(self.path_for(&reference))
                .map_err(|_| format!("secret {} unavailable (fail-closed)", reference.as_str()))?;
            if !stored.starts_with(ENCRYPTED_PREFIX) {
                // get() performs the verified in-place upgrade.
                self.get(&reference)?;
                migrated += 1;
            }
        }
        Ok(migrated)
    }

    /// Re-encrypts every secret under the first (write) master key and
    /// verifies each by fingerprint. Construct with `[new, old]` first;
    /// after this returns, the old key is no longer needed.
    pub fn rotate_master_key(&self) -> Result<usize, String> {
        let names = self.list_names()?;
        for name in &names {
            let reference = SecretRef::for_name(name)?;
            let value = self.get(&reference)?;
            let fingerprint = fingerprint_of(value.expose_secret());
            self.put(name, &value)?;
            self.get_verified(&reference, &fingerprint)?;
        }
        Ok(names.len())
    }

    /// End-to-end proof: store a random canary, prove the file bytes do
    /// not contain it, read it back by fingerprint, delete it.
    pub fn canary(&self) -> Result<String, String> {
        let name = format!("canary-{}", crate::auth::random_hex(8));
        let value = SecretString::from(crate::auth::random_hex(32));
        let (reference, fingerprint) = self.put(&name, &value)?;
        let raw = fs::read(self.path_for(&reference))
            .map_err(|_| format!("secret {} unavailable (fail-closed)", reference.as_str()))?;
        let leaked = raw
            .windows(value.expose_secret().len())
            .any(|w| w == value.expose_secret().as_bytes());
        let verified = self.get_verified(&reference, &fingerprint);
        self.delete(&reference)?;
        if leaked {
            return Err("canary value present in secret file bytes (fail-closed)".to_string());
        }
        verified?;
        Ok(fingerprint)
    }
}

impl SecretProvider for EncryptedFileSecretProvider {
    fn put(&self, name: &str, value: &SecretString) -> Result<(SecretRef, String), String> {
        EncryptedFileSecretProvider::put(self, name, value)
    }
    fn get(&self, reference: &SecretRef) -> Result<SecretString, String> {
        EncryptedFileSecretProvider::get(self, reference)
    }
    fn delete(&self, reference: &SecretRef) -> Result<(), String> {
        EncryptedFileSecretProvider::delete(self, reference)
    }
}

/// Resolves a configuration value that may be a `secret://` reference.
/// A plain value is accepted only as a one-time import path for existing
/// deployments; the inventory gate tracks every such variable.
pub fn resolve_config_secret(
    provider: &dyn SecretProvider,
    raw: &str,
) -> Result<SecretString, String> {
    let raw = raw.trim();
    if raw.starts_with(SECRET_REF_PREFIX) {
        provider.get(&SecretRef::parse(raw)?)
    } else if raw.is_empty() {
        Err("empty secret configuration value (fail-closed)".to_string())
    } else {
        Ok(SecretString::from(raw.to_string()))
    }
}

/// Reads `<VAR>_REF` (must be a reference) or `<VAR>` (reference or
/// legacy plain import value) for one inventoried variable.
pub fn env_secret(
    provider: &dyn SecretProvider,
    var: &str,
) -> Result<Option<SecretString>, String> {
    if let Ok(raw) = std::env::var(format!("{var}_REF")) {
        if !raw.trim().is_empty() {
            let reference = SecretRef::parse(raw.trim())
                .map_err(|_| format!("{var}_REF is not a valid secret reference"))?;
            return provider.get(&reference).map(Some);
        }
    }
    match std::env::var(var) {
        Ok(raw) if !raw.trim().is_empty() => resolve_config_secret(provider, &raw).map(Some),
        _ => Ok(None),
    }
}

/// Convenience for configuration read outside the main state (watcher
/// RPC URLs, sweeper relayer token): returns the plain value unchanged
/// when no reference is configured, and only then constructs the
/// encrypted provider from the environment to resolve a reference.
/// An unresolved reference is an error, never a silent plain fallback.
pub fn env_secret_or_plain(var: &str) -> Result<Option<String>, String> {
    let ref_var = format!("{var}_REF");
    let ref_value = std::env::var(&ref_var)
        .ok()
        .filter(|v| !v.trim().is_empty());
    let plain_value = std::env::var(var).ok().filter(|v| !v.trim().is_empty());
    let needs_provider = ref_value.is_some()
        || plain_value
            .as_deref()
            .is_some_and(|v| v.trim().starts_with(SECRET_REF_PREFIX));
    if !needs_provider {
        return Ok(plain_value.map(|v| v.trim().to_string()));
    }
    let provider = EncryptedFileSecretProvider::from_env()?;
    env_secret(&provider, var).map(|value| value.map(|v| v.expose_secret().to_string()))
}

/// Moves one legacy sealed database value into the provider: opens it
/// with the legacy master key, stores it encrypted, verifies read-back.
/// The caller wipes the database copy only after this succeeds.
pub fn migrate_legacy_sealed_value(
    provider: &dyn SecretProvider,
    name: &str,
    master_key: &[u8],
    sealed: &str,
) -> Result<(SecretRef, String), String> {
    let plain = crate::auth::open_secret(master_key, sealed).ok_or_else(|| {
        let reference = SecretRef::for_name(name).map_or_else(
            |_| "invalid secret reference".to_string(),
            |reference| reference.as_str().to_string(),
        );
        format!("legacy sealed secret for {reference} cannot be opened")
    })?;
    let (reference, fingerprint) = provider.put(name, &plain)?;
    provider.get_verified(&reference, &fingerprint)?;
    Ok((reference, fingerprint))
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
