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
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(feature = "encrypted-file-secrets")]
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    Key, XChaCha20Poly1305, XNonce,
};
#[cfg(feature = "encrypted-file-secrets")]
use hmac::{Hmac, Mac};
#[cfg(feature = "encrypted-file-secrets")]
use rand_core::{OsRng, RngCore};
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub const SECRET_REF_PREFIX: &str = "secret://file/";
const ENCRYPTED_PREFIX: &str = "enc:v2:";
const ENCRYPTED_PREFIX_V3: &str = "enc:v3:";
#[cfg(feature = "encrypted-file-secrets")]
const BACKUP_PREFIX: &str = "SRBK1:";
const MAX_SECRET_FILE_BYTES: u64 = 1_048_576;

/// Authenticated per-secret metadata (inside the v3 ciphertext, so it
/// cannot be edited without the master key). `None` created = legacy
/// v2/plaintext entry of unknown age, which counts as rotation-due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SecretMetadata {
    pub created_unix: Option<u64>,
    pub expires_unix: Option<u64>,
}

/// Outcome of an isolated bulk operation: good secrets are processed
/// even when neighbours are bad; bad entries are named, never valued.
#[derive(Debug, Default)]
pub struct BulkOutcome {
    pub rotated: usize,
    pub imported: usize,
    pub due: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Debug)]
pub struct EncryptedBackup {
    pub archive: Vec<u8>,
    pub failed: Vec<String>,
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Provider selection (`SECRET_PROVIDER`): only the compiled-in
/// encrypted-file provider may be selected. Runtime configuration can
/// never enable an absent provider (plaintext/vault/kms/unknown), and
/// naming the encrypted provider in a build without its Cargo feature
/// fails closed instead of silently falling back.
pub fn validate_provider_selection(selection: Option<&str>) -> Result<(), String> {
    match selection.map(str::trim) {
        None => Ok(()),
        Some("openbao") => {
            if cfg!(feature = "secret-openbao") {
                Ok(())
            } else {
                Err(
                    "SECRET_PROVIDER=openbao but that provider was not compiled in (fail-closed)"
                        .to_string(),
                )
            }
        }
        Some("encrypted-file") => {
            if cfg!(feature = "encrypted-file-secrets") {
                Ok(())
            } else {
                Err("SECRET_PROVIDER=encrypted-file but that provider was not compiled in (fail-closed)".to_string())
            }
        }
        Some(_) => Err(
            "SECRET_PROVIDER names a provider that is not compiled in (fail-closed)".to_string(),
        ),
    }
}
mod provider_select;

pub use provider_select::{provider_canary, SelectedSecretProvider};

/// Builds the one live provider from the `SECRET_PROVIDER`
/// environment selection; see `provider_select::provider_from_selection`.
///
/// Bootstrap read: the provider selection cannot come from the
/// central config snapshot, because the provider is what resolves
/// the snapshot's secret references. This module's remaining
/// environment reads are the same kind of bootstrap — the master
/// key import (`master_from_named_env`) and the by-name secret
/// resolver (`env_secret`, `env_secret_or_plain`) — and the
/// `env_centralization_gate` test names every one of them.
pub fn provider_from_env() -> Result<SelectedSecretProvider, String> {
    provider_select::provider_from_selection(crate::config::settings().secret_provider())
}

#[cfg(feature = "encrypted-file-secrets")]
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

    fn exists(&self, reference: &SecretRef) -> bool {
        self.get(reference).is_ok()
    }

    /// Lists valid secret names and any bad/unreadable entry names (never values).
    fn list_entries(&self) -> Result<(Vec<String>, Vec<String>), String> {
        Err("secret listing is not supported by this provider".to_string())
    }

    /// Reads authenticated metadata (created/expires timestamps) for one secret, never its value.
    fn metadata(&self, _reference: &SecretRef) -> Result<SecretMetadata, String> {
        Ok(SecretMetadata::default())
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

/// Opens a regular file without following a symlink (Linux
/// `O_NOFOLLOW`), requiring owner-only permissions. Used for secret
/// files, master-key files and backup passphrase files so a planted
/// symlink or a world-readable file fails closed instead of being read.
fn read_owner_only_file(path: &Path) -> Result<String, String> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o400_000); // O_NOFOLLOW
    }
    let mut file = opts.open(path).map_err(|_| "unreadable".to_string())?;
    let meta = file.metadata().map_err(|_| "unreadable".to_string())?;
    if !meta.is_file() || meta.len() > MAX_SECRET_FILE_BYTES {
        return Err("not a regular file".to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err("permissions are not owner-only".to_string());
        }
    }
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|_| "unreadable".to_string())?;
    Ok(text)
}

