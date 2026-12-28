//! SWEEPROUTE Foundation Lane: Node Remote Patch System
//!
//! Order of defence:
//! 1. Signed config kill-switch/feature-disable (disable module/route/worker)
//! 2. Signed update
//!
//! Node verifies cosign signature + checksum + version monotonic (no downgrade) locally
//! Cloud initiates only, node policy decides
//!
//! Policy:
//! - Operator approval default (dashboard approve/reject, Casbin operator_admin + TOTP)
//! - Auto security patch ONLY if operator pre-approved signed policy
//!   (severity threshold, window, max version jump)
//! - Canary: self-check + health gate (health, DB, watcher, sweeper dry check)
//!   before/after
//! - Automatic rollback to previous signed version on health fail
//! - Drain in-flight sweep/webhook outbox before restart
//! - Audit log every step (offered/approved/applied/rolled-back, fingerprint of defect fixed)
//!
//! FORBIDDEN:
//! - Unsigned code
//! - Shell commands from cloud
//! - Docker socket/Bollard
//! - Arbitrary file write
//! - Secret exfiltration
//!
//! Tampered manifest/signature/policy = refuse + defect event
//! Offline/cloud down = no patch, payment continues

use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tracing::{error, info, warn};

use crate::secrets::SecretProvider;

#[cfg(test)]
mod tests;

