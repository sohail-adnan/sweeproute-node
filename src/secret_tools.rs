//! Age-envelope secret backup/restore tool (feature
//! `secret-backup-age`, default off), split out of `main.rs`
//! for the file line cap, following the `config::accessors`
//! split pattern. Called from `main`'s early CLI dispatch
//! exactly as before; values never print.

use crate::{age_backup, secrets};

/// Age-envelope secret backup/restore tool (feature
/// `secret-backup-age`, default off): restore needs both the
/// passphrase file and the age identity file. Values never print.
pub(super) fn run_age_secret_tool(
    provider: &secrets::FileSecretProvider,
    command: &str,
    path: &str,
) -> i32 {
    let passphrase = match secrets::backup_passphrase_from_env() {
        Ok(passphrase) => passphrase,
        Err(e) => {
            eprintln!("FATAL: {e}");
            return 1;
        }
    };
    if command == "secret-backup-age" {
        let recipient = match age_backup::recipient_from_env() {
            Ok(recipient) => recipient,
            Err(e) => {
                eprintln!("FATAL: {e}");
                return 1;
            }
        };
        match provider.export_encrypted_backup(&passphrase) {
            Ok(backup) => {
                let archive = zeroize::Zeroizing::new(backup.archive);
                let sealed =
                    age_backup::encrypt_backup(&archive, &recipient).and_then(|ciphertext| {
                        age_backup::write_encrypted_backup(std::path::Path::new(path), &ciphertext)
                            .map(|()| ciphertext)
                    });
                match sealed {
                    Ok(ciphertext) => {
                        let manifest = age_backup::BackupManifest::new(
                            env!("CARGO_PKG_VERSION"),
                            archive.len(),
                            &ciphertext,
                        );
                        println!(
                            "age secret backup written (created: {}, node: {}, bytes: {}, ciphertext sha256: {}, isolated bad entries: {})",
                            manifest.created_at,
                            manifest.node_version,
                            manifest.byte_count,
                            manifest.ciphertext_sha256,
                            backup.failed.join(",")
                        );
                        i32::from(!backup.failed.is_empty())
                    }
                    Err(e) => {
                        eprintln!("FATAL: {e}");
                        1
                    }
                }
            }
            Err(e) => {
                eprintln!("FATAL: {e}");
                1
            }
        }
    } else {
        let identity = match age_backup::identity_from_env_file() {
            Ok(identity) => identity,
            Err(e) => {
                eprintln!("FATAL: {e}");
                return 1;
            }
        };
        let archive = age_backup::read_encrypted_backup(std::path::Path::new(path))
            .and_then(|ciphertext| age_backup::decrypt_backup(&ciphertext, &identity));
        match archive {
            Ok(archive) => match provider.import_encrypted_backup(&archive, &passphrase) {
                Ok(outcome) => {
                    println!(
                        "age secret restore imported {} (isolated bad entries: {})",
                        outcome.imported,
                        outcome.failed.join(",")
                    );
                    i32::from(!outcome.failed.is_empty())
                }
                Err(e) => {
                    eprintln!("FATAL: {e}");
                    1
                }
            },
            Err(e) => {
                eprintln!("FATAL: {e}");
                1
            }
        }
    }
}