fn check_secret_dir(dir: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(dir)
        .map_err(|e| format!("cannot stat secret directory {}: {e}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!(
            "secret directory {} is a symlink or not a directory (fail-closed)",
            dir.display()
        ));
    }
    Ok(())
}

fn open_secret_dir(dir: &Path) -> Result<PathBuf, String> {
    let dir = dir.to_path_buf();
    // Refuse a pre-planted symlink before create/chmod can follow it.
    if dir.symlink_metadata().is_ok() {
        check_secret_dir(&dir)?;
    }
    fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create secret directory {}: {e}", dir.display()))?;
    check_secret_dir(&dir)?;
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
    master_from_named_env("SECRET_MASTER_KEY_FILE", "SECRET_MASTER_KEY")
}

fn master_from_named_env(file_var: &str, value_var: &str) -> Result<SecretString, String> {
    let settings = crate::config::settings();
    master_from_named_values(
        file_var,
        value_var,
        settings.env_value(file_var),
        settings.env_value(value_var),
    )
}

fn master_from_named_values(
    file_var: &str,
    value_var: &str,
    file_path: Option<String>,
    direct_value: Option<String>,
) -> Result<SecretString, String> {
    if let Some(path) = file_path {
        let path = path.trim();
        if !path.is_empty() {
            let value = read_owner_only_file(Path::new(path)).map_err(|_| {
                "SECRET_MASTER_KEY_FILE unreadable, symlinked or not owner-only (fail-closed)"
                    .to_string()
            })?;
            return Ok(SecretString::from(value.trim().to_string()));
        }
    }
    match direct_value {
        Some(value) if !value.trim().is_empty() => Ok(SecretString::from(value)),
        _ => Err(format!(
            "no secret master key: set {file_var} or {value_var} (fail-closed)"
        )),
    }
}

/// Default secret directory: the central `SECRET_DIR` setting,
/// else `DATA_DIR/secrets`, else `./secrets`. One definition for
/// every caller.
pub fn default_secret_dir() -> PathBuf {
    let settings = crate::config::settings();
    if let Some(dir) = &settings.secret_dir {
        return PathBuf::from(dir);
    }
    if let Some(data) = &settings.data_dir {
        return PathBuf::from(data).join("secrets");
    }
    PathBuf::from("secrets")
}

impl EncryptedFileSecretProvider {
    /// Opens the provider from the default directory and env master key.
    /// When an old master key is also configured
    /// (`SECRET_MASTER_KEY_OLD_FILE` / `SECRET_MASTER_KEY_OLD`), every
    /// secret is re-encrypted under the new key at startup and the old
    /// key can then be removed from the environment.
    pub fn from_env() -> Result<Self, String> {
        let settings = crate::config::settings();
        validate_provider_selection(settings.secret_provider())?;
        let dir = default_secret_dir();
        let new_master = master_from_env()?;
        let old_configured = ["SECRET_MASTER_KEY_OLD_FILE", "SECRET_MASTER_KEY_OLD"]
            .iter()
            .any(|var| {
                settings
                    .env_value(var)
                    .is_some_and(|v| !v.trim().is_empty())
            });
        if !old_configured {
            return Self::with_master_key(dir, &new_master);
        }
        let old_master =
            master_from_named_env("SECRET_MASTER_KEY_OLD_FILE", "SECRET_MASTER_KEY_OLD")?;
        let rotating = Self::with_master_keys(&dir, &[new_master.clone(), old_master])?;
        let count = rotating.rotate_master_key()?;
        tracing::info!(
            count,
            "secret master key rotated; remove SECRET_MASTER_KEY_OLD from the environment"
        );
        Self::with_master_key(dir, &new_master)
    }

    pub fn with_master_key(dir: impl AsRef<Path>, master: &SecretString) -> Result<Self, String> {
        Self::with_master_keys(dir, std::slice::from_ref(master))
    }

