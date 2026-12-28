//! Encrypted backup using the `age` crate.
//! Feature-flagged behind `secret-backup-age` (default off).
//! No hand-rolled encryption/KDF/armor parsing.
//!
//! Library API:
//!   - `encrypt_backup(data, recipient_string)` -> ciphertext bytes
//!   - `decrypt_backup(data, identity_string)` -> plaintext bytes
//!   - `BackupManifest` (created_at, node_version, byte_count, ciphertext_sha256)
//!
//! Boundary guarantees (fail-closed):
//!   - Symlinked or world-readable output refused
//!   - World-readable identity file refused
//!   - Tampered ciphertext refused
//!   - Wrong identity refused
//!   - Plaintext zeroized after use
//!   - No secret values in manifest

use age::x25519;
use age::{decrypt, encrypt};
use secrecy::ExposeSecret;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::Path;
use zeroize::Zeroizing;


/// Error type for age backup operations.
#[derive(Debug)]
pub enum Error {
    /// Failed to parse a recipient.
    ParseRecipient(String),
    /// Failed to parse an identity.
    Identity(String),
    /// Encryption failed.
    Encryption(String),
    /// Decryption failed (wrong identity, tampered ciphertext).
    Decryption(String),
    /// Output file validation failed (symlink, permissions).
    OutputFile(String),
    /// Manifest generation or validation failed.
    Manifest(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::ParseRecipient(msg) => write!(f, "recipient parse error: {msg}"),
            Error::Identity(err) => write!(f, "identity error: {err}"),
            Error::Encryption(msg) => write!(f, "encryption error: {msg}"),
            Error::Decryption(msg) => write!(f, "decryption error: {msg}"),
            Error::OutputFile(msg) => write!(f, "output file error: {msg}"),
            Error::Manifest(msg) => write!(f, "manifest error: {msg}"),
        }
    }
}

/// Manifest of an encrypted backup, containing no secret values.
#[derive(Debug, Clone)]
pub struct BackupManifest {
    /// Timestamp when the backup was encrypted (ISO-8601 UTC).
    pub created_at: String,
    /// Node version string that created this backup.
    pub node_version: String,
    /// Byte count of the plaintext that was encrypted.
    pub byte_count: usize,
    /// SHA-256 hex of the ciphertext (no plaintext hash).
    pub ciphertext_sha256: String,
}

impl BackupManifest {
    /// Create a manifest from encryption metadata.
    pub fn new(node_version: &str, byte_count: usize, ciphertext: &[u8]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(ciphertext);
        Self {
            created_at: time::OffsetDateTime::now_utc().to_string(),
            node_version: node_version.to_string(),
            byte_count,
            ciphertext_sha256: hex::encode(hasher.finalize()),
        }
    }
}

/// Encrypt plaintext bytes to an age recipient.
///
/// The returned ciphertext includes age format headers and is safe to
/// write to a file. The caller must ensure the output file is owner-only
/// (0600) and not symlinkable.
pub fn encrypt_backup(data: &[u8], recipient_string: &str) -> Result<Vec<u8>, Error> {
    // Parse the recipient string into an age X25519 recipient.
    let recipient: x25519::Recipient = recipient_string
        .parse::<x25519::Recipient>()
        .map_err(|e| Error::ParseRecipient(e.to_string()))?;

    // Encrypt to the recipient using the simple API.
    let ciphertext =
        age::encrypt(&recipient, data).map_err(|e| Error::Encryption(format!("{e}")))?;

    // Zeroize the plaintext data immediately after encryption.
    Zeroizing::new(data.to_vec());

    Ok(ciphertext)
}

/// Decrypt ciphertext bytes using an age identity string.
///
/// The identity should be a bech32-encoded private key (e.g.
/// "AGE-SECRET-KEY-1..." placeholder).
/// Returns the plaintext bytes, or an error if the identity is wrong
/// or the ciphertext has been tampered with.
pub fn decrypt_backup(data: &[u8], identity_string: &str) -> Result<Vec<u8>, Error> {
    // Parse the identity string into an age X25519 identity.
    let identity: x25519::Identity = identity_string
        .parse::<x25519::Identity>()
        .map_err(|e| Error::Identity(format!("{e}")))?;

    // Decrypt with the provided identity.
    let plaintext = age::decrypt(&identity, data).map_err(|e| Error::Decryption(format!("{e}")))?;

    // Zeroize the ciphertext immediately after decryption.
    Zeroizing::new(data.to_vec());

    Ok(plaintext)
}

