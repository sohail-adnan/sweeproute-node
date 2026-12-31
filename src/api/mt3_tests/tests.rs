//! MT-3 Full Tenant Isolation Suite (DESIGN §6, items 1–8).
//!
//! Two merchants (A and B) are provisioned through the MT-2 provisioning API
//! (`POST /api/merchants`), never via raw tenant/project inserts. Every surface
//! — invoices (crypto + fiat), payments, wallet registry, projects, Gmail
//! channel, and MCP tools — is tested for cross-tenant isolation, operator
//! node-scope visibility, D5/RBAC refusals, Casbin adapter persistence across
//! restarts, provisioning completeness, and atomic rollback on failure.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use super::fiat_tests::{client, test_db_url};
use super::mcp_isolation_tests::McpClient;
use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, sha256_hex, SessionClaims};
use crate::db::NodeDb;

struct ProvisionedSide {
    tenant_id: Uuid,
    owner_user_id: Uuid,
    owner_email: String,
    project_id: Uuid,
    wallet_id: String,
    root_token: String,
    merchant_admin_token: String,
    crypto_order_id: String,
    fiat_invoice_id: Uuid,
    gmail_connection_id: Uuid,
}

struct Mt3Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    db: NodeDb,
    op_token: String,
    signing_bytes: Vec<u8>,
}

