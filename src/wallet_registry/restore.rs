//! Restore constructor for the wallet registry: the boot
//! load in the database layer (migration 0032) rebuilds the
//! registry from its persisted parts through here. Kept in
//! its own file so the registry module stays under the
//! repository file-size cap.

use super::{FeePullRecord, FeeSweepAttempt, RegistryAuditEntry, WalletEntry, WalletRegistry};

impl WalletRegistry {
    /// Rebuild a registry from its persisted parts. The
    /// parts must be complete and in sequence order, exactly
    /// as stored: sequence numbers continue from each
    /// ledger's length, so a restored registry appends where
    /// the persisted one left off and never reissues a
    /// sequence number.
    #[must_use]
    pub fn from_parts(
        entries: Vec<WalletEntry>,
        audit: Vec<RegistryAuditEntry>,
        fee_pulls: Vec<FeePullRecord>,
        fee_sweep_attempts: Vec<FeeSweepAttempt>,
    ) -> Self {
        Self {
            entries: entries
                .into_iter()
                .map(|entry| (entry.id.clone(), entry))
                .collect(),
            audit,
            fee_pulls,
            fee_sweep_attempts,
        }
    }
}
