//! C30 platform collector change adapter: operator
//! limits from environment, persisted policy state and the
//! append-only audit file around the pure policy in
//! `sweeproute_core::signedconfig::collector` (CORE-18). Every
//! verification, notice, cap, veto and locking decision stays in
//! core; this module only owns IO. The node holds no signing key:
//! the signed change names its key by secret manager reference only.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sweeproute_core::evm::{format_eip55, parse_address};
use sweeproute_core::signedconfig::collector::{
    CollectorAuditEntry, CollectorAuditKind, CollectorError, CollectorPolicy, CollectorTarget,
    LockedCollector, OperatorCollectorLimits,
};
use sweeproute_core::signedconfig::wire::WireCollectorChange;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedChain {
    chain_id: u64,
    current_factory: String,
    current_collector: String,
    current_epoch: u64,
    highest_epoch: u64,
    pending: Option<WireCollectorChange>,
}

/// Operator limits from the node environment. These are the
/// operator's own caps, notice and veto; a signed change can never
/// widen them. Invalid values fail closed.
pub fn limits_from_env() -> Result<OperatorCollectorLimits, String> {
    let mut limits = OperatorCollectorLimits::default();
    if let Some(raw) = crate::env_non_empty("OPERATOR_MAX_PLATFORM_FLAT_MICROS") {
        limits.max_flat_micros = raw
            .parse()
            .map_err(|_| "OPERATOR_MAX_PLATFORM_FLAT_MICROS is not a number".to_string())?;
    }
    if let Some(raw) = crate::env_non_empty("OPERATOR_MAX_PLATFORM_BPS") {
        limits.max_platform_bps = raw
            .parse()
            .map_err(|_| "OPERATOR_MAX_PLATFORM_BPS is not a number".to_string())?;
    }
    if let Some(raw) = crate::env_non_empty("OPERATOR_COLLECTOR_MIN_NOTICE_SECS") {
        limits.min_notice_secs = raw
            .parse()
            .map_err(|_| "OPERATOR_COLLECTOR_MIN_NOTICE_SECS is not a number".to_string())?;
    }
    if let Some(raw) = crate::env_non_empty("OPERATOR_COLLECTOR_VETO") {
        limits.veto_allowed = match raw.as_str() {
            "true" => true,
            "false" => false,
            _ => return Err("OPERATOR_COLLECTOR_VETO must be true or false".to_string()),
        };
    }
    Ok(limits)
}

/// Per-chain collector policies plus their persisted state and
/// append-only audit file, beside the signed-config cache.
pub struct CollectorGate {
    policies: HashMap<u64, CollectorPolicy>,
    state_path: PathBuf,
    audit_path: PathBuf,
}

#[cfg_attr(not(feature = "config-sync"), allow(dead_code))]
impl CollectorGate {
    /// Builds policies from the operator's pinned factory/collector
    /// pairs, restoring persisted state when it exists so a restart
    /// cannot replay an old or vetoed change or lose a pending one.
    pub fn new(
        operator_id: &str,
        targets: &[(u64, [u8; 20], [u8; 20])],
        limits: OperatorCollectorLimits,
        cache_path: &Path,
    ) -> Result<Self, String> {
        let dir = cache_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let state_path = dir.join("platform-collector-state.json");
        let audit_path = dir.join("platform-collector-audit.jsonl");
        let persisted: Vec<PersistedChain> = match std::fs::read(&state_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("platform collector state corrupt (fail-closed): {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("platform collector state unreadable: {e}")),
        };
        let mut policies = HashMap::new();
        for &(chain_id, factory, collector) in targets {
            let policy = match persisted.iter().find(|p| p.chain_id == chain_id) {
                Some(saved) => {
                    let current = CollectorTarget {
                        factory: parse_address(&saved.current_factory)
                            .map_err(|e| e.to_string())?,
                        collector: parse_address(&saved.current_collector)
                            .map_err(|e| e.to_string())?,
                    };
                    let pending = saved
                        .pending
                        .as_ref()
                        .map(WireCollectorChange::to_change)
                        .transpose()?;
                    CollectorPolicy::restore(
                        operator_id,
                        chain_id,
                        current,
                        saved.current_epoch,
                        saved.highest_epoch,
                        pending,
                        limits,
                    )
                }
                None => CollectorPolicy::new(
                    operator_id,
                    chain_id,
                    CollectorTarget { factory, collector },
                    limits,
                ),
            };
            policies.insert(chain_id, policy);
        }
        Ok(Self {
            policies,
            state_path,
            audit_path,
        })
    }

    fn persist(&self) -> Result<(), String> {
        let saved: Vec<PersistedChain> = self
            .policies
            .iter()
            .map(|(&chain_id, policy)| PersistedChain {
                chain_id,
                current_factory: format_eip55(&policy.current().factory),
                current_collector: format_eip55(&policy.current().collector),
                current_epoch: policy.current_epoch(),
                highest_epoch: policy.highest_epoch(),
                pending: policy.pending().map(WireCollectorChange::from_change),
            })
            .collect();
        let bytes = serde_json::to_vec(&saved)
            .map_err(|e| format!("cannot serialize collector state: {e}"))?;
        if let Some(dir) = self.state_path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create collector state directory: {e}"))?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&self.state_path)
            .map_err(|e| format!("cannot write collector state: {e}"))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("cannot write collector state: {e}"))
    }

