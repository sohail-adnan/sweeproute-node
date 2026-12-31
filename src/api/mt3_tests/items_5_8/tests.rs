//! MT-3 Full Tenant Isolation Suite — DESIGN §6 items 5–8.

use std::sync::Arc;

use reqwest::StatusCode;
use serde_json::json;
use uuid::Uuid;

use super::super::fiat_tests::client;
use super::super::mcp_isolation_tests::McpClient;
use super::super::{start_test_server, test_state};
use super::setup_fixture;
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};

/// DESIGN §6 item 5: A permission removed through RBAC admin refuses the very next
/// call and survives a server restart (persisted in `casbin_rule`).
#[tokio::test]
async fn mt3_item5_permission_revocation_refuses_next_call_and_survives_restart() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a5",
            "0x3000000000000000000000000000000000000003",
            "alpha5@okhdfcbank",
        )
        .await;
    let http = client();

    // 1. Before revocation, merchant_admin can read fiat invoices on their project.
    let initial = http
        .get(format!(
            "{}/api/projects/{}/fiat/invoices",
            fx.base, a.project_id
        ))
        .bearer_auth(&a.merchant_admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(initial.status(), StatusCode::OK);

    // 2. Tenant root revokes fiat:read from merchant_admin via U4 RBAC API.
    let revoke = http
        .delete(format!(
            "{}/api/rbac/roles/merchant_admin/permissions",
            fx.base
        ))
        .query(&[("resource", "fiat"), ("action", "read")])
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(revoke.status(), StatusCode::OK);

    // 3. Very next call with the same session is refused immediately.
    let denied = http
        .get(format!(
            "{}/api/projects/{}/fiat/invoices",
            fx.base, a.project_id
        ))
        .bearer_auth(&a.merchant_admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    // 4. Simulate restart: spin up a fresh NodeState + server sharing the same DB pool.
    let (mut state2, secrets_dir2) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        fx.signing_bytes.clone(),
    );
    Arc::get_mut(&mut state2).unwrap().db = fx.db.clone();
    let (base2, server2) = start_test_server(Arc::clone(&state2)).await;

    let after_restart = http
        .get(format!(
            "{base2}/api/projects/{}/fiat/invoices",
            a.project_id
        ))
        .bearer_auth(&a.merchant_admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(
        after_restart.status(),
        StatusCode::FORBIDDEN,
        "revocation must survive server restart"
    );

    server2.abort();
    let _ = std::fs::remove_dir_all(secrets_dir2);
    fx.cleanup();
}

/// DESIGN §6 item 6: Provisioning completeness — tenant, owner, project, working
/// API key, policies in casbin_rule, wallet entry with the new tenant id.
#[tokio::test]
async fn mt3_item6_provisioning_completeness() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a6",
            "0x3000000000000000000000000000000000000003",
            "alpha6@okhdfcbank",
        )
        .await;

    let tenant = fx.db.get_tenant(a.tenant_id).await.unwrap().unwrap();
    assert_eq!(tenant.mode, "merchant");
    let owner = fx
        .db
        .find_user_by_email(&a.owner_email)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(owner.id, a.owner_user_id);
    assert_eq!(owner.role, "root");

    let dom = format!("tenant:{}", a.tenant_id);
    let rule_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM casbin_rule WHERE ptype = 'p' AND v1 = $1")
            .bind(&dom)
            .fetch_one(fx.db.test_pool())
            .await
            .unwrap();
    assert!(rule_count > 0, "default Casbin policies must be seeded");

    let wallet_tenant: Uuid =
        sqlx::query_scalar("SELECT tenant_id FROM wallet_registry_entries WHERE wallet_id = $1")
            .bind(&a.wallet_id)
            .fetch_one(fx.db.test_pool())
            .await
            .unwrap();
    assert_eq!(wallet_tenant, a.tenant_id);

    fx.cleanup();
}

