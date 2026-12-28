//! Age X25519 envelope for the encrypted secret backup archive.
//! Feature-flagged behind `secret-backup-age` (default off); wired to
//! the `secret-backup-age` / `secret-restore-age` operator tools in
//! `main.rs`. No hand-rolled encryption/KDF/armor parsing: the `age`
//! crate (pinned `=0.11.1`, default features off) does the format.
//!
//! Boundary guarantees (fail-closed):
//!   - Identity file opened `O_NOFOLLOW` and checked on the open file
//!     descriptor (regular file, owner-only), never by path first, so
//!     there is no check-then-open race.
//!   - Output created with `create_new` + mode `0600`: an existing
//!     file or planted symlink is refused by the open itself, and
//!     permissions are verified/fixed on the descriptor, not by path.
//!   - Decrypted plaintext and the identity string live in
//!     `Zeroizing` buffers that are wiped on drop. Encryption takes a
//!     borrowed slice and makes no plaintext copy of its own; callers
//!     must hold plaintext in `Zeroizing` too.
//!   - Manifest carries ciphertext hash and counts only, no secrets.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use age::x25519;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// Largest identity file accepted (a bech32 key plus comments).
const MAX_IDENTITY_BYTES: u64 = 64 * 1024;
/// Largest age ciphertext accepted on restore.
const MAX_CIPHERTEXT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    ParseRecipient(String),
    Identity(String),
    Encryption(String),
    Decryption(String),
    OutputFile(String),
    InputFile(String),
    Config(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::ParseRecipient(msg) => write!(f, "recipient parse error: {msg}"),
            Error::Identity(msg) => write!(f, "identity error: {msg}"),
            Error::Encryption(msg) => write!(f, "encryption error: {msg}"),
            Error::Decryption(msg) => write!(f, "decryption error: {msg}"),
            Error::OutputFile(msg) => write!(f, "output file error: {msg}"),
            Error::InputFile(msg) => write!(f, "input file error: {msg}"),
            Error::Config(msg) => write!(f, "configuration error: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

/// Manifest of an encrypted backup, containing no secret values.
#[derive(Debug, Clone)]
pub struct BackupManifest {
    pub created_at: String,
    pub node_version: String,
    pub byte_count: usize,
    /// SHA-256 hex of the ciphertext (never a plaintext hash).
    pub ciphertext_sha256: String,
}

impl BackupManifest {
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

/// Encrypt plaintext bytes to an age X25519 recipient (`age1...`).
/// Borrows the plaintext; the caller owns zeroizing it.
pub fn encrypt_backup(data: &[u8], recipient_string: &str) -> Result<Vec<u8>, Error> {
    let recipient: x25519::Recipient = recipient_string
        .trim()
        .parse::<x25519::Recipient>()
        .map_err(|e| Error::ParseRecipient(e.to_string()))?;
    age::encrypt(&recipient, data).map_err(|e| Error::Encryption(format!("{e}")))
}

/// Decrypt age ciphertext with an X25519 identity string. The
/// plaintext is returned in a `Zeroizing` buffer wiped on drop.
/// Wrong identity and tampered ciphertext both fail closed.
pub fn decrypt_backup(data: &[u8], identity_string: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
    let identity: x25519::Identity = identity_string
        .trim()
        .parse::<x25519::Identity>()
        .map_err(|e| Error::Identity(e.to_string()))?;
    age::decrypt(&identity, data)
        .map(Zeroizing::new)
        .map_err(|e| Error::Decryption(format!("{e}")))
}

/// Open a file without following symlinks (Linux `O_NOFOLLOW`, the
/// same pattern as `secrets::read_owner_only_file`). All later checks
/// run on this descriptor, so a path swap after the open cannot
/// redirect the read.
fn open_no_follow(path: &Path) -> Result<fs::File, Error> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0o400_000); // O_NOFOLLOW
    }
    opts.open(path)
        .map_err(|_| Error::InputFile(format!("cannot open {}", path.display())))
}

