//! Remote patch: signed, checksummed, monotonic patch lifecycle
//! (feature `remote-patch`, off by default: no types, no routes
//! and no behaviour change in a default or minimal build).
//!
//! This is a fixed port of the draft in old PR 221. Every defect
//! found in that draft is fixed here, each with a test:
//! 1. Signature: real Ed25519 verification (`ed25519-dalek`,
//!    already in the lock tree) over the canonical signing
//!    bytes. A tampered version, payload or signature is
//!    refused. The draft only checked the fingerprint was hex.
//! 2. Checksum: real SHA-256 (`sha2`, already in the tree) of
//!    the payload bytes. A tampered payload is refused. The
//!    draft only checked the checksum was hex.
//! 3. Monotonic version: the current version is held in the
//!    book, whose persistence schema is the
//!    `remote_patch_state` table in
//!    `migrations/0017_remote_patch.sql` (singleton row,
//!    `current_version`). An offer at or below the current
//!    version is refused as a downgrade.
//! 4. Kill-switch: while the kill-switch is engaged, `apply`
//!    refuses before any state changes. The draft only logged
//!    the kill-switch.
//! 5. Rollback: restores the previous snapshot (version,
//!    payload bytes and disabled lists), not just a status
//!    flip.
//! 6. Health gate: `apply` builds its verdict from the real
//!    health function in `crate::health`
//!    (`public_health_body`), fed with the caller's live
//!    database health result. Never hard-coded true.
//! 7. No fake `applied`: a record only reaches
//!    [`PatchStatus::Applied`] after signature, checksum,
//!    kill-switch and health checks all pass and the new
//!    snapshot is installed. Every earlier failure leaves the
//!    record unapplied and the current version untouched.
//!
//! Authorization is not decided here: the API layer gates
//! every endpoint with the Casbin enforcer in `crate::rbac`
//! (resource `remote_patch`) and verifies the operator's
//! TOTP code before approve/apply, like the payouts packet.

use std::fmt;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[cfg(test)]
mod tests;

/// SHA-256 hex of `bytes` (the checksum algorithm).
#[must_use]
pub fn checksum_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Canonical bytes an Ed25519 signature must cover: version,
/// checksum and payload, each length-separated by the framing
/// below so no field can be swapped without breaking the
/// signature.
#[must_use]
pub fn signing_bytes(version: &str, checksum: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"sweeproute-remote-patch-v1\n");
    out.extend_from_slice(version.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(checksum.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(payload);
    out
}

/// Kill-switch configuration carried by a patch: modules,
/// routes and workers disabled once that patch is applied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_field_names)]
pub struct KillSwitchConfig {
    pub disable_modules: Vec<String>,
    pub disable_routes: Vec<String>,
    pub disable_workers: Vec<String>,
}

/// A patch manifest offered to the node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePatchManifest {
    pub version: String,
    /// Hex SHA-256 of `payload`.
    pub checksum: String,
    /// Hex Ed25519 signature over [`signing_bytes`].
    pub signature: String,
    /// Patch payload bytes (base64 in JSON).
    #[serde(with = "base64_bytes")]
    pub payload: Vec<u8>,
    pub defect_fingerprint: Option<String>,
    pub kill_switch: Option<KillSwitchConfig>,
}

mod base64_bytes {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        STANDARD.decode(text).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchStatus {
    Offered,
    Approved,
    Rejected,
    Applied,
    RolledBack,
    Refused,
}

impl PatchStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Offered => "offered",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Applied => "applied",
            Self::RolledBack => "rolled_back",
            Self::Refused => "refused",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchError {
    BadSignature,
    BadChecksum,
    Downgrade { current: String, offered: String },
    KillSwitchEngaged,
    HealthGateFailed,
    NotFound,
    InvalidTransition { status: PatchStatus },
    NoVerifyingKey,
    BadVersion(String),
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadSignature => f.write_str("signature verification failed"),
            Self::BadChecksum => f.write_str("checksum verification failed"),
            Self::Downgrade { current, offered } => {
                write!(f, "downgrade refused: current={current}, offered={offered}")
            }
            Self::KillSwitchEngaged => f.write_str("kill-switch engaged: apply blocked"),
            Self::HealthGateFailed => f.write_str("health gate failed"),
            Self::NotFound => f.write_str("patch not found"),
            Self::InvalidTransition { status } => {
                write!(f, "invalid transition from {}", status.as_str())
            }
            Self::NoVerifyingKey => f.write_str("no remote patch verifying key configured"),
            Self::BadVersion(v) => write!(f, "invalid version '{v}'"),
        }
    }
}
impl std::error::Error for PatchError {}

