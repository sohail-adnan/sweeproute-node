//! Backup module: verifies operator database backups and alerts when
//! they go stale. Creating backups stays with `docker/backup.sh`
//! (atomic temp+rename, gzip check, SHA-256 sidecar); this module is
//! the in-binary proof that a fresh, intact backup actually exists,
//! so a silently failing backup cron is visible in the node itself.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tracing::{info, warn};

/// Default maximum backup age: 26 hours (daily cron plus slack).
pub const DEFAULT_BACKUP_MAX_AGE_SECS: u64 = 26 * 3600;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupStatus {
    pub directory: String,
    pub newest_file: Option<String>,
    pub newest_age_secs: Option<u64>,
    pub max_age_secs: u64,
    pub fresh: bool,
    /// Gzip magic present and SHA-256 sidecar matches the file bytes.
    pub verified: bool,
    pub detail: String,
}

pub fn backup_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("BACKUP_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir.trim());
        }
    }
    if let Ok(data) = std::env::var("DATA_DIR") {
        if !data.trim().is_empty() {
            return PathBuf::from(data.trim()).join("backups");
        }
    }
    PathBuf::from("backups")
}

pub fn backup_max_age_secs() -> u64 {
    crate::env_number_or("BACKUP_MAX_AGE_SECS", DEFAULT_BACKUP_MAX_AGE_SECS).clamp(3600, 7 * 86_400)
}

fn sha256_file(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let read = file.read(&mut buf).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Some(hex::encode(hasher.finalize()))
}

fn verify_backup_file(path: &Path) -> bool {
    // Gzip magic first: a truncated or plain-text dump is not a backup.
    let mut magic = [0u8; 2];
    let magic_ok = fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && magic == [0x1f, 0x8b];
    if !magic_ok {
        return false;
    }
    // The sidecar written by docker/backup.sh must match the bytes.
    let sidecar = PathBuf::from(format!("{}.sha256", path.display()));
    let Ok(expected) = fs::read_to_string(&sidecar) else {
        return false;
    };
    let expected = expected.split_whitespace().next().unwrap_or_default();
    sha256_file(path).is_some_and(|actual| actual.eq_ignore_ascii_case(expected))
}

/// Status of the newest `*.sql.gz` backup in `dir` at `now`.
pub fn backup_status(dir: &Path, max_age_secs: u64, now: SystemTime) -> BackupStatus {
    let mut newest: Option<(PathBuf, SystemTime)> = None;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_backup = path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(".sql.gz"));
            if !is_backup {
                continue;
            }
            if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
                if newest.as_ref().is_none_or(|(_, t)| modified > *t) {
                    newest = Some((path, modified));
                }
            }
        }
    }
    let Some((path, modified)) = newest else {
        return BackupStatus {
            directory: dir.display().to_string(),
            newest_file: None,
            newest_age_secs: None,
            max_age_secs,
            fresh: false,
            verified: false,
            detail: "no backup file found".to_string(),
        };
    };
    let age_secs = now.duration_since(modified).map_or(0, |d| d.as_secs());
    let fresh = age_secs <= max_age_secs;
    let verified = verify_backup_file(&path);
    let detail = match (fresh, verified) {
        (true, true) => "newest backup is fresh and verified".to_string(),
        (false, true) => "newest backup is stale".to_string(),
        (true, false) => "newest backup failed integrity verification".to_string(),
        (false, false) => "newest backup is stale and failed integrity verification".to_string(),
    };
    BackupStatus {
        directory: dir.display().to_string(),
        newest_file: path.file_name().map(|n| n.to_string_lossy().to_string()),
        newest_age_secs: Some(age_secs),
        max_age_secs,
        fresh,
        verified,
        detail,
    }
}

pub fn current_backup_status() -> BackupStatus {
    backup_status(&backup_dir(), backup_max_age_secs(), SystemTime::now())
}

/// Periodic backup check: a stale, missing or corrupt backup logs an
/// ALERT line every interval until fixed. Never blocks settlement.
pub async fn run_backup_loop(mut shutdown: watch::Receiver<bool>) {
    let check_secs: u64 = crate::env_number_or("BACKUP_CHECK_SECS", 3600).clamp(60, 86_400);
    info!(check_secs, "backup verification worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(check_secs));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let status = current_backup_status();
                if status.fresh && status.verified {
                    info!(file = status.newest_file.as_deref().unwrap_or_default(),
                          age_secs = status.newest_age_secs.unwrap_or_default(),
                          "backup verified fresh");
                } else {
                    warn!(detail = %status.detail,
                          age_secs = status.newest_age_secs.unwrap_or_default(),
                          "ALERT: database backup needs attention");
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("backup verification worker stopped");
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_backup(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(&[0x1f, 0x8b]).unwrap();
        file.write_all(body).unwrap();
        drop(file);
        let digest = sha256_file(&path).unwrap();
        fs::write(
            format!("{}.sha256", path.display()),
            format!("{digest}  {name}\n"),
        )
        .unwrap();
        path
    }

    #[test]
    fn backup_status_verified_fresh_tamper_and_missing() {
        let dir = std::env::temp_dir().join(format!(
            "sweeproute-backup-test-{}-{}",
            crate::auth::random_hex(4),
            crate::auth::random_hex(4)
        ));
        let _ = fs::remove_dir_all(&dir);
        let now = SystemTime::now();

        let missing = backup_status(&dir, 3600, now);
        assert!(!missing.fresh && !missing.verified);
        assert_eq!(missing.detail, "no backup file found");

        let path = write_backup(&dir, "sweeproute-1.sql.gz", b"dump-bytes");
        let ok = backup_status(&dir, 3600, now);
        assert!(ok.fresh && ok.verified, "{ok:?}");
        assert_eq!(ok.newest_file.as_deref(), Some("sweeproute-1.sql.gz"));

        // Stale: same file judged 2 hours later against a 1-hour cap.
        let stale = backup_status(&dir, 3600, now + Duration::from_secs(7200));
        assert!(!stale.fresh && stale.verified);

        // Tampered bytes no longer match the sidecar.
        fs::write(&path, [0x1f, 0x8b, b'x']).unwrap();
        let bad = backup_status(&dir, 3600, now);
        assert!(!bad.verified, "{bad:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}