fn check_regular_file(file: &fs::File, path: &Path, max_bytes: u64) -> Result<(), Error> {
    let meta = file
        .metadata()
        .map_err(|_| Error::InputFile(format!("cannot stat {}", path.display())))?;
    if !meta.is_file() || meta.len() > max_bytes {
        return Err(Error::InputFile(format!(
            "{} is not a regular file within the size limit (fail-closed)",
            path.display()
        )));
    }
    Ok(())
}

/// Read an age identity from an owner-only file. Symlinks, non-regular
/// files, and group/world-readable permissions are refused based on
/// the open descriptor. The identity is returned in a `Zeroizing`
/// buffer; the raw file contents buffer is wiped on drop too.
pub fn load_identity_from_file(path: &Path) -> Result<Zeroizing<String>, Error> {
    let mut file = open_no_follow(path)?;
    check_regular_file(&file, path, MAX_IDENTITY_BYTES)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = file
            .metadata()
            .map_err(|_| Error::InputFile(format!("cannot stat {}", path.display())))?;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(Error::InputFile(format!(
                "identity file {} is not owner-only (fail-closed)",
                path.display()
            )));
        }
    }
    let mut raw = Zeroizing::new(String::new());
    file.read_to_string(&mut raw)
        .map_err(|_| Error::InputFile(format!("cannot read {}", path.display())))?;
    Ok(Zeroizing::new(raw.trim().to_string()))
}

/// Read age ciphertext for restore: no symlink following, regular
/// file, size-capped. Ciphertext is not secret, so owner-only
/// permissions are not required here.
pub fn read_encrypted_backup(path: &Path) -> Result<Vec<u8>, Error> {
    let mut file = open_no_follow(path)?;
    check_regular_file(&file, path, MAX_CIPHERTEXT_BYTES)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|_| Error::InputFile(format!("cannot read {}", path.display())))?;
    Ok(bytes)
}

/// Write ciphertext to a new owner-only file. `create_new` makes the
/// open itself refuse an existing file or planted symlink (no
/// check-then-open race), mode `0600` is set at creation, and the
/// descriptor is re-checked (and fixed via the descriptor) before
/// any bytes are written. Never overwrites.
pub fn write_encrypted_backup(path: &Path, ciphertext: &[u8]) -> Result<(), Error> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).map_err(|_| {
        Error::OutputFile(format!(
            "cannot create {} (refusing to overwrite)",
            path.display()
        ))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = file.metadata().map_or(0o777, |m| m.permissions().mode());
        if mode & 0o077 != 0
            && file
                .set_permissions(fs::Permissions::from_mode(0o600))
                .is_err()
        {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(Error::OutputFile(format!(
                "cannot make {} owner-only (fail-closed)",
                path.display()
            )));
        }
    }
    if file.write_all(ciphertext).is_err() || file.sync_all().is_err() {
        drop(file);
        // We created this path exclusively above; removing the partial
        // ciphertext avoids a corrupt file looking like a backup.
        let _ = fs::remove_file(path);
        return Err(Error::OutputFile(format!(
            "cannot write {}",
            path.display()
        )));
    }
    Ok(())
}

/// Public recipient from `SECRET_BACKUP_AGE_RECIPIENT` (a public key,
/// safe as a plain environment value). Missing means fail closed.
pub fn recipient_from_env() -> Result<String, Error> {
    std::env::var("SECRET_BACKUP_AGE_RECIPIENT")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            Error::Config(
                "set SECRET_BACKUP_AGE_RECIPIENT to an age1... recipient (fail-closed)".to_string(),
            )
        })
}