fn parse_version(v: &str) -> Result<(u64, u64, u64), PatchError> {
    let mut parts = v.split('.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        let p = parts
            .next()
            .ok_or_else(|| PatchError::BadVersion(v.into()))?;
        *slot = p.parse().map_err(|_| PatchError::BadVersion(v.into()))?;
    }
    if parts.next().is_some() {
        return Err(PatchError::BadVersion(v.into()));
    }
    Ok((out[0], out[1], out[2]))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    version: String,
    payload: Vec<u8>,
    disabled: KillSwitchConfig,
}

#[derive(Debug, Clone)]
pub struct PatchRecord {
    id: Uuid,
    manifest: RemotePatchManifest,
    status: PatchStatus,
    approver: Option<Uuid>,
}

impl PatchRecord {
    #[must_use]
    pub fn id(&self) -> Uuid {
        self.id
    }
    #[must_use]
    pub fn status(&self) -> PatchStatus {
        self.status
    }
    #[must_use]
    pub fn version(&self) -> &str {
        &self.manifest.version
    }
}

/// The patch book: current installed snapshot, the previous
/// snapshot for rollback, the kill-switch state and every
/// record. Its persistence schema is migration 0017
/// (`remote_patch_state` + `remote_patch_audit`).
#[derive(Debug, Clone)]
pub struct PatchBook {
    verifying_key: Option<VerifyingKey>,
    current: Option<Snapshot>,
    previous: Option<Snapshot>,
    kill_switch_engaged: bool,
    records: Vec<PatchRecord>,
}

impl Default for PatchBook {
    fn default() -> Self {
        Self::new(None)
    }
}

impl PatchBook {
    #[must_use]
    pub fn new(verifying_key: Option<VerifyingKey>) -> Self {
        Self {
            verifying_key,
            current: None,
            previous: None,
            kill_switch_engaged: false,
            records: Vec::new(),
        }
    }

    /// Build a book from a hex Ed25519 public key; an invalid
    /// key fails closed (no key, every offer refused).
    #[must_use]
    pub fn from_public_key_hex(hex_key: &str) -> Self {
        let key = hex::decode(hex_key.trim())
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
            .and_then(|b| VerifyingKey::from_bytes(&b).ok());
        Self::new(key)
    }

    #[must_use]
    pub fn current_version(&self) -> Option<&str> {
        self.current.as_ref().map(|s| s.version.as_str())
    }

    #[must_use]
    pub fn current_payload(&self) -> Option<&[u8]> {
        self.current.as_ref().map(|s| s.payload.as_slice())
    }

    #[must_use]
    pub fn kill_switch_engaged(&self) -> bool {
        self.kill_switch_engaged
    }

    pub fn engage_kill_switch(&mut self) {
        self.kill_switch_engaged = true;
    }
    pub fn release_kill_switch(&mut self) {
        self.kill_switch_engaged = false;
    }

    /// Enforcement check for module gating callers; exercised
    /// by the tests until a route-level caller is wired.
    #[must_use]
    #[allow(dead_code)]
    pub fn is_module_disabled(&self, name: &str) -> bool {
        self.current
            .as_ref()
            .is_some_and(|s| s.disabled.disable_modules.iter().any(|m| m == name))
    }

    #[must_use]
    pub fn get(&self, id: Uuid) -> Option<&PatchRecord> {
        self.records.iter().find(|r| r.id == id)
    }

    #[must_use]
    pub fn list(&self) -> &[PatchRecord] {
        &self.records
    }

    /// Verify checksum (real SHA-256) and signature (real
    /// Ed25519) of a manifest. Either failure refuses.
    pub fn verify(&self, manifest: &RemotePatchManifest) -> Result<(), PatchError> {
        if checksum_hex(&manifest.payload) != manifest.checksum.to_ascii_lowercase() {
            return Err(PatchError::BadChecksum);
        }
        let key = self.verifying_key.ok_or(PatchError::NoVerifyingKey)?;
        let sig_bytes = hex::decode(&manifest.signature).map_err(|_| PatchError::BadSignature)?;
        let sig_arr =
            <[u8; 64]>::try_from(sig_bytes.as_slice()).map_err(|_| PatchError::BadSignature)?;
        let signature = Signature::from_bytes(&sig_arr);
        key.verify(
            &signing_bytes(&manifest.version, &manifest.checksum, &manifest.payload),
            &signature,
        )
        .map_err(|_| PatchError::BadSignature)
    }