    fn append_audit(&self, entries: &[CollectorAuditEntry]) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        if let Some(dir) = self.audit_path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create collector audit directory: {e}"))?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&self.audit_path)
            .map_err(|e| format!("cannot open collector audit log: {e}"))?;
        for entry in entries {
            let kind = match entry.kind {
                CollectorAuditKind::Proposed => "proposed",
                CollectorAuditKind::Vetoed => "vetoed",
                CollectorAuditKind::Activated => "activated",
            };
            let line = serde_json::json!({
                "kind": kind,
                "operatorId": entry.operator_id,
                "chainId": entry.chain_id,
                "epoch": entry.epoch,
                "at": entry.at,
                "oldFactory": format_eip55(&entry.old_target.factory),
                "oldCollector": format_eip55(&entry.old_target.collector),
                "newFactory": format_eip55(&entry.new_target.factory),
                "newCollector": format_eip55(&entry.new_target.collector),
                "requestedBy": entry.requested_by,
                "secondApprover": entry.second_approver,
                "vetoedBy": entry.vetoed_by,
                "signingKeyRef": entry.signing_key_ref,
            });
            writeln!(file, "{line}")
                .map_err(|e| format!("cannot append collector audit log: {e}"))?;
        }
        file.sync_all()
            .map_err(|e| format!("cannot sync collector audit log: {e}"))
    }

    /// Verifies a signed change into its notice period. Rejection
    /// changes nothing and writes no audit entry.
    pub fn propose(
        &mut self,
        wire: &WireCollectorChange,
        pinned: &dyn Fn(&str) -> Option<[u8; 32]>,
        now: u64,
    ) -> Result<(), String> {
        let (change, sig) = wire.decode()?;
        let policy = self.policies.get_mut(&change.chain_id).ok_or_else(|| {
            format!(
                "no collector target configured for chain {}",
                change.chain_id
            )
        })?;
        let before = policy.audit_log().len();
        policy
            .propose(change, &sig, pinned, now)
            .map_err(collector_error_name)?;
        let entries: Vec<_> = policy.audit_log()[before..].to_vec();
        self.append_audit(&entries)?;
        self.persist()
    }

    /// Operator veto during the notice period.
    pub fn veto(
        &mut self,
        chain_id: u64,
        epoch: u64,
        vetoed_by: &str,
        now: u64,
    ) -> Result<(), String> {
        let policy = self
            .policies
            .get_mut(&chain_id)
            .ok_or_else(|| format!("no collector target configured for chain {chain_id}"))?;
        let before = policy.audit_log().len();
        policy
            .veto(epoch, vetoed_by, now)
            .map_err(collector_error_name)?;
        let entries: Vec<_> = policy.audit_log()[before..].to_vec();
        self.append_audit(&entries)?;
        self.persist()
    }

    /// Locks the factory/collector pair for one new invoice,
    /// activating a pending change whose notice period has ended.
    /// `None` means this chain has no collector policy and the
    /// caller keeps its pinned factory exactly as before.
    pub fn lock_for_new_invoice(&mut self, chain_id: u64, now: u64) -> Option<LockedCollector> {
        let policy = self.policies.get_mut(&chain_id)?;
        let before = policy.audit_log().len();
        let locked = policy.lock_for_new_invoice(now);
        let entries: Vec<_> = policy.audit_log()[before..].to_vec();
        if !entries.is_empty() {
            // Activation already happened in memory; a disk failure
            // must not silently un-activate it. Warn loudly instead.
            if let Err(e) = self.append_audit(&entries).and_then(|()| self.persist()) {
                tracing::warn!(error = %e, "collector activation audit/state persist failed");
            }
        }
        Some(locked)
    }

    /// Audit log text for operator inspection and tests.
    pub fn audit_text(&self) -> Result<String, String> {
        match std::fs::read_to_string(&self.audit_path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(format!("collector audit log unreadable: {e}")),
        }
    }
}

fn collector_error_name(error: CollectorError) -> String {
    format!("platform collector change rejected: {error:?}")
}

/// C30 fail-closed guard: the sweeper worker and the manual sweep
/// trigger queue batches only for the operator's pinned factory,
/// and the claim SQL filters deposits on that factory. A deposit
/// locked to a different (new) factory would never be claimed by
/// either path, stranding paid funds. Until sweeper, manual trigger
/// and relayer allowlist all support the new factory, invoice
/// creation must refuse such a lock instead of creating the deposit.
/// `None` (no collector policy) and a lock on the pinned factory
/// pass unchanged; existing deposits are never consulted here.
pub fn ensure_sweep_claimable(
    locked: Option<LockedCollector>,
    pinned_factory: &[u8; 20],
) -> Result<Option<LockedCollector>, String> {
    match locked {
        Some(lock) if lock.target.factory != *pinned_factory => Err(format!(
            "new invoices paused: signed collector factory {} is not sweep-claimable \
             (sweeper and manual sweep claim only the pinned factory {}); \
             refusing to create a deposit that could never be swept",
            format_eip55(&lock.target.factory),
            format_eip55(pinned_factory),
        )),
        other => Ok(other),
    }
}