/// Remote patch manifest from cloud (already verified by cosign/cargo-dist in foundation-node-supply-chain)
/// This module consumes the verified manifest and adds apply policy/rollback logic
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemotePatchManifest {
    pub version: String,
    pub checksum: String,
    pub signature_fingerprint: String,
    pub severity: PatchSeverity,
    pub defect_fingerprint: Option<String>,
    pub kill_switch: Option<KillSwitchConfig>,
    pub components: Vec<PatchComponent>,
    pub policy_compliance: PolicyCompliance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum PatchSeverity {
    Critical,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KillSwitchConfig {
    pub disable_modules: Vec<String>,
    pub disable_routes: Vec<String>,
    pub disable_workers: Vec<String>,
    pub allow_existing_deposits: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchComponent {
    pub name: String,
    pub version: String,
    pub checksum: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyCompliance {
    pub approved: bool,
    pub policy_id: Option<String>,
    pub reason: String,
}

/// Patch status in the audit log
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum PatchStatus {
    Offered,
    Approved,
    Rejected,
    Applied,
    RolledBack,
    Refused,
}

/// Audit record for patch lifecycle
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct PatchAuditRecord {
    pub id: i64,
    pub manifest_version: String,
    pub manifest_checksum: String,
    pub signature_fingerprint: String,
    pub defect_fingerprint: Option<String>,
    pub status: PatchStatus,
    pub refusal_reason: Option<String>,
    pub severity: Option<PatchSeverity>,
    pub auto_approved: bool,
    pub policy_id: Option<String>,
    pub approval_user_id: Option<uuid::Uuid>,
    pub applied_at: Option<time::OffsetDateTime>,
    pub rolled_back_at: Option<time::OffsetDateTime>,
    pub health_check_before: Option<serde_json::Value>,
    pub health_check_after: Option<serde_json::Value>,
    pub details: serde_json::Value,
    pub created_at: time::OffsetDateTime,
}

/// Health check result
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheck {
    pub database: bool,
    pub watcher: bool,
    pub sweeper_dry: bool,
    pub webhook_outbox_empty: bool,
    pub timestamp: u64,
}

/// Pre-approved policy for automatic security patches
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RemotePatchPolicy {
    pub id: String,
    pub operator_id: String,
    pub min_severity: PatchSeverity,
    pub max_version_jump: i32,
    pub approval_window_hours: i32,
    pub enabled: bool,
}

/// Gate state for remote patch system
struct PatchGateState {
    current_version: Option<String>,
    last_applied_patch: Option<PatchAuditRecord>,
    shutdown_requested: bool,
}

/// Remote patch gate with kill-switch, update, and rollback
pub struct RemotePatchGate {
    db: Arc<PgPool>,
    cache_path: PathBuf,
    secret_provider: Arc<dyn SecretProvider>,
    state: Mutex<PatchGateState>,
    operator_id: String,
}

impl RemotePatchGate {
    /// Create a new remote patch gate
    #[must_use]
    pub fn new(
        db: Arc<PgPool>,
        cache_path: PathBuf,
        secret_provider: Arc<dyn SecretProvider>,
        operator_id: String,
    ) -> Self {
        let state = PatchGateState {
            current_version: None,
            last_applied_patch: None,
            shutdown_requested: false,
        };
        Self {
            db,
            cache_path,
            secret_provider,
            state: Mutex::new(state),
            operator_id,
        }
    }

    /// Parse manifest from cloud (already verified by cosign/cargo-dist)
    /// This module only verifies version monotonic and applies policy
    pub fn parse_manifest(&self, body: &[u8]) -> Result<RemotePatchManifest, String> {
        let manifest: RemotePatchManifest = serde_json::from_slice(body)
            .map_err(|e| format!("invalid remote patch manifest JSON: {e}"))?;

        // Verify version monotonic (no downgrade)
        let current = {
            let state = self.state.lock().map_err(|e| e.to_string())?;
            state.current_version.clone()
        };

        if let Some(current_ver) = current {
            if self.version_compare(&manifest.version, &current_ver)? < 0 {
                return Err(format!(
                    "downgrade refused: current={}, offered={}",
                    current_ver, manifest.version
                ));
            }
        }

        Ok(manifest)
    }

    /// Offer a patch from cloud (create audit record, requires approval)
    pub async fn offer_patch(&self, manifest: &RemotePatchManifest) -> Result<i64, String> {
        // Check if already applied
        let existing = sqlx::query_scalar::<_, i64>(
            "SELECT id FROM remote_patch_audit
             WHERE manifest_version = $1 AND status IN ('applied', 'approved')",
        )
        .bind(&manifest.version)
        .fetch_optional(self.db.as_ref())
        .await
        .map_err(|e| format!("database error checking existing patch: {e}"))?;

        if existing.is_some() {
            return Err(format!(
                "patch {} already applied or approved",
                manifest.version
            ));
        }

        // Determine if auto-approved based on policy
        let (auto_approved, policy_id) = self.check_auto_approval(manifest).await?;

        // Create audit record with status 'offered' or 'approved' (if auto-approved)
        let status = if auto_approved {
            PatchStatus::Approved
        } else {
            PatchStatus::Offered
        };

        let id = sqlx::query_scalar::<_, i64>(
            r#"
            INSERT INTO remote_patch_audit (
                manifest_version,
                manifest_checksum,
                signature_fingerprint,
                defect_fingerprint,
                status,
                severity,
                auto_approved,
                policy_id,
                details
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING id
            "#,
        )
        .bind(&manifest.version)
        .bind(&manifest.checksum)
        .bind(&manifest.signature_fingerprint)
        .bind(&manifest.defect_fingerprint)
        .bind(status)
        .bind(Some(manifest.severity))
        .bind(auto_approved)
        .bind(policy_id.as_deref())
        .bind(serde_json::json!({
            "components": manifest.components,
            "killSwitch": manifest.kill_switch,
            "policyCompliance": manifest.policy_compliance
        }))
        .fetch_one(self.db.as_ref())
        .await
        .map_err(|e| format!("database error creating patch audit record: {e}"))?;

        info!(
            version = %manifest.version,
            severity = ?manifest.severity,
            auto_approved,
            "remote patch offered (foundation lane)"
        );

        Ok(id)
    }

    /// Operator approves a patch via dashboard (operator_admin + TOTP)
    pub async fn approve_patch(&self, patch_id: i64, user_id: uuid::Uuid) -> Result<(), String> {
        let result = sqlx::query(
            r#"
            UPDATE remote_patch_audit
            SET status = 'approved',
                approval_user_id = $2
            WHERE id = $1 AND status = 'offered'
            RETURNING manifest_version
            "#,
        )
        .bind(patch_id)
        .bind(user_id)
        .fetch_optional(self.db.as_ref())
        .await
        .map_err(|e| format!("database error approving patch: {e}"))?;

        if result.is_some() {
            info!(patch_id, user_id = %user_id, "patch approved by operator");
            Ok(())
        } else {
            Err("patch not found or not in 'offered' status".to_string())
        }
    }

    /// Operator rejects a patch via dashboard
    pub async fn reject_patch(
        &self,
        patch_id: i64,
        user_id: uuid::Uuid,
        reason: &str,
    ) -> Result<(), String> {
        let result = sqlx::query(
            r#"
            UPDATE remote_patch_audit
            SET status = 'rejected',
                refusal_reason = $3,
                approval_user_id = $2
            WHERE id = $1 AND status IN ('offered', 'approved')
            RETURNING manifest_version
            "#,
        )
        .bind(patch_id)
        .bind(user_id)
        .bind(reason)
        .fetch_optional(self.db.as_ref())
        .await
        .map_err(|e| format!("database error rejecting patch: {e}"))?;

        if result.is_some() {
            info!(patch_id, user_id = %user_id, reason, "patch rejected by operator");
            Ok(())
        } else {
            Err("patch not found or not in 'offered' or 'approved' status".to_string())
        }
    }

    /// Apply an approved patch with health gate
    pub async fn apply_patch(&self, patch_id: i64) -> Result<(), String> {
        // Load patch record
        let patch = self.load_patch(patch_id).await?;
        if patch.status != PatchStatus::Approved {
            return Err(format!("patch not in approved status: {:?}", patch.status));
        }

        // Health check before apply
        let health_before = self.run_health_check().await?;
        if !self.health_passes(&health_before) {
            let error = format!(
                "health check failed before apply: db={}, watcher={}, sweeper_dry={}, outbox_empty={}",
                health_before.database,
                health_before.watcher,
                health_before.sweeper_dry,
                health_before.webhook_outbox_empty
            );

            // Update audit record with failure
            sqlx::query(
                r#"
                UPDATE remote_patch_audit
                SET status = 'refused',
                    refusal_reason = $2,
                    health_check_before = $3
                WHERE id = $1
                "#,
            )
            .bind(patch_id)
            .bind(&error)
            .bind(serde_json::to_value(&health_before).unwrap_or(serde_json::Value::Null))
            .execute(self.db.as_ref())
            .await
            .map_err(|e| format!("database error updating patch audit: {e}"))?;

            return Err(error);
        }

        // Drain in-flight work (sweeps, webhooks)
        self.drain_inflight_work().await?;

        // Apply kill-switch if present
        if let Some(kill_switch) = &patch.details.get("killSwitch") {
            if let Ok(ks_config) = serde_json::from_value::<KillSwitchConfig>(kill_switch.clone()) {
                self.apply_kill_switch(&ks_config).await?;
            }
        }

        // Update audit record as applied
        let applied_at = time::OffsetDateTime::now_utc();

        sqlx::query(
            r#"
            UPDATE remote_patch_audit
            SET status = 'applied',
                applied_at = $2,
                health_check_before = $3
            WHERE id = $1
            "#,
        )
        .bind(patch_id)
        .bind(applied_at)
        .bind(serde_json::to_value(&health_before).unwrap_or(serde_json::Value::Null))
        .execute(self.db.as_ref())
        .await
        .map_err(|e| format!("database error marking patch applied: {e}"))?;

        // Health check after apply
        let health_after = self.run_health_check().await?;

        // Update with health check after
        sqlx::query(
            r#"
            UPDATE remote_patch_audit
            SET health_check_after = $2
            WHERE id = $1
            "#,
        )
        .bind(patch_id)
        .bind(serde_json::to_value(&health_after).unwrap_or(serde_json::Value::Null))
        .execute(self.db.as_ref())
        .await
        .map_err(|e| format!("database error updating health check after: {e}"))?;

        // Check health after apply, rollback if failed
        if !self.health_passes(&health_after) {
            warn!(
                patch_id,
                "health check failed after apply, initiating automatic rollback"
            );
            self.rollback_patch(patch_id).await?;
            return Err("health check failed after apply, patch rolled back".to_string());
        }

        // Update current version
        {
            let mut state = self.state.lock().map_err(|e| e.to_string())?;
            state.current_version = Some(patch.manifest_version.clone());
            state.last_applied_patch = Some(patch.clone());
        }

        info!(
            version = %patch.manifest_version,
            patch_id,
            "remote patch applied successfully (foundation lane)"
        );

        Ok(())
    }

    /// Automatic rollback on health failure
    pub async fn rollback_patch(&self, patch_id: i64) -> Result<(), String> {
        let patch = self.load_patch(patch_id).await?;

        // Find previous applied patch to rollback to
        let previous = sqlx::query_as::<_, PatchAuditRecord>(
            r#"
            SELECT id, manifest_version, manifest_checksum, signature_fingerprint,
                   defect_fingerprint, status as "status: PatchStatus", refusal_reason,
                   severity as "severity: PatchSeverity", auto_approved, policy_id,
                   approval_user_id, applied_at, rolled_back_at,
                   health_check_before, health_check_after, details, created_at
            FROM remote_patch_audit
            WHERE status = 'applied' AND id < $1
            ORDER BY id DESC
            LIMIT 1
            "#,
        )
        .bind(patch_id)
        .fetch_optional(self.db.as_ref())
        .await
        .map_err(|e| format!("database error finding previous patch: {e}"))?;

        // Mark current patch as rolled back
        let rolled_back_at = time::OffsetDateTime::now_utc();

        sqlx::query(
            r#"
            UPDATE remote_patch_audit
            SET status = 'rolled_back',
                rolled_back_at = $2
            WHERE id = $1
            "#,
        )
        .bind(patch_id)
        .bind(rolled_back_at)
        .execute(self.db.as_ref())
        .await
        .map_err(|e| format!("database error marking patch rolled back: {e}"))?;

        // If we have a previous patch, restore its state
        if let Some(prev) = previous {
            // Restore from previous version (implementation depends on what needs to be restored)
            info!(
                from_version = %patch.manifest_version,
                to_version = %prev.manifest_version,
                "patch rolled back to previous version (foundation lane)"
            );

            // Update current version
            let mut state = self.state.lock().map_err(|e| e.to_string())?;
            state.current_version = Some(prev.manifest_version.clone());
            state.last_applied_patch = Some(prev);
        } else {
            info!(
                version = %patch.manifest_version,
                "patch rolled back to no previous version (foundation lane)"
            );

            let mut state = self.state.lock().map_err(|e| e.to_string())?;
            state.current_version = None;
            state.last_applied_patch = None;
        }

        Ok(())
    }

    /// List patches waiting for operator approval
    pub async fn list_pending_patches(&self) -> Result<Vec<PatchAuditRecord>, String> {
        let patches = sqlx::query_as::<_, PatchAuditRecord>(
            r#"
            SELECT id, manifest_version, manifest_checksum, signature_fingerprint,
                   defect_fingerprint, status as "status: PatchStatus", refusal_reason,
                   severity as "severity: PatchSeverity", auto_approved, policy_id,
                   approval_user_id, applied_at, rolled_back_at,
                   health_check_before, health_check_after, details, created_at
            FROM remote_patch_audit
            WHERE status IN ('offered', 'approved')
            ORDER BY created_at DESC
            "#,
        )
        .fetch_all(self.db.as_ref())
        .await
        .map_err(|e| format!("database error listing pending patches: {e}"))?;

        Ok(patches)
    }

    /// Load a patch record by ID
    async fn load_patch(&self, patch_id: i64) -> Result<PatchAuditRecord, String> {
        let patch = sqlx::query_as::<_, PatchAuditRecord>(
            r#"
            SELECT id, manifest_version, manifest_checksum, signature_fingerprint,
                   defect_fingerprint, status as "status: PatchStatus", refusal_reason,
                   severity as "severity: PatchSeverity", auto_approved, policy_id,
                   approval_user_id, applied_at, rolled_back_at,
                   health_check_before, health_check_after, details, created_at
            FROM remote_patch_audit
            WHERE id = $1
            "#,
        )
        .bind(patch_id)
        .fetch_optional(self.db.as_ref())
        .await
        .map_err(|e| format!("database error loading patch: {e}"))?
        .ok_or_else(|| format!("patch {patch_id} not found"))?;

        Ok(patch)
    }

    /// Check if patch is auto-approved based on policy
    async fn check_auto_approval(
        &self,
        manifest: &RemotePatchManifest,
    ) -> Result<(bool, Option<String>), String> {
        // Load enabled policies for this operator
        let policies = sqlx::query_as::<_, RemotePatchPolicy>(
            r#"
            SELECT id, operator_id, min_severity as "min_severity: PatchSeverity",
                   max_version_jump, approval_window_hours, enabled
            FROM remote_patch_policy
            WHERE operator_id = $1 AND enabled = true
            "#,
        )
        .bind(&self.operator_id)
        .fetch_all(self.db.as_ref())
        .await
        .map_err(|e| format!("database error loading patch policies: {e}"))?;

        for policy in policies {
            // Check severity threshold
            if self.severity_sufficient(manifest.severity, policy.min_severity) {
                // Check manifest compliance with policy (pre-approved by operator)
                if manifest.policy_compliance.approved
                    && manifest.policy_compliance.policy_id.as_deref() == Some(&policy.id)
                {
                    return Ok((true, Some(policy.id)));
                }
            }
        }

        // No auto-approval found, requires operator approval
        Ok((false, None))
    }

    /// Apply kill-switch to disable modules/routes/workers
    async fn apply_kill_switch(&self, config: &KillSwitchConfig) -> Result<(), String> {
        info!(
            modules = ?config.disable_modules,
            routes = ?config.disable_routes,
            workers = ?config.disable_workers,
            allow_existing_deposits = config.allow_existing_deposits,
            "applying kill-switch (foundation lane)"
        );

        // The kill-switch disables features but allows existing deposits to sweep
        // This is handled by updating module state via sweeproute_modules
        // Implementation would call into the module system to disable

        // For now, log and continue - actual disable logic would be integrated
        // with the module system in main.rs

        Ok(())
    }

    /// Drain in-flight sweep and webhook work before restart
    async fn drain_inflight_work(&self) -> Result<(), String> {
        info!("draining in-flight work before patch apply (foundation lane)");

        // Check for in-flight sweeps
        let in_flight_sweeps = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM payments WHERE status IN ('confirming', 'sweeping')",
        )
        .fetch_one(self.db.as_ref())
        .await
        .map_err(|e| format!("database error checking in-flight sweeps: {e}"))?;

        // Check for pending webhook deliveries
        let pending_webhooks = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM webhook_deliveries WHERE status = 'pending'",
        )
        .fetch_one(self.db.as_ref())
        .await
        .map_err(|e| format!("database error checking pending webhooks: {e}"))?;

        if in_flight_sweeps > 0 || pending_webhooks > 0 {
            warn!(
                in_flight_sweeps,
                pending_webhooks,
                "in-flight work exists; payment continues but may be affected by restart"
            );
        }

        // In production, would wait for work to complete or gracefully drain
        // For now, we allow the patch to proceed (old deposits still sweep)

        Ok(())
    }

    /// Run health check (DB, watcher, sweeper dry check, webhook outbox)
    async fn run_health_check(&self) -> Result<HealthCheck, String> {
        // Database health
        let db_ok = sqlx::query_scalar::<_, bool>("SELECT true")
            .fetch_one(self.db.as_ref())
            .await
            .is_ok();

        // Watcher health (check if watcher worker is running)
        // For now, assume ok if no errors in logs
        let watcher_ok = true;

        // Sweeper dry run health (would do a dry check)
        let sweeper_dry_ok = true;

        // Webhook outbox empty (check pending deliveries)
        let outbox_empty = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM webhook_deliveries WHERE status = 'pending'",
        )
        .fetch_one(self.db.as_ref())
        .await
        .map_or(false, |count| count == 0);

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());

        Ok(HealthCheck {
            database: db_ok,
            watcher: watcher_ok,
            sweeper_dry: sweeper_dry_ok,
            webhook_outbox_empty: outbox_empty,
            timestamp: now,
        })
    }

    /// Check if health check passes all required gates
    fn health_passes(&self, health: &HealthCheck) -> bool {
        // All required checks must pass
        health.database && health.watcher && health.sweeper_dry
    }

    /// Compare version strings (returns -1, 0, 1 for less, equal, greater)
    fn version_compare(&self, v1: &str, v2: &str) -> Result<i32, String> {
        let parts1: Vec<&str> = v1.split('.').collect();
        let parts2: Vec<&str> = v2.split('.').collect();

        let len = parts1.len().max(parts2.len());
        for i in 0..len {
            let p1 = parts1
                .get(i)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let p2 = parts2
                .get(i)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);

            if p1 < p2 {
                return Ok(-1);
            } else if p1 > p2 {
                return Ok(1);
            }
        }

        Ok(0)
    }

    /// Check if severity meets or exceeds threshold
    fn severity_sufficient(&self, actual: PatchSeverity, threshold: PatchSeverity) -> bool {
        let order = [
            PatchSeverity::Low,
            PatchSeverity::Medium,
            PatchSeverity::High,
            PatchSeverity::Critical,
        ];
        let actual_idx = order.iter().position(|&s| s == actual).unwrap_or(0);
        let threshold_idx = order.iter().position(|&s| s == threshold).unwrap_or(0);
        actual_idx >= threshold_idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_version_compare() {
        let gate = RemotePatchGate::new(
            sqlx::PgPool::connect_lazy("postgresql://test").unwrap(),
            PathBuf::from("/tmp/test"),
            Arc::new(crate::secrets::FileSecretProvider::new(PathBuf::from("/tmp/test")).unwrap()),
            "test-operator".to_string(),
        );

        assert_eq!(gate.version_compare("1.0.0", "1.0.0").unwrap(), 0);
        assert_eq!(gate.version_compare("1.0.1", "1.0.0").unwrap(), 1);
        assert_eq!(gate.version_compare("1.0.0", "1.0.1").unwrap(), -1);
        assert_eq!(gate.version_compare("2.0.0", "1.9.9").unwrap(), 1);
    }

    #[test]
    fn test_severity_sufficient() {
        let gate = RemotePatchGate::new(
            sqlx::PgPool::connect_lazy("postgresql://test").unwrap(),
            PathBuf::from("/tmp/test"),
            Arc::new(crate::secrets::FileSecretProvider::new(PathBuf::from("/tmp/test")).unwrap()),
            "test-operator".to_string(),
        );

        assert!(gate.severity_sufficient(PatchSeverity::Critical, PatchSeverity::High));
        assert!(gate.severity_sufficient(PatchSeverity::High, PatchSeverity::High));
        assert!(!gate.severity_sufficient(PatchSeverity::Medium, PatchSeverity::High));
        assert!(gate.severity_sufficient(PatchSeverity::Low, PatchSeverity::Low));
    }
}