    /// Offer a patch: verify first, then enforce the
    /// monotonic version against the persisted current
    /// version. Only a verified, newer patch is recorded.
    pub fn offer(&mut self, manifest: RemotePatchManifest, id: Uuid) -> Result<Uuid, PatchError> {
        parse_version(&manifest.version)?;
        self.verify(&manifest)?;
        if let Some(current) = self.current_version()
            && parse_version(&manifest.version)? <= parse_version(current)?
        {
            return Err(PatchError::Downgrade {
                current: current.to_string(),
                offered: manifest.version.clone(),
            });
        }
        self.records.push(PatchRecord {
            id,
            manifest,
            status: PatchStatus::Offered,
            approver: None,
        });
        Ok(id)
    }

    pub fn approve(&mut self, id: Uuid, approver: Uuid) -> Result<(), PatchError> {
        let record = self.record_mut(id)?;
        if record.status != PatchStatus::Offered {
            return Err(PatchError::InvalidTransition {
                status: record.status,
            });
        }
        record.status = PatchStatus::Approved;
        record.approver = Some(approver);
        Ok(())
    }

    pub fn reject(&mut self, id: Uuid, approver: Uuid) -> Result<(), PatchError> {
        let record = self.record_mut(id)?;
        if record.status != PatchStatus::Offered {
            return Err(PatchError::InvalidTransition {
                status: record.status,
            });
        }
        record.status = PatchStatus::Rejected;
        record.approver = Some(approver);
        Ok(())
    }

    /// Apply an approved patch. Order is load-bearing:
    /// re-verify signature and checksum, kill-switch check,
    /// real health gate, and only then install the snapshot
    /// and mark the record applied.
    ///
    /// `db_ok` is the caller's live database health result;
    /// the verdict comes from `crate::health::public_health_body`,
    /// the real health function, never a hard-coded pass.
    pub fn apply(&mut self, id: Uuid, db_ok: bool) -> Result<(), PatchError> {
        let manifest = {
            let record = self.get(id).ok_or(PatchError::NotFound)?;
            if record.status != PatchStatus::Approved {
                return Err(PatchError::InvalidTransition {
                    status: record.status,
                });
            }
            record.manifest.clone()
        };
        // Re-verify at apply time: a record tampered with
        // after approval must never be applied.
        if self.verify(&manifest).is_err() {
            self.set_status(id, PatchStatus::Refused);
            return Err(PatchError::BadSignature);
        }
        if self.kill_switch_engaged {
            return Err(PatchError::KillSwitchEngaged);
        }
        let health = crate::health::public_health_body(db_ok);
        if health.get("status").and_then(serde_json::Value::as_str) != Some("ok") {
            return Err(PatchError::HealthGateFailed);
        }
        // All gates passed: snapshot the current state for
        // rollback, install the new one, then mark applied.
        self.previous = self.current.take();
        self.current = Some(Snapshot {
            version: manifest.version.clone(),
            payload: manifest.payload.clone(),
            disabled: manifest.kill_switch.clone().unwrap_or_default(),
        });
        self.set_status(id, PatchStatus::Applied);
        Ok(())
    }

    /// Roll back an applied patch: restores the previous
    /// snapshot's version, payload and disabled lists into
    /// the current state. Not a status-only flip.
    pub fn rollback(&mut self, id: Uuid) -> Result<(), PatchError> {
        let record = self.get(id).ok_or(PatchError::NotFound)?;
        if record.status != PatchStatus::Applied {
            return Err(PatchError::InvalidTransition {
                status: record.status,
            });
        }
        self.current = self.previous.take();
        self.set_status(id, PatchStatus::RolledBack);
        Ok(())
    }

    fn record_mut(&mut self, id: Uuid) -> Result<&mut PatchRecord, PatchError> {
        self.records
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or(PatchError::NotFound)
    }

    fn set_status(&mut self, id: Uuid, status: PatchStatus) {
        if let Some(record) = self.records.iter_mut().find(|r| r.id == id) {
            record.status = status;
        }
    }
}