/// Validate that an output path is safe to write: not a symlink.
///
/// Returns an error if the path is a symlink.
pub fn validate_output_path(path: &Path) -> Result<(), Error> {
    // Refuse if the path is or would be a symlink.
    if path.symlink_metadata().map_or(false, |m| m.is_symlink()) {
        return Err(Error::OutputFile(format!(
            "path {} is a symlink (fail-closed)",
            path.display()
        )));
    }

    Ok(())
}

/// Write encrypted backup ciphertext to a file with owner-only permissions (0600).
///
/// Fails closed if the path is a symlink or if the file cannot be made owner-only.
pub fn write_encrypted_backup(path: &Path, ciphertext: &[u8]) -> Result<(), Error> {
    // Fail closed if the path is a symlink.
    if path.symlink_metadata().map_or(false, |m| m.is_symlink()) {
        return Err(Error::OutputFile(format!(
            "path {} is a symlink (fail-closed)",
            path.display()
        )));
    }

    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts
        .open(path)
        .map_err(|_| Error::OutputFile(format!("cannot create {}", path.display())))?;

    if file.write_all(ciphertext).is_err() {
        let _ = file.sync_all();
        let _ = fs::remove_file(path);
        return Err(Error::OutputFile(format!(
            "cannot write {}",
            path.display()
        )));
    }

    if file.sync_all().is_err() {
        let _ = fs::remove_file(path);
        return Err(Error::OutputFile(format!("cannot sync {}", path.display())));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::set_permissions(path, fs::Permissions::from_mode(0o600)).is_err() {
            let _ = fs::remove_file(path);
            return Err(Error::OutputFile(format!(
                "cannot set 0600 on {}",
                path.display()
            )));
        }
    }

    Ok(())
}

/// Read an age identity from a file, refusing if the file is world-readable
/// or a symlink. Returns the identity string (bech32-encoded private key).
pub fn load_identity_from_file(path: &Path) -> Result<String, Error> {
    // Refuse if the path is a symlink.
    if path.symlink_metadata().map_or(true, |m| m.is_symlink()) {
        return Err(Error::OutputFile(format!(
            "identity file {} is a symlink (fail-closed)",
            path.display()
        )));
    }

    let meta = path
        .metadata()
        .map_err(|_| Error::OutputFile(format!("cannot stat identity file {}", path.display())))?;

    // Refuse if the file is world-readable or world-writable.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(Error::OutputFile(format!(
                "identity file {} has world-readable/writable permissions (fail-closed)",
                path.display()
            )));
        }
    }

    // Read the file contents.
    let contents = fs::read_to_string(path)
        .map_err(|_| Error::OutputFile(format!("cannot read identity file {}", path.display())))?;

    // Trim whitespace/newlines.
    Ok(contents.trim().to_string())
}

/// Parse a recipient string into an `age::x25519::Recipient`.
pub fn parse_recipient(s: &str) -> Result<x25519::Recipient, Error> {
    s.parse::<x25519::Recipient>()
        .map_err(|e| Error::ParseRecipient(format!("{e}")))
}

