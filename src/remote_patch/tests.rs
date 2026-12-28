//! Focused tests for SWEEPROUTE Foundation Lane remote patch system
//!
//! Tests:
//! - Version monotonic (no downgrade)
//! - Policy compliance check
//! - Health gate before/after apply
//! - Automatic rollback on health fail
//! - Kill-switch disables features, old deposits still sweep
//! - Audit logging for every step

use crate::remote_patch::{PatchSeverity, RemotePatchGate};
use sqlx::PgPool;
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(test)]
mod foundation_lane_tests {
    use super::*;
    use crate::secrets::FileSecretProvider;

    #[test]
    fn test_version_compare_no_downgrade() {
        // Create test gate (pool will be mocked or use test DB)
        let gate = RemotePatchGate::new(
            PgPool::connect_lazy("postgresql://localhost/test").unwrap(),
            PathBuf::from("/tmp/test"),
            Arc::new(FileSecretProvider::new(PathBuf::from("/tmp/test")).unwrap()),
            "test-operator".to_string(),
        );

        // Version monotonic test
        assert_eq!(gate.version_compare("1.0.0", "1.0.0").unwrap(), 0);
        assert_eq!(gate.version_compare("1.0.1", "1.0.0").unwrap(), 1);
        assert_eq!(gate.version_compare("2.0.0", "1.9.9").unwrap(), 1);

        // Downgrade should fail (tested in parse_manifest)
    }

    #[test]
    fn test_severity_sufficient() {
        let gate = RemotePatchGate::new(
            PgPool::connect_lazy("postgresql://localhost/test").unwrap(),
            PathBuf::from("/tmp/test"),
            Arc::new(FileSecretProvider::new(PathBuf::from("/tmp/test")).unwrap()),
            "test-operator".to_string(),
        );

        // Critical patch approved by high threshold
        assert!(gate.severity_sufficient(PatchSeverity::Critical, PatchSeverity::High));

        // High patch approved by high threshold
        assert!(gate.severity_sufficient(PatchSeverity::High, PatchSeverity::High));

        // Medium patch rejected by high threshold
        assert!(!gate.severity_sufficient(PatchSeverity::Medium, PatchSeverity::High));

        // Low patch approved by low threshold
        assert!(gate.severity_sufficient(PatchSeverity::Low, PatchSeverity::Low));
    }

    #[test]
    fn test_health_passes() {
        let gate = RemotePatchGate::new(
            PgPool::connect_lazy("postgresql://localhost/test").unwrap(),
            PathBuf::from("/tmp/test"),
            Arc::new(FileSecretProvider::new(PathBuf::from("/tmp/test")).unwrap()),
            "test-operator".to_string(),
        );

        // All checks pass
        let healthy = crate::remote_patch::HealthCheck {
            database: true,
            watcher: true,
            sweeper_dry: true,
            webhook_outbox_empty: true,
            timestamp: 0,
        };
        assert!(gate.health_passes(&healthy));

        // DB fails
        let db_fail = crate::remote_patch::HealthCheck {
            database: false,
            watcher: true,
            sweeper_dry: true,
            webhook_outbox_empty: true,
            timestamp: 0,
        };
        assert!(!gate.health_passes(&db_fail));

        // Watcher fails
        let watcher_fail = crate::remote_patch::HealthCheck {
            database: true,
            watcher: false,
            sweeper_dry: true,
            webhook_outbox_empty: true,
            timestamp: 0,
        };
        assert!(!gate.health_passes(&watcher_fail));
    }

    // Integration tests would require a real database and full setup
    // These would test:
    // - offer_patch creates audit record with 'offered' status
    // - approve_patch changes status to 'approved'
    // - apply_patch with health gate succeeds
    // - apply_patch with health failure triggers rollback
    // - kill_switch disables modules but allows existing deposits
}