impl Mt3Fixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }

    async fn token_for(&self, tenant_id: Uuid, user_id: Uuid, email: &str, role: &str) -> String {
        let family_id = self
            .db
            .create_refresh_family(
                tenant_id,
                user_id,
                &sha256_hex(&format!("refresh-{user_id}-{}", Uuid::new_v4())),
                1,
            )
            .await
            .expect("create refresh family");
        issue_session_token(
            &self.signing_bytes,
            &SessionClaims {
                user_id,
                tenant_id,
                email: email.to_string(),
                role: role.to_string(),
                family_id: Some(family_id),
                exp: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("system time")
                    .as_secs()
                    + 600,
            },
        )
        .expect("issue session token")
    }

    async fn provision_and_seed(&self, label: &str, recipient: &str, vpa: &str) -> ProvisionedSide {
        let http = client();
        let email = format!("owner-{label}@test.local");
        let resp = http
            .post(format!("{}/api/merchants", self.base))
            .bearer_auth(&self.op_token)
            .json(&json!({
                "name": format!("Merchant {label}"),
                "ownerEmail": email,
                "projectName": format!("Store {label}"),
                "recipientAddress": recipient,
            }))
            .send()
            .await
            .expect("provision request");
        assert_eq!(resp.status(), StatusCode::CREATED, "provision {label}");
        let body: Value = resp.json().await.expect("provision json");

        let tenant_id: Uuid = body["tenant"]["id"].as_str().unwrap().parse().unwrap();
        let owner_user_id: Uuid = body["owner"]["id"].as_str().unwrap().parse().unwrap();
        let project_id: Uuid = body["project"]["id"].as_str().unwrap().parse().unwrap();
        let api_key = body["apiKey"].as_str().unwrap().to_string();
        let wallet_id = body["walletEntry"]["id"].as_str().unwrap().to_string();
        let root_token = self
            .token_for(tenant_id, owner_user_id, &email, "root")
            .await;

        // Also create a project-scoped merchant_admin user inside this tenant.
        let staff_email = format!("staff-{label}@test.local");
        let staff_id = self
            .db
            .create_user(
                tenant_id,
                &staff_email,
                "test-password-hash",
                "merchant_admin",
            )
            .await
            .expect("create staff user");
        self.db
            .upsert_membership(tenant_id, staff_id, project_id, "merchant_admin")
            .await
            .expect("grant staff membership");
        let merchant_admin_token = self
            .token_for(tenant_id, staff_id, &staff_email, "merchant_admin")
            .await;

        // 1. Seed a crypto invoice / payment using the provisioned API key.
        let crypto_order_id = format!("mt3-{label}-order-1");
        let inv_resp = http
            .post(format!("{}/api/v1/invoices", self.base))
            .header("x-api-key", &api_key)
            .json(&json!({
                "orderId": crypto_order_id,
                "baseAmount": "50000000",
                "chainId": 84532,
            }))
            .send()
            .await
            .expect("create crypto invoice");
        assert_eq!(
            inv_resp.status(),
            StatusCode::CREATED,
            "crypto invoice {label}"
        );

        // 2. Seed a verified fiat rail account + fiat invoice (project-scoped merchant_admin).
        let rail_resp = http
            .post(format!(
                "{}/api/projects/{project_id}/fiat/rail-accounts",
                self.base
            ))
            .bearer_auth(&merchant_admin_token)
            .json(&json!({
                "rail": "upi",
                "vpa": vpa,
                "payeeName": format!("Payee {label}"),
            }))
            .send()
            .await
            .expect("create rail account");
        assert_eq!(
            rail_resp.status(),
            StatusCode::CREATED,
            "rail account {label}"
        );
        let rail_body: Value = rail_resp.json().await.expect("rail json");
        let rail_id = rail_body["id"].as_str().expect("rail id");

        let attest_resp = http
            .post(format!(
                "{}/api/projects/{project_id}/fiat/rail-accounts/{rail_id}/attest",
                self.base
            ))
            .bearer_auth(&merchant_admin_token)
            .send()
            .await
            .expect("attest rail account");
        assert_eq!(attest_resp.status(), StatusCode::OK);

        let fiat_resp = http
            .post(format!(
                "{}/api/projects/{project_id}/fiat/invoices",
                self.base
            ))
            .bearer_auth(&merchant_admin_token)
            .json(&json!({
                "railAccountId": rail_id,
                "externalRef": format!("fiat-{label}-1"),
                "amountFiatMinor": 25000,
                "amountUsdMicros": 300000,
            }))
            .send()
            .await
            .expect("create fiat invoice");
        assert_eq!(
            fiat_resp.status(),
            StatusCode::CREATED,
            "fiat invoice {label}"
        );
        let fiat_body: Value = fiat_resp.json().await.expect("fiat json");
        let fiat_invoice_id: Uuid = fiat_body["id"].as_str().unwrap().parse().unwrap();

        // 3. Seed a Gmail connection + alert for this project.
        let conn = self
            .db
            .upsert_gmail_connection(
                tenant_id,
                Some(project_id),
                &format!("alerts-{label}@gmail.com"),
                &format!("secret://file/gmail-{label}-access"),
                &sha256_hex(&format!("gmail-{label}-access")),
                Some((
                    &format!("secret://file/gmail-{label}-refresh"),
                    &sha256_hex(&format!("gmail-{label}-refresh")),
                )),
                Some(3600),
            )
            .await
            .expect("upsert gmail connection");
        let txn_ref = format!("TXN{label}123");
        self.db
            .record_gmail_alert(
                conn.id,
                &format!("msg-{label}-1"),
                "bank@hdfcbank.net",
                Some("hdfcbank.net"),
                Some("pass"),
                Some("pass"),
                "verified",
                None,
                Some(25000),
                Some("INR"),
                Some("Test Payer"),
                Some(&txn_ref),
                "unmatched",
                None,
            )
            .await
            .expect("record gmail alert");

        ProvisionedSide {
            tenant_id,
            owner_user_id,
            owner_email: email,
            project_id,
            wallet_id,
            root_token,
            merchant_admin_token,
            crypto_order_id,
            fiat_invoice_id,
            gmail_connection_id: conn.id,
        }
    }
}

async fn setup_fixture() -> Mt3Fixture {
    let url = test_db_url();
    let suffix = format!("mt3_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");

    let (op_tenant, op_root) = db
        .create_initial_setup(
            "Operator Node",
            "operator",
            "0x2000000000000000000000000000000000000002",
            "op-root@test.local",
            "test-password-hash",
        )
        .await
        .expect("create operator setup");

    let signing_bytes: Vec<u8> = std::iter::repeat_n(17_u8, 32).collect();
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        signing_bytes.clone(),
    );
    {
        let state_mut = Arc::get_mut(&mut state).expect("unique test state");
        state_mut.db = db.clone();
        state_mut.factories.insert(
            84532,
            sweeproute_core::evm::parse_address("0x1000000000000000000000000000000000000001")
                .expect("factory"),
        );
    }
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    let fx = Mt3Fixture {
        base,
        server,
        secrets_dir,
        db,
        op_token: String::new(),
        signing_bytes,
    };
    let op_token = fx
        .token_for(op_tenant.id, op_root.id, &op_root.email, "root")
        .await;
    Mt3Fixture { op_token, ..fx }
}

