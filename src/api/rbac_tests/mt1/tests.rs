//! MT-1 Casbin `SQLx` adapter persistence, restart survival, and tenant isolation tests.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::json;
use uuid::Uuid;

use super::{client, fixture, isolated_db};
use crate::api::tests::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};

#[tokio::test]
async fn u4_permission_mutation_persists_in_casbin_rule_and_survives_restart() {
    let fx = fixture("operator_admin", None).await;
    let root_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM users WHERE tenant_id = $1 AND role = 'root' LIMIT 1",
    )
    .bind(fx.tenant_id)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("root user id");
    let root_family = fx
        .db
        .create_refresh_family(
            fx.tenant_id,
            root_id,
            &crate::auth::sha256_hex(&format!("refresh-root-u4-{}", fx.tenant_id)),
            1,
        )
        .await
        .expect("root family");
    let session_secret = b"rbac-handler-test-session-secret-32-bytes".to_vec();
    let root_token = issue_session_token(
        &session_secret,
        &SessionClaims {
            user_id: root_id,
            tenant_id: fx.tenant_id,
            email: "root-operator_admin@test.local".to_string(),
            role: "root".to_string(),
            family_id: Some(root_family),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("root token");

    // 1. Same-session call passes under default matrix.
    let initial = client()
        .get(format!("{}/api/sweeps", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("initial sweep list");
    assert_eq!(initial.status(), StatusCode::OK);

    // 2. Root revokes sweep:read from operator_admin via U4 API.
    let revoke = client()
        .delete(format!(
            "{}/api/rbac/roles/operator_admin/permissions",
            fx.base
        ))
        .bearer_auth(&root_token)
        .json(&json!({ "resource": "sweep", "action": "read" }))
        .send()
        .await
        .expect("revoke sweep:read");
    assert_eq!(revoke.status(), StatusCode::OK);

    // 3. Very next call with the same session is refused immediately.
    let denied = client()
        .get(format!("{}/api/sweeps", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("denied sweep list");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    // 4. Verify casbin_rule table reflects the removal.
    let dom = format!("tenant:{}", fx.tenant_id);
    let count_removed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM casbin_rule
         WHERE ptype = 'p' AND v0 = 'operator_admin' AND v1 = $1
           AND v2 = 'sweep' AND v3 = 'read'",
    )
    .bind(&dom)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("count casbin_rule");
    assert_eq!(
        count_removed, 0,
        "revoked rule must be deleted from casbin_rule"
    );

    // 5. Simulate restart: spin up a fresh NodeState + server sharing the same DB pool
    //    and verify the removal is read back from casbin_rule.
    let (mut restarted_state, restarted_secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret.clone(),
    );
    Arc::get_mut(&mut restarted_state)
        .expect("unique restarted state")
        .db = fx.db.clone();
    let (restarted_base, restarted_server) = start_test_server(Arc::clone(&restarted_state)).await;
    let after_restart = client()
        .get(format!("{restarted_base}/api/sweeps"))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("after restart sweep list");
    assert_eq!(
        after_restart.status(),
        StatusCode::FORBIDDEN,
        "revoked permission must remain denied after server restart"
    );
    restarted_server.abort();
    let _ = std::fs::remove_dir_all(restarted_secrets_dir);

    // 6. Restore sweep:read via U4 API; same-session call passes again.
    let restore = client()
        .post(format!(
            "{}/api/rbac/roles/operator_admin/permissions",
            fx.base
        ))
        .bearer_auth(&root_token)
        .json(&json!({ "resource": "sweep", "action": "read" }))
        .send()
        .await
        .expect("restore sweep:read");
    assert_eq!(restore.status(), StatusCode::OK);

    let restored = client()
        .get(format!("{}/api/sweeps", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("restored sweep list");
    assert_eq!(restored.status(), StatusCode::OK);

    fx.cleanup();
}

#[tokio::test]
async fn casbin_filtered_load_isolates_tenant_a_from_tenant_b() {
    let db = isolated_db("rbac_iso").await;
    let (tenant_a, _root_a) = db
        .create_initial_setup(
            "tenant-a",
            "hybrid",
            "0x0000000000000000000000000000000000000001",
            "root-a@test.local",
            "test-password-hash",
        )
        .await
        .expect("tenant a");
    let (tenant_b, _root_b) = db
        .create_initial_setup(
            "tenant-b",
            "hybrid",
            "0x0000000000000000000000000000000000000002",
            "root-b@test.local",
            "test-password-hash",
        )
        .await
        .expect("tenant b");

    // Grant a custom permission (invoice:approve) to merchant_admin in tenant A only.
    let changed = crate::rbac::mutate_role_permission(
        &db,
        tenant_a.id,
        crate::rbac::Role::MerchantAdmin,
        crate::rbac::Resource::Invoice,
        crate::rbac::Action::Approve,
        true,
    )
    .await
    .expect("grant in tenant A");
    assert!(changed);

    // Tenant B's enforcer (filtered load) must NOT contain tenant A's rule.
    let policies_b = crate::rbac::list_enforced_policies(&db, tenant_b.id)
        .await
        .expect("list tenant B policies");
    assert!(
        !policies_b.iter().any(|p| {
            p.role == "merchant_admin" && p.resource == "invoice" && p.action == "approve"
        }),
        "policy written for tenant A must never load into tenant B's enforcer"
    );
    assert!(
        !policies_b
            .iter()
            .any(|p| p.domain.contains(&tenant_a.id.to_string())),
        "tenant B's enforcer must never contain any domain from tenant A"
    );

    // Verify 0034 tables were dropped by 0036_drop_rbac_policy_tables.sql.
    let old_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = 'public'
           AND table_name IN ('rbac_policy_rules', 'rbac_policy_state')",
    )
    .fetch_one(db.test_pool())
    .await
    .expect("check 0034 tables dropped");
    assert_eq!(old_tables, 0, "0034 tables must be dropped by 0036");
}