/// Identity from the owner-only file named by
/// `SECRET_BACKUP_AGE_IDENTITY_FILE`. Never a plain environment value.
pub fn identity_from_env_file() -> Result<Zeroizing<String>, Error> {
    let path = std::env::var("SECRET_BACKUP_AGE_IDENTITY_FILE")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            Error::Config(
                "set SECRET_BACKUP_AGE_IDENTITY_FILE to an owner-only identity file (fail-closed)"
                    .to_string(),
            )
        })?;
    load_identity_from_file(Path::new(&path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use age::secrecy::ExposeSecret;
    use std::path::PathBuf;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "sweeproute-age-test-{}-{}",
                crate::auth::random_hex(4),
                crate::auth::random_hex(4)
            ));
            fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }
        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn keypair() -> (Zeroizing<String>, String) {
        let identity = x25519::Identity::generate();
        let recipient = identity.to_public().to_string();
        let secret = Zeroizing::new(identity.to_string().expose_secret().to_string());
        (secret, recipient)
    }

    #[test]
    fn encrypt_decrypt_round_trip() {
        let (identity, recipient) = keypair();
        let plaintext = Zeroizing::new(b"hello age backup world".to_vec());
        let ciphertext = encrypt_backup(&plaintext, &recipient).expect("encrypt");
        assert!(ciphertext.starts_with(b"age-encryption.org/v1\n->"));
        let decrypted = decrypt_backup(&ciphertext, &identity).expect("decrypt");
        assert_eq!(&decrypted[..], &plaintext[..]);
    }

    #[test]
    fn wrong_identity_and_tampered_ciphertext_refused() {
        let (identity, recipient) = keypair();
        let (other, _) = keypair();
        let ciphertext = encrypt_backup(b"secret data", &recipient).expect("encrypt");
        assert!(decrypt_backup(&ciphertext, &other).is_err());
        // Tamper with the correct identity: authentication must fail.
        let mut tampered = ciphertext.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(decrypt_backup(&tampered, &identity).is_err());
        assert!(decrypt_backup(&ciphertext, "not-a-key").is_err());
        assert!(encrypt_backup(b"x", "not-a-recipient").is_err());
    }

    #[test]
    fn manifest_has_no_secret_canary() {
        let (_, recipient) = keypair();
        let canary = b"CANARY-PLAINTEXT-VALUE";
        let ciphertext = encrypt_backup(canary, &recipient).expect("encrypt");
        let manifest = BackupManifest::new(env!("CARGO_PKG_VERSION"), canary.len(), &ciphertext);
        assert_eq!(manifest.ciphertext_sha256.len(), 64);
        assert_eq!(manifest.byte_count, canary.len());
        assert!(!manifest.ciphertext_sha256.contains("CANARY"));
        assert!(!manifest.created_at.contains("CANARY"));
    }

    #[cfg(unix)]
    #[test]
    fn write_refuses_symlink_and_overwrite_and_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new();
        let target = tmp.join("target");
        fs::write(&target, b"existing").expect("target");
        let link = tmp.join("link.age");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        assert!(write_encrypted_backup(&link, b"ciphertext").is_err());
        assert_eq!(fs::read(&target).expect("read target"), b"existing");

        let out = tmp.join("backup.age");
        write_encrypted_backup(&out, b"ciphertext").expect("write");
        assert!(write_encrypted_backup(&out, b"again").is_err());
        let mode = fs::metadata(&out).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(read_encrypted_backup(&out).expect("read"), b"ciphertext");
        assert!(read_encrypted_backup(&link).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn identity_file_permissions_and_symlink_refused() {
        use std::os::unix::fs::PermissionsExt;
        let (identity, _) = keypair();
        let tmp = TempDir::new();
        let path = tmp.join("identity.txt");
        fs::write(&path, &*identity).expect("write identity");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod 644");
        assert!(load_identity_from_file(&path).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod 600");
        let loaded = load_identity_from_file(&path).expect("load identity");
        assert_eq!(&*loaded, &*identity);
        let link = tmp.join("identity-link.txt");
        std::os::unix::fs::symlink(&path, &link).expect("symlink");
        assert!(load_identity_from_file(&link).is_err());
    }
}