/// C30 gate surface on the signed-config gate. Split from `mod.rs`
/// for the 800-line quality cap; behaviour unchanged.
impl super::SignedConfigGate {
    /// C30: registers the operator's pinned factory/collector pair
    /// per chain. Without this, collector changes are refused and
    /// invoice creation keeps the pinned factory exactly as before.
    /// With the `config-sync` feature off there is no collector
    /// surface at all.
    pub fn init_collector_targets(
        &self,
        targets: &[(u64, [u8; 20], [u8; 20])],
    ) -> Result<(), String> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = targets;
            return Ok(());
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self
                .inner
                .as_ref()
                .ok_or_else(|| "signed config gate is disabled".to_string())?;
            let limits = limits_from_env()?;
            let gate = CollectorGate::new(&inner.operator_id, targets, limits, &inner.cache_path)?;
            let mut state = inner
                .state
                .lock()
                .map_err(|_| "signed config lock poisoned".to_string())?;
            state.collector = Some(gate);
            Ok(())
        }
    }

    /// C30: builds collector targets from the configured factories
    /// plus `PLATFORM_COLLECTOR_<chainId>` environment pins. A chain
    /// without a collector pin keeps standalone behaviour; an
    /// invalid pin fails startup closed.
    pub fn init_collector_from_env(
        &self,
        factories: &std::collections::HashMap<u64, [u8; 20]>,
    ) -> Result<(), String> {
        let mut targets = Vec::new();
        for (&chain_id, &factory) in factories {
            if let Some(raw) = crate::env_non_empty(&format!("PLATFORM_COLLECTOR_{chain_id}")) {
                let collector = sweeproute_core::evm::parse_address(&raw)
                    .map_err(|e| format!("PLATFORM_COLLECTOR_{chain_id} invalid: {e}"))?;
                targets.push((chain_id, factory, collector));
            }
        }
        if targets.is_empty() {
            return Ok(());
        }
        self.init_collector_targets(&targets)
    }

    /// C30: verifies a signed collector change into its operator
    /// notice period. It never takes effect here.
    pub fn apply_collector_change(
        &self,
        wire: &WireCollectorChange,
        now: u64,
    ) -> Result<(), String> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = (wire, now);
            Err("platform collector change module is not compiled in (config-sync off)".to_string())
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self
                .inner
                .as_ref()
                .ok_or_else(|| "signed config gate is disabled".to_string())?;
            let pin = |id: &str| (id == inner.key_id).then_some(inner.public_key);
            let mut state = inner
                .state
                .lock()
                .map_err(|_| "signed config lock poisoned".to_string())?;
            let gate = state
                .collector
                .as_mut()
                .ok_or_else(|| "no collector target configured (fail-closed)".to_string())?;
            gate.propose(wire, &pin, now)
        }
    }

    /// C30: operator veto of a pending collector change.
    pub fn veto_collector_change(
        &self,
        chain_id: u64,
        epoch: u64,
        vetoed_by: &str,
        now: u64,
    ) -> Result<(), String> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = (chain_id, epoch, vetoed_by, now);
            Err("platform collector change module is not compiled in (config-sync off)".to_string())
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self
                .inner
                .as_ref()
                .ok_or_else(|| "signed config gate is disabled".to_string())?;
            let mut state = inner
                .state
                .lock()
                .map_err(|_| "signed config lock poisoned".to_string())?;
            let gate = state
                .collector
                .as_mut()
                .ok_or_else(|| "no collector target configured (fail-closed)".to_string())?;
            gate.veto(chain_id, epoch, vetoed_by, now)
        }
    }

    /// C30: locks the factory/collector pair for one new invoice.
    /// `None` keeps the caller's pinned factory exactly as before.
    /// Existing deposits are never consulted or changed here.
    #[must_use]
    pub fn lock_collector(
        &self,
        chain_id: u64,
        now: u64,
    ) -> Option<sweeproute_core::signedconfig::collector::LockedCollector> {
        #[cfg(not(feature = "config-sync"))]
        {
            let _ = (chain_id, now);
            None
        }
        #[cfg(feature = "config-sync")]
        {
            let inner = self.inner.as_ref()?;
            let mut state = inner.state.lock().ok()?;
            state
                .collector
                .as_mut()
                .and_then(|gate| gate.lock_for_new_invoice(chain_id, now))
        }
    }

    /// C30: append-only collector audit log text.
    pub fn collector_audit_text(&self) -> Result<String, String> {
        let inner = self
            .inner
            .as_ref()
            .ok_or_else(|| "signed config gate is disabled".to_string())?;
        let state = inner
            .state
            .lock()
            .map_err(|_| "signed config lock poisoned".to_string())?;
        match &state.collector {
            Some(gate) => gate.audit_text(),
            None => Ok(String::new()),
        }
    }
}