/// DESIGN §6 item 1: A's credential reading B's record by id answers not-found
/// across projects, fiat invoices, wallet registry, Gmail channel, and MCP tools.
#[tokio::test]
async fn mt3_item1_cross_tenant_read_by_id_returns_not_found() {
    let fx = setup_fixture().await;
    let _a = fx
        .provision_and_seed(
            "a1",
            "0x3000000000000000000000000000000000000003",
            "alpha1@okhdfcbank",
        )
        .await;
    let b = fx
        .provision_and_seed(
            "b1",
            "0x4000000000000000000000000000000000000004",
            "beta1@okhdfcbank",
        )
        .await;
    let http = client();

    // Projects
    let r = http
        .get(format!("{}/api/projects/{}", fx.base, b.project_id))
        .bearer_auth(&_a.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND, "projects read by id");

    // Fiat invoices
    let r = http
        .get(format!(
            "{}/api/fiat/invoices/{}",
            fx.base, b.fiat_invoice_id
        ))
        .bearer_auth(&_a.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND, "fiat invoice read by id");

    // Wallet registry
    let r = http
        .get(format!(
            "{}/api/wallet-registry/wallets/{}",
            fx.base, b.wallet_id
        ))
        .bearer_auth(&_a.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND, "wallet read by id");

    // Gmail channel (gate_project refuses foreign and non-existent project ids identically with 403)
    let r = http
        .get(format!(
            "{}/api/projects/{}/fiat/gmail/connection",
            fx.base, b.project_id
        ))
        .bearer_auth(&_a.merchant_admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        StatusCode::FORBIDDEN,
        "gmail connection read by foreign project"
    );
    let r_missing = http
        .get(format!(
            "{}/api/projects/{}/fiat/gmail/connection",
            fx.base,
            Uuid::new_v4()
        ))
        .bearer_auth(&_a.merchant_admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(
        r_missing.status(),
        StatusCode::FORBIDDEN,
        "gmail connection read by unknown project"
    );

    // MCP tools (get_project)
    let mut mcp_a = McpClient::connect(&fx.base, &_a.root_token).await;
    let mcp_res = mcp_a
        .call_tool(
            "get_project",
            json!({ "project_id": b.project_id.to_string() }),
        )
        .await;
    assert_eq!(
        mcp_res["result"]["isError"],
        json!(true),
        "mcp get_project error"
    );
    assert!(
        mcp_res["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("not found"),
        "mcp get_project must report not found: {mcp_res}"
    );

    fx.cleanup();
}

/// DESIGN §6 item 2: A's lists contain zero of B's records across all 6 surfaces.
#[tokio::test]
async fn mt3_item2_list_endpoints_contain_zero_foreign_records() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a2",
            "0x3000000000000000000000000000000000000003",
            "alpha2@okhdfcbank",
        )
        .await;
    let b = fx
        .provision_and_seed(
            "b2",
            "0x4000000000000000000000000000000000000004",
            "beta2@okhdfcbank",
        )
        .await;
    let http = client();

    // Projects list
    let projs: Value = http
        .get(format!("{}/api/projects", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let proj_ids: Vec<&str> = projs["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(proj_ids.contains(&a.project_id.to_string().as_str()));
    assert!(!proj_ids.contains(&b.project_id.to_string().as_str()));

    // Payments / crypto invoices list
    let pays: Value = http
        .get(format!("{}/api/payments", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let orders: Vec<&str> = pays["payments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["orderId"].as_str())
        .collect();
    assert!(orders.contains(&a.crypto_order_id.as_str()));
    assert!(!orders.contains(&b.crypto_order_id.as_str()));

    // Fiat invoices list
    let fiats: Value = http
        .get(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let fiat_ids: Vec<&str> = fiats["invoices"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert!(fiat_ids.contains(&a.fiat_invoice_id.to_string().as_str()));
    assert!(!fiat_ids.contains(&b.fiat_invoice_id.to_string().as_str()));

    // Wallet registry list + audit
    let wallets: Value = http
        .get(format!("{}/api/wallet-registry/wallets", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let w_ids: Vec<&str> = wallets["wallets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["id"].as_str())
        .collect();
    assert!(w_ids.contains(&a.wallet_id.as_str()));
    assert!(!w_ids.contains(&b.wallet_id.as_str()));

    // Gmail connections list
    let gmails: Value = http
        .get(format!("{}/api/fiat/gmail/connections", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let g_ids: Vec<&str> = gmails["connections"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    assert!(g_ids.contains(&a.gmail_connection_id.to_string().as_str()));
    assert!(!g_ids.contains(&b.gmail_connection_id.to_string().as_str()));

    // MCP list_projects
    let mut mcp_a = McpClient::connect(&fx.base, &a.root_token).await;
    let mcp_projs = mcp_a.call_tool("list_projects", json!({})).await;
    let mcp_text = mcp_projs["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(mcp_text.contains(&a.project_id.to_string()));
    assert!(!mcp_text.contains(&b.project_id.to_string()));

    fx.cleanup();
}

/// DESIGN §6 item 3: The operator credential reads both A and B (node scope, D3).
#[tokio::test]
async fn mt3_item3_operator_reads_both_merchants() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a3",
            "0x3000000000000000000000000000000000000003",
            "alpha3@okhdfcbank",
        )
        .await;
    let b = fx
        .provision_and_seed(
            "b3",
            "0x4000000000000000000000000000000000000004",
            "beta3@okhdfcbank",
        )
        .await;
    let http = client();

    // Projects
    let projs: Value = http
        .get(format!("{}/api/projects", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let proj_ids: Vec<&str> = projs["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(proj_ids.contains(&a.project_id.to_string().as_str()));
    assert!(proj_ids.contains(&b.project_id.to_string().as_str()));

    // Payments
    let pays: Value = http
        .get(format!("{}/api/payments", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let orders: Vec<&str> = pays["payments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["orderId"].as_str())
        .collect();
    assert!(orders.contains(&a.crypto_order_id.as_str()));
    assert!(orders.contains(&b.crypto_order_id.as_str()));

    // Fiat invoices
    let fiats: Value = http
        .get(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let fiat_ids: Vec<&str> = fiats["invoices"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert!(fiat_ids.contains(&a.fiat_invoice_id.to_string().as_str()));
    assert!(fiat_ids.contains(&b.fiat_invoice_id.to_string().as_str()));

    // Wallet registry
    let wallets: Value = http
        .get(format!("{}/api/wallet-registry/wallets", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let w_ids: Vec<&str> = wallets["wallets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["id"].as_str())
        .collect();
    assert!(w_ids.contains(&a.wallet_id.as_str()));
    assert!(w_ids.contains(&b.wallet_id.as_str()));

    // Gmail connections
    let gmails: Value = http
        .get(format!("{}/api/fiat/gmail/connections", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let g_ids: Vec<&str> = gmails["connections"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    assert!(g_ids.contains(&a.gmail_connection_id.to_string().as_str()));
    assert!(g_ids.contains(&b.gmail_connection_id.to_string().as_str()));

    // MCP list_projects
    let mut mcp_op = McpClient::connect(&fx.base, &fx.op_token).await;
    let mcp_projs = mcp_op.call_tool("list_projects", json!({})).await;
    let mcp_text = mcp_projs["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(mcp_text.contains(&a.project_id.to_string()));
    assert!(mcp_text.contains(&b.project_id.to_string()));

    fx.cleanup();
}

/// DESIGN §6 item 4: Merchant credentials are refused (403) at operator-only APIs
/// (secrets, RBAC admin for project-scoped staff, provisioning, sweep controls).
#[tokio::test]
async fn mt3_item4_merchant_refused_at_operator_only_apis() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a4",
            "0x3000000000000000000000000000000000000003",
            "alpha4@okhdfcbank",
        )
        .await;
    let http = client();

    for (method, path) in [
        ("GET", "/api/secrets"),
        ("GET", "/api/sweeps"),
        ("POST", "/api/merchants"),
    ] {
        let req = match method {
            "POST" => http.post(format!("{}{path}", fx.base)).json(&json!({
                "name": "Rogue",
                "ownerEmail": "rogue@test.local",
                "projectName": "Rogue Store",
                "recipientAddress": "0x5000000000000000000000000000000000000005",
            })),
            _ => http.get(format!("{}{path}", fx.base)),
        };
        let resp = req.bearer_auth(&a.root_token).send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "merchant root must be forbidden at {method} {path}"
        );
    }

    // Project-scoped merchant staff is also refused at tenant RBAC admin endpoints.
    for path in [
        "/api/rbac/roles",
        "/api/rbac/policies",
        "/api/rbac/assignments",
    ] {
        let resp = http
            .get(format!("{}{path}", fx.base))
            .bearer_auth(&a.merchant_admin_token)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "merchant_admin must be forbidden at {path}"
        );
    }

    fx.cleanup();
}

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
