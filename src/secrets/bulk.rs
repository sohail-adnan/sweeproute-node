//! Isolated bulk secret operations: one bad entry never blocks the
//! readable secrets, and bad entries are reported by name only.

#[allow(clippy::wildcard_imports)]
use super::*;

impl EncryptedFileSecretProvider {
    /// Valid secret names plus bad entry names (symlinks, invalid
    /// names, non-files). Bad entries are isolated and reported by
    /// name, never silently skipped and never read.
    pub(super) fn list_entries(&self) -> Result<(Vec<String>, Vec<String>), String> {
        check_secret_dir(&self.dir)?;
        let mut names = Vec::new();
        let mut bad = Vec::new();
        let entries = fs::read_dir(&self.dir)
            .map_err(|_| "secret directory unreadable (fail-closed)".to_string())?;
        for entry in entries {
            let entry =
                entry.map_err(|_| "secret directory unreadable (fail-closed)".to_string())?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue; // tmp files and dotfiles are not secrets
            }
            let is_file = entry
                .file_type()
                .is_ok_and(|t| t.is_file() && !t.is_symlink());
            if validate_secret_name(&name).is_err() || !is_file {
                bad.push(name);
            } else {
                names.push(name);
            }
        }
        names.sort();
        bad.sort();
        Ok((names, bad))
    }

    /// Names whose value is older than `max_age_secs` (unknown-age
    /// legacy entries count as due) plus unreadable names. Values are
    /// never returned.
    pub fn rotation_due(&self, now: u64, max_age_secs: u64) -> BulkOutcome {
        let mut outcome = BulkOutcome::default();
        let Ok((names, bad)) = self.list_entries() else {
            outcome.failed.push("<secret-directory>".to_string());
            return outcome;
        };
        outcome.failed.extend(bad);
        for name in names {
            let Ok(reference) = SecretRef::for_name(&name) else {
                outcome.failed.push(name);
                continue;
            };
            match self.metadata(&reference) {
                Ok(meta) => {
                    let due = meta
                        .created_unix
                        .is_none_or(|c| now.saturating_sub(c) >= max_age_secs)
                        || meta.expires_unix.is_some_and(|e| now >= e);
                    if due {
                        outcome.due.push(name);
                    }
                }
                Err(_) => outcome.failed.push(name),
            }
        }
        outcome
    }

    /// Re-encrypts every legacy plaintext file, isolating bad entries:
    /// good files migrate even if neighbours are corrupt/symlinked,
    /// then the bad names are reported in the error.
    pub fn migrate_plaintext_files(&self) -> Result<usize, String> {
        let (names, mut failed) = self.list_entries()?;
        let mut migrated = 0;
        for name in names {
            let reference = SecretRef::for_name(&name)?;
            match read_owner_only_file(&self.path_for(&reference)) {
                Ok(stored)
                    if !stored.starts_with(ENCRYPTED_PREFIX)
                        && !stored.starts_with(ENCRYPTED_PREFIX_V3) =>
                {
                    match self.read_entry(&reference) {
                        Ok(_) => migrated += 1,
                        Err(_) => failed.push(name),
                    }
                }
                Ok(stored) => {
                    // Encrypted entry must actually decrypt; a tampered
                    // neighbour is reported, not silently trusted.
                    if Self::decrypt_entry(&self.masters, &reference, &stored).is_none() {
                        failed.push(name);
                    }
                }
                Err(_) => failed.push(name),
            }
        }
        if failed.is_empty() {
            Ok(migrated)
        } else {
            Err(format!(
                "secret migration isolated bad entries (fail-closed): {}",
                failed.join(",")
            ))
        }
    }

    /// Re-encrypts every readable secret under the first (write) master
    /// key, preserving metadata, isolating bad entries by name.
    pub fn rotate_master_key_isolated(&self) -> BulkOutcome {
        let mut outcome = BulkOutcome::default();
        let Ok((names, bad)) = self.list_entries() else {
            outcome.failed.push("<secret-directory>".to_string());
            return outcome;
        };
        outcome.failed.extend(bad);
        for name in names {
            let Ok(reference) = SecretRef::for_name(&name) else {
                outcome.failed.push(name);
                continue;
            };
            let rotated = self.read_entry(&reference).and_then(|(value, meta)| {
                let fingerprint = fingerprint_of(value.expose_secret());
                self.store(&name, &value, meta)?;
                // Verify by fingerprint without expiry enforcement.
                let (back, _) = self.read_entry(&reference)?;
                if fingerprint_of(back.expose_secret()) == fingerprint {
                    Ok(())
                } else {
                    Err("fingerprint mismatch".to_string())
                }
            });
            match rotated {
                Ok(()) => outcome.rotated += 1,
                Err(_) => outcome.failed.push(name),
            }
        }
        outcome
    }

    pub fn rotate_master_key(&self) -> Result<usize, String> {
        let outcome = self.rotate_master_key_isolated();
        if outcome.failed.is_empty() {
            Ok(outcome.rotated)
        } else {
            Err(format!(
                "secret master-key rotation isolated bad entries (fail-closed): {}",
                outcome.failed.join(",")
            ))
        }
    }
}