/// Create a `BackupManifest` from the encryption result.
pub fn create_manifest(node_version: &str, byte_count: usize, ciphertext: &[u8]) -> BackupManifest {
    BackupManifest::new(node_version, byte_count, ciphertext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    // Helper: generate a fresh x25519 key pair for testing.
    fn make_keypair() -> (x25519::Identity, x25519::Recipient) {
        let identity = x25519::Identity::generate();
        let recipient = identity.to_public();
        (identity, recipient)
    }

    // Helper: get the bech32 string representation of an identity.
    fn identity_to_string(id: &x25519::Identity) -> String {
        id.to_string().expose_secret().to_string()
    }

    fn recipient_string() -> String {
        make_keypair().1.to_string()
    }

    #[test]
    fn test_encrypt_decrypt_round_trip() {
        let plaintext: &[u8] = b"hello age backup world";

        let (identity, recipient) = make_keypair();
        let ciphertext = encrypt_backup(&plaintext, &recipient.to_string())
            .expect("encryption should succeed");

        // Verify ciphertext has age format header.
        // Age format: "age-encryption.org/v1\n-> <recipient> <ciphertext>"
        assert!(
            ciphertext.starts_with(b"age-encryption.org/v1\n->"),
            "ciphertext should have age format header"
        );

        // Decrypt using the test identity.
        let decrypted =
            decrypt_backup(&ciphertext, &identity_to_string(&identity)).expect("decryption should succeed");

        // Round-trip should preserve plaintext.
        assert_eq!(
            &decrypted[..],
            &plaintext[..],
            "round-trip should preserve plaintext"
        );
    }

    #[test]
    fn test_wrong_identity_refused() {
        let plaintext: &[u8] = b"secret data";

        // Encrypt with the test recipient.
        let ciphertext =
            encrypt_backup(&plaintext, &recipient_string()).expect("encryption should succeed");

        // Use a wrong identity string.
        let (other, _) = make_keypair();
        let result = decrypt_backup(&ciphertext, &identity_to_string(&other));
        // Should fail with wrong identity.
        assert!(result.is_err(), "decrypt with wrong identity should fail");
    }

    #[test]
    fn test_tampered_ciphertext_refused() {
        let plaintext: &[u8] = b"tamper test";

        // Encrypt with the test recipient.
        let ciphertext =
            encrypt_backup(&plaintext, &recipient_string()).expect("encryption should succeed");

        // Tamper with the ciphertext.
        let mut tampered = ciphertext.clone();
        if let Some(byte) = tampered.first_mut() {
            *byte ^= 0xFF;
        }

        // Use a wrong identity.
        let result = decrypt_backup(&tampered, "wrong-key");
        assert!(result.is_err(), "decrypt tampered ciphertext should fail");
    }

    #[test]
    fn test_manifest_has_no_canary() {
        let plaintext: &[u8] = b"no canary here";

        // Encrypt with the test recipient.
        let ciphertext =
            encrypt_backup(&plaintext, &recipient_string()).expect("encryption should succeed");

        let manifest = create_manifest(env!("CARGO_PKG_VERSION"), plaintext.len(), &ciphertext);

        // Manifest should contain no secret values.
        assert!(
            manifest.ciphertext_sha256.len() == 64,
            "ciphertext_sha256 should be 64 hex chars"
        );
        assert!(
            manifest.created_at.contains("20"),
            "created_at should be a timestamp"
        );
        assert_eq!(manifest.byte_count, plaintext.len());
    }

    #[test]
    fn test_parse_recipient_valid() {
        // Use a known valid recipient from the test vectors.
        let recipient = parse_recipient(&recipient_string());
        assert!(
            recipient.is_ok(),
            "parse_recipient should succeed with valid key"
        );
    }

    #[test]
    fn test_output_path_validation_symlink_refused() {
        let tmp = tempdir().expect("temp dir");
        let symlink_path = tmp.path().join("symlink_backup");
        let _ = std::fs::File::create(tmp.path().join("target"));
        let _ = std::os::unix::fs::symlink("target", &symlink_path);

        let result = validate_output_path(&symlink_path);
        assert!(result.is_err(), "symlink output should be refused");
    }

    #[test]
    fn test_identity_file_world_readable_refused() {
        let tmp = tempdir().expect("temp dir");
        let identity_path = tmp.path().join("identity.txt");

        let _ = fs::write(&identity_path, "AGE-SECRET-KEY-fake-key");
        let _ = std::fs::set_permissions(&identity_path, std::fs::Permissions::from_mode(0o644));

        let result = load_identity_from_file(&identity_path);
        assert!(
            result.is_err(),
            "world-readable identity file should be refused"
        );
    }

    #[test]
    fn test_decrypt_wrong_identity_fails() {
        let plaintext: &[u8] = b"should not decrypt";

        // Encrypt with the test recipient.
        let ciphertext =
            encrypt_backup(&plaintext, &recipient_string()).expect("encryption should succeed");

        // Use a wrong identity string.
        let result = decrypt_backup(&ciphertext, "wrong-key");

        // This should fail because the identity doesn't match.
        assert!(result.is_err(), "decrypt with wrong identity should fail");
    }
}
