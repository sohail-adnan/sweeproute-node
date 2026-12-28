//! Alerts module: one evaluation place for operator alerts that used
//! to be scattered log lines (relayer gas, stuck sweeps, unproven
//! chain integrity, stale backups). Evaluation is pure; the worker
//! only logs. Alerts never block settlement: existing paid deposits
//! keep sweeping while an alert is active.

use std::{collections::HashMap, time::Duration};

use serde::Serialize;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::integrity::{read_chain_integrity, ChainIntegrityMap, ChainIntegrityStatus};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub kind: String,
    pub severity: String,
    pub message: String,
}

/// Relayer gas below the operator threshold. A zero threshold
/// disables the alert rather than alerting forever.
#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub fn relayer_gas_alert(balance_wei: u128, min_gas_wei: u128) -> bool {
    min_gas_wei > 0 && balance_wei < min_gas_wei
}

/// A sweep batch older than the stuck threshold needs a human.
#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub fn stuck_sweep_alert(age_secs: i64, threshold_secs: i64) -> bool {
    threshold_secs > 0 && age_secs >= threshold_secs
}

/// Every current alert from chain integrity state. An unproven chain
/// blocks new invoices for that chain, so it is always an alert until
/// the proof refresh verifies it again.
pub fn evaluate_alerts(integrity: &HashMap<u64, ChainIntegrityStatus>) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut chain_ids: Vec<u64> = integrity.keys().copied().collect();
    chain_ids.sort_unstable();
    for chain_id in chain_ids {
        let status = &integrity[&chain_id];
        if !status.verified {
            alerts.push(Alert {
                kind: "chain_integrity_unproven".to_string(),
                severity: "high".to_string(),
                message: format!(
                    "chain {chain_id} integrity unproven; new invoices paused for this chain{}",
                    status
                        .error
                        .as_deref()
                        .map_or_else(String::new, |e| format!(": {e}"))
                ),
            });
        }
    }
    alerts
}

/// Backup alert from the backup module's verdict, kept as plain
/// inputs so alerts does not depend on the backup feature.
pub fn backup_alert(fresh: bool, verified: bool, detail: &str) -> Option<Alert> {
    if fresh && verified {
        None
    } else {
        Some(Alert {
            kind: "backup_unhealthy".to_string(),
            severity: "high".to_string(),
            message: format!("database backup needs attention: {detail}"),
        })
    }
}

/// Periodic alert evaluation over live chain integrity. Log-only:
/// settlement workers never consult this loop.
pub async fn run_alerts_loop(integrity: ChainIntegrityMap, mut shutdown: watch::Receiver<bool>) {
    let check_secs: u64 = crate::env_number_or("ALERT_CHECK_SECS", 300).clamp(30, 3600);
    info!(check_secs, "alerts worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(check_secs));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                for alert in evaluate_alerts(&read_chain_integrity(&integrity)) {
                    warn!(kind = %alert.kind, severity = %alert.severity,
                          "ALERT: {}", alert.message);
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("alerts worker stopped");
                    break;
                }
            }
        }
    }
}

/// Stuck-sweep alert threshold from `STUCK_SWEEP_ALERT_SECS`
/// (default one hour).
#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub fn stuck_sweep_threshold_secs() -> i64 {
    std::env::var("STUCK_SWEEP_ALERT_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3600)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(chain_id: u64, verified: bool) -> ChainIntegrityStatus {
        ChainIntegrityStatus {
            chain_id,
            verified,
            error: (!verified).then(|| "RPC not configured".to_string()),
        }
    }

    #[test]
    fn alerts_evaluate_integrity_gas_stuck_and_backup() {
        let mut integrity = HashMap::new();
        integrity.insert(8453, status(8453, true));
        assert_eq!(evaluate_alerts(&integrity).len(), 0);
        integrity.insert(56, status(56, false));
        let alerts = evaluate_alerts(&integrity);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kind, "chain_integrity_unproven");
        assert!(alerts[0].message.contains("chain 56"));

        assert!(relayer_gas_alert(0, 1_000));
        assert!(!relayer_gas_alert(1_000, 1_000));
        assert!(!relayer_gas_alert(0, 0));

        assert!(stuck_sweep_alert(900, 900));
        assert!(!stuck_sweep_alert(899, 900));
        assert!(!stuck_sweep_alert(10_000, 0));

        assert!(backup_alert(true, true, "ok").is_none());
        assert_eq!(
            backup_alert(false, true, "stale").unwrap().kind,
            "backup_unhealthy"
        );
    }
}