    /// Rotation window: first key writes, every key reads.
    pub fn with_master_keys(
        dir: impl AsRef<Path>,
        masters: &[SecretString],
    ) -> Result<Self, String> {
        if !cfg!(feature = "encrypted-file-secrets") {
            return Err(
                "encrypted-file secret provider was not compiled in (fail-closed)".to_string(),
            );
        }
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

    #[cfg(feature = "encrypted-file-secrets")]
    fn cipher(master: &[u8]) -> XChaCha20Poly1305 {
        let derived = if let Ok(mut mac) = <Hmac<Sha256> as Mac>::new_from_slice(master) {
            mac.update(MASTER_KEY_LABEL);
            Zeroizing::new(<[u8; 32]>::from(mac.finalize().into_bytes()))
        } else {
            let mut hasher = Sha256::new();
            hasher.update(master);
            hasher.update(MASTER_KEY_LABEL);
            Zeroizing::new(<[u8; 32]>::from(hasher.finalize()))
        };
        XChaCha20Poly1305::new(Key::from_slice(&*derived))
    }

    fn encrypt_entry(
        &self,
        reference: &SecretRef,
        value: &SecretString,
        meta: SecretMetadata,
    ) -> Result<String, String> {
        #[cfg(not(feature = "encrypted-file-secrets"))]
        {
            let _ = (reference, value, meta);
            Err("encrypted-file secret provider was not compiled in (fail-closed)".to_string())
        }
        #[cfg(feature = "encrypted-file-secrets")]
        {
            // v3 plaintext: authenticated metadata header, then value.
            let plain = format!(
                "v3\n{}\n{}\n{}",
                meta.created_unix.unwrap_or(0),
                meta.expires_unix.unwrap_or(0),
                value.expose_secret()
            );
            let mut nonce = [0u8; 24];
            OsRng.fill_bytes(&mut nonce);
            let ciphertext = Self::cipher(&self.masters[0])
                .encrypt(
                    XNonce::from_slice(&nonce),
                    Payload {
                        msg: plain.as_bytes(),
                        aad: reference.as_str().as_bytes(),
                    },
                )
                .map_err(|_| format!("cannot encrypt secret {}", reference.as_str()))?;
            Ok(format!(
                "{ENCRYPTED_PREFIX_V3}{}:{}",
                hex::encode(nonce),
                hex::encode(ciphertext)
            ))
        }
    }

    /// Decrypts one stored entry with the given masters. Legacy v2
    /// entries carry no metadata (unknown age, no expiry).
    fn decrypt_entry(
        masters: &[Zeroizing<Vec<u8>>],
        reference: &SecretRef,
        stored: &str,
    ) -> Option<(SecretString, SecretMetadata)> {
        #[cfg(not(feature = "encrypted-file-secrets"))]
        {
            let _ = (masters, reference, stored);
            None
        }
        #[cfg(feature = "encrypted-file-secrets")]
        {
            let (prefix, v3) = if stored.starts_with(ENCRYPTED_PREFIX_V3) {
                (ENCRYPTED_PREFIX_V3, true)
            } else {
                (ENCRYPTED_PREFIX, false)
            };
            let rest = stored.strip_prefix(prefix)?;
            let (nonce_hex, ct_hex) = rest.split_once(':')?;
            let nonce = hex::decode(nonce_hex).ok()?;
            let ciphertext = hex::decode(ct_hex).ok()?;
            if nonce.len() != 24 {
                return None;
            }
            for master in masters {
                if let Ok(plain) = Self::cipher(master).decrypt(
                    XNonce::from_slice(&nonce),
                    Payload {
                        msg: &ciphertext,
                        aad: reference.as_str().as_bytes(),
                    },
                ) {
                    let plain = Zeroizing::new(plain);
                    let text = String::from_utf8(plain.to_vec()).ok()?;
                    if !v3 {
                        return Some((SecretString::from(text), SecretMetadata::default()));
                    }
                    let mut parts = text.splitn(4, '\n');
                    if parts.next() != Some("v3") {
                        return None;
                    }
                    let created: u64 = parts.next()?.parse().ok()?;
                    let expires: u64 = parts.next()?.parse().ok()?;
                    let value = parts.next()?;
                    return Some((
                        SecretString::from(value.to_string()),
                        SecretMetadata {
                            created_unix: (created > 0).then_some(created),
                            expires_unix: (expires > 0).then_some(expires),
                        },
                    ));
                }
            }
            None
        }
    }

    fn write_file(&self, reference: &SecretRef, contents: &str) -> Result<(), String> {
        check_secret_dir(&self.dir)?;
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
        // rename replaces a planted symlink itself, never its target.
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(format!("cannot store secret {}", reference.as_str()));
        }
        if let Ok(dir_file) = fs::File::open(&self.dir) {
            let _ = dir_file.sync_all();
        }
        Ok(())
    }

    fn store(
        &self,
        name: &str,
        value: &SecretString,
        meta: SecretMetadata,
    ) -> Result<(SecretRef, String), String> {
        let reference = SecretRef::for_name(name)?;
        if value.expose_secret().is_empty() {
            return Err(format!(
                "secret {} is empty (fail-closed)",
                reference.as_str()
            ));
        }
        let stored = self.encrypt_entry(&reference, value, meta)?;
        self.write_file(&reference, &stored)?;
        Ok((reference, fingerprint_of(value.expose_secret())))
    }

    /// Stores a value with an optional expiry. Expired secrets fail
    /// closed on read; metadata is authenticated inside the ciphertext.
    pub fn put_with_expiry(
        &self,
        name: &str,
        value: &SecretString,
        expires_unix: Option<u64>,
    ) -> Result<(SecretRef, String), String> {
        let created = now_unix();
        if expires_unix.is_some_and(|e| e <= created) {
            return Err("secret expiry is in the past (fail-closed)".to_string());
        }
        self.store(
            name,
            value,
            SecretMetadata {
                created_unix: Some(created),
                expires_unix,
            },
        )
    }