/// DESIGN §6 item 7: Two freshly provisioned merchants leak nothing to each other.
#[tokio::test]
async fn mt3_item7_two_freshly_provisioned_merchants_leak_nothing() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a7",
            "0x3000000000000000000000000000000000000003",
            "alpha7@okhdfcbank",
        )
        .await;
    let b = fx
        .provision_and_seed(
            "b7",
            "0x4000000000000000000000000000000000000004",
            "beta7@okhdfcbank",
        )
        .await;
    let http = client();

    // B reading A's resources also gets 404 / zero foreign rows.
    let r = http
        .get(format!("{}/api/projects/{}", fx.base, a.project_id))
        .bearer_auth(&b.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    let r = http
        .get(format!(
            "{}/api/fiat/invoices/{}",
            fx.base, a.fiat_invoice_id
        ))
        .bearer_auth(&b.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    let r = http
        .get(format!(
            "{}/api/wallet-registry/wallets/{}",
            fx.base, a.wallet_id
        ))
        .bearer_auth(&b.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    let mut mcp_b = McpClient::connect(&fx.base, &b.root_token).await;
    let mcp_res = mcp_b
        .call_tool(
            "list_project_payments",
            json!({ "project_id": a.project_id.to_string() }),
        )
        .await;
    let mcp_text = mcp_res["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(
        !mcp_text.contains(&a.crypto_order_id),
        "b root must see zero of a's payments via MCP: {mcp_res}"
    );
    let mut mcp_b_staff = McpClient::connect(&fx.base, &b.merchant_admin_token).await;
    let mcp_staff_res = mcp_b_staff
        .call_tool(
            "list_project_payments",
            json!({ "project_id": a.project_id.to_string() }),
        )
        .await;
    assert!(
        mcp_staff_res.get("error").is_some() || mcp_staff_res["result"]["isError"] == json!(true),
        "b staff must be refused on a's project via MCP: {mcp_staff_res}"
    );

    fx.cleanup();
}

/// DESIGN §6 item 8: Failed provisioning leaves no orphan rows in any table.
#[tokio::test]
async fn mt3_item8_failed_provisioning_leaves_no_rows() {
    let fx = setup_fixture().await;
    let http = client();

    let ok = http
        .post(format!("{}/api/merchants", fx.base))
        .bearer_auth(&fx.op_token)
        .json(&json!({
            "name": "First Merchant",
            "ownerEmail": "dup@test.local",
            "projectName": "First Store",
            "recipientAddress": "0x3000000000000000000000000000000000000003",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::CREATED);

    let before_tenants: i64 = sqlx::query_scalar("SELECT count(*) FROM tenants")
        .fetch_one(fx.db.test_pool())
        .await
        .unwrap();
    let before_projects: i64 = sqlx::query_scalar("SELECT count(*) FROM projects")
        .fetch_one(fx.db.test_pool())
        .await
        .unwrap();
    let before_wallets: i64 = sqlx::query_scalar("SELECT count(*) FROM wallet_registry_entries")
        .fetch_one(fx.db.test_pool())
        .await
        .unwrap();

    let fail = http
        .post(format!("{}/api/merchants", fx.base))
        .bearer_auth(&fx.op_token)
        .json(&json!({
            "name": "Should Rollback",
            "ownerEmail": "dup@test.local",
            "projectName": "Rollback Store",
            "recipientAddress": "0x4000000000000000000000000000000000000004",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(fail.status(), StatusCode::CONFLICT);

    let after_tenants: i64 = sqlx::query_scalar("SELECT count(*) FROM tenants")
        .fetch_one(fx.db.test_pool())
        .await
        .unwrap();
    let after_projects: i64 = sqlx::query_scalar("SELECT count(*) FROM projects")
        .fetch_one(fx.db.test_pool())
        .await
        .unwrap();
    let after_wallets: i64 = sqlx::query_scalar("SELECT count(*) FROM wallet_registry_entries")
        .fetch_one(fx.db.test_pool())
        .await
        .unwrap();
    assert_eq!(before_tenants, after_tenants);
    assert_eq!(before_projects, after_projects);
    assert_eq!(before_wallets, after_wallets);

    let orphan_row = sqlx::query("SELECT id FROM tenants WHERE name = 'Should Rollback'")
        .fetch_optional(fx.db.test_pool())
        .await
        .unwrap();
    assert!(orphan_row.is_none());

    fx.cleanup();
}