    /// Reads one entry without expiry enforcement (rotation/backup/
    /// metadata paths). Legacy plaintext is upgraded in place first.
    fn read_entry(&self, reference: &SecretRef) -> Result<(SecretString, SecretMetadata), String> {
        check_secret_dir(&self.dir)?;
        let stored = read_owner_only_file(&self.path_for(reference)).map_err(|_| {
            format!(
                "secret {} unavailable, symlinked or not owner-only (fail-closed)",
                reference.as_str()
            )
        })?;
        if stored.is_empty() {
            return Err(format!(
                "secret {} is empty (fail-closed)",
                reference.as_str()
            ));
        }
        if stored.starts_with(ENCRYPTED_PREFIX) || stored.starts_with(ENCRYPTED_PREFIX_V3) {
            return Self::decrypt_entry(&self.masters, reference, &stored).ok_or_else(|| {
                format!(
                    "secret {} cannot be decrypted (wrong master key or tampered, fail-closed)",
                    reference.as_str()
                )
            });
        }
        // Legacy plaintext: upgrade in place before returning the value.
        let value = SecretString::from(stored);
        let meta = SecretMetadata {
            created_unix: Some(now_unix()),
            expires_unix: None,
        };
        self.store(reference.name(), &value, meta)?;
        Ok((value, meta))
    }

    fn fetch_at(&self, reference: &SecretRef, now: u64) -> Result<SecretString, String> {
        let (value, meta) = self.read_entry(reference)?;
        if meta.expires_unix.is_some_and(|e| now >= e) {
            return Err(format!(
                "secret {} expired (fail-closed; rotate the value)",
                reference.as_str()
            ));
        }
        Ok(value)
    }

    #[cfg(test)]
    pub fn get_at(&self, reference: &SecretRef, now: u64) -> Result<SecretString, String> {
        self.fetch_at(reference, now)
    }

    fn fetch(&self, reference: &SecretRef) -> Result<SecretString, String> {
        self.fetch_at(reference, now_unix())
    }

    /// Metadata only; never returns or logs the value.
    pub fn metadata(&self, reference: &SecretRef) -> Result<SecretMetadata, String> {
        self.read_entry(reference).map(|(_, meta)| meta)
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
        self.put_with_expiry(name, value, None)
    }
    fn get(&self, reference: &SecretRef) -> Result<SecretString, String> {
        self.fetch(reference)
    }
    fn delete(&self, reference: &SecretRef) -> Result<(), String> {
        if check_secret_dir(&self.dir).is_err() {
            return Err(format!("cannot delete secret {}", reference.as_str()));
        }
        // remove_file unlinks a symlink itself; it never follows it.
        match fs::remove_file(self.path_for(reference)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(format!("cannot delete secret {}", reference.as_str())),
        }
    }
    fn list_entries(&self) -> Result<(Vec<String>, Vec<String>), String> {
        EncryptedFileSecretProvider::list_entries(self)
    }
    fn metadata(&self, reference: &SecretRef) -> Result<SecretMetadata, String> {
        EncryptedFileSecretProvider::metadata(self, reference)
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
    let settings = crate::config::settings();
    if let Some(raw) = settings.env_ref_value(var) {
        let reference = SecretRef::parse(raw.trim())
            .map_err(|_| format!("{var}_REF is not a valid secret reference"))?;
        return provider.get(&reference).map(Some);
    }
    match settings.env_value(var) {
        Some(raw) if !raw.trim().is_empty() => resolve_config_secret(provider, &raw).map(Some),
        _ => Ok(None),
    }
}

/// Convenience for configuration read outside the main state (watcher
/// RPC URLs, sweeper relayer token): returns the plain value unchanged
/// when no reference is configured, and only then constructs the
/// encrypted provider from the environment to resolve a reference.
/// An unresolved reference is an error, never a silent plain fallback.
pub fn env_secret_or_plain(var: &str) -> Result<Option<String>, String> {
    let settings = crate::config::settings();
    let ref_value = settings.env_ref_value(var);
    let plain_value = settings.env_value(var).filter(|v| !v.trim().is_empty());
    let needs_provider = ref_value.is_some()
        || plain_value
            .as_deref()
            .is_some_and(|v| v.trim().starts_with(SECRET_REF_PREFIX));
    if !needs_provider {
        return Ok(plain_value.map(|v| v.trim().to_string()));
    }
    let provider = provider_from_env()?;
    env_secret(provider.as_provider(), var)
        .map(|value| value.map(|v| v.expose_secret().to_string()))
}

mod backup;
mod bulk;

pub use backup::backup_passphrase_from_env;

#[cfg(test)]
mod tests;
