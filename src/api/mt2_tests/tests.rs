//! MT-2 acceptance tests (DESIGN §6 items 6, 7, 8 + D3/D5 + G-5).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::fiat_tests::{client, test_db_url};
use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, sha256_hex, SessionClaims};
use crate::db::NodeDb;

struct Mt2Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    db: NodeDb,
    op_tenant_id: Uuid,
    op_token: String,
    signing_bytes: Vec<u8>,
}

impl Mt2Fixture {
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
}

async fn setup_operator_fixture() -> Mt2Fixture {
    let url = test_db_url();
    let suffix = format!("mt2_{}", Uuid::new_v4().simple());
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

    let signing_bytes: Vec<u8> = std::iter::repeat_n(11_u8, 32).collect();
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
    let fx = Mt2Fixture {
        base,
        server,
        secrets_dir,
        db,
        op_tenant_id: op_tenant.id,
        op_token: String::new(),
        signing_bytes,
    };
    let op_token = fx
        .token_for(op_tenant.id, op_root.id, &op_root.email, "root")
        .await;
    Mt2Fixture { op_token, ..fx }
}

async fn provision_merchant(
    http: &reqwest::Client,
    base: &str,
    op_token: &str,
    name: &str,
    email: &str,
    project_name: &str,
    recipient: &str,
) -> (StatusCode, Value) {
    let resp = http
        .post(format!("{base}/api/merchants"))
        .bearer_auth(op_token)
        .json(&json!({
            "name": name,
            "ownerEmail": email,
            "projectName": project_name,
            "recipientAddress": recipient,
        }))
        .send()
        .await
        .expect("provision request");
    let status = resp.status();
    let body: Value = resp.json().await.expect("provision json");
    (status, body)
}

#[tokio::test]
async fn mt2_item6_provisioning_completeness() {
    let fx = setup_operator_fixture().await;
    let http = client();

    let (status, body) = provision_merchant(
        &http,
        &fx.base,
        &fx.op_token,
        "Merchant Alpha",
        "alpha-owner@test.local",
        "Alpha Store",
        "0x3000000000000000000000000000000000000003",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "provision alpha: {body}");

    let tenant_id: Uuid = body["tenant"]["id"]
        .as_str()
        .expect("tenant id")
        .parse()
        .expect("uuid");
    let owner_id: Uuid = body["owner"]["id"]
        .as_str()
        .expect("owner id")
        .parse()
        .expect("uuid");
    let project_id: Uuid = body["project"]["id"]
        .as_str()
        .expect("project id")
        .parse()
        .expect("uuid");
    let api_key = body["apiKey"].as_str().expect("apiKey returned once");
    assert!(api_key.starts_with("sr_live_"), "apiKey prefix: {api_key}");
    assert_eq!(body["tenant"]["mode"], "merchant");
    assert_eq!(
        body["tenant"]["operatorCollector"],
        "0x2000000000000000000000000000000000000002"
    );
    assert_eq!(body["owner"]["role"], "root");
    assert!(
        body["walletEntry"]["id"].as_str().is_some(),
        "walletEntry created: {body}"
    );
    assert_eq!(body["walletEntry"]["scope"]["scope"], "merchant");
    assert_eq!(
        body["walletEntry"]["scope"]["merchant_id"],
        project_id.to_string()
    );

    // DB checks: project API key hash stored, reset token + email outbox present,
    // casbin_rule seeded (without D5 node-scope resources), wallet_registry_entries has tenant_id,
    // audit_logs has merchant.provisioned in both tenants.
    let found_proj = fx
        .db
        .find_project_by_api_key_hash(&sha256_hex(api_key))
        .await
        .expect("find project by api key")
        .expect("project exists");
    assert_eq!(found_proj.id, project_id);
    assert_eq!(found_proj.tenant_id, tenant_id);

    let reset_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM password_reset_tokens WHERE tenant_id = $1 AND user_id = $2",
    )
    .bind(tenant_id)
    .bind(owner_id)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("reset token count");
    assert_eq!(reset_count, 1);

    let outbox_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM email_outbox WHERE recipient = 'alpha-owner@test.local' AND template = 'password_reset'",
    )
    .fetch_one(fx.db.test_pool())
    .await
    .expect("outbox count");
    assert_eq!(outbox_count, 1);

    let wallet_tenant: Option<Uuid> =
        sqlx::query_scalar("SELECT tenant_id FROM wallet_registry_entries WHERE merchant_id = $1")
            .bind(project_id.to_string())
            .fetch_one(fx.db.test_pool())
            .await
            .expect("wallet tenant_id");
    assert_eq!(wallet_tenant, Some(tenant_id));

    let tenant_dom = format!("tenant:{tenant_id}");
    let d5_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM casbin_rule
         WHERE ptype = 'p' AND v1 = $1
           AND v2 IN ('secret_rotation', 'collector', 'remote_patch', 'sweep')",
    )
    .bind(&tenant_dom)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("d5 casbin count");
    assert_eq!(
        d5_count, 0,
        "merchant tenant must not be seeded D5 policies"
    );

    let proj_dom = format!("tenant:{tenant_id}:project:*");
    let proj_policy_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM casbin_rule WHERE ptype = 'p' AND v1 = $1")
            .bind(&proj_dom)
            .fetch_one(fx.db.test_pool())
            .await
            .expect("project casbin count");
    assert!(
        proj_policy_count > 0,
        "project-scope defaults must be seeded"
    );

    for tid in [fx.op_tenant_id, tenant_id] {
        let audit_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_logs WHERE tenant_id = $1 AND action = 'merchant.provisioned'",
        )
        .bind(tid)
        .fetch_one(fx.db.test_pool())
        .await
        .expect("audit count");
        assert_eq!(
            audit_count, 1,
            "missing merchant.provisioned audit in {tid}"
        );
    }

    // Membership-free owner access via tenant root.
    let alpha_token = fx
        .token_for(tenant_id, owner_id, "alpha-owner@test.local", "root")
        .await;
    let resp = http
        .get(format!("{}/api/projects/{project_id}", fx.base))
        .bearer_auth(&alpha_token)
        .send()
        .await
        .expect("get own project");
    assert_eq!(resp.status(), StatusCode::OK);

    fx.cleanup();
}

#[tokio::test]
async fn mt2_item7_cross_tenant_isolation_and_d3_d5() {
    let fx = setup_operator_fixture().await;
    let http = client();

    let (st_a, a) = provision_merchant(
        &http,
        &fx.base,
        &fx.op_token,
        "Merchant A",
        "a-owner@test.local",
        "Project A",
        "0x3000000000000000000000000000000000000003",
    )
    .await;
    assert_eq!(st_a, StatusCode::CREATED, "A: {a}");

    let (st_b, b) = provision_merchant(
        &http,
        &fx.base,
        &fx.op_token,
        "Merchant B",
        "b-owner@test.local",
        "Project B",
        "0x4000000000000000000000000000000000000004",
    )
    .await;
    assert_eq!(st_b, StatusCode::CREATED, "B: {b}");

    let a_tenant: Uuid = a["tenant"]["id"].as_str().unwrap().parse().unwrap();
    let a_owner: Uuid = a["owner"]["id"].as_str().unwrap().parse().unwrap();
    let a_proj = a["project"]["id"].as_str().unwrap();
    let b_proj = b["project"]["id"].as_str().unwrap();
    let b_wallet = b["walletEntry"]["id"].as_str().unwrap();

    let a_token = fx
        .token_for(a_tenant, a_owner, "a-owner@test.local", "root")
        .await;

    // A reading B's project or wallet -> 404 Not Found.
    let get_b_proj = http
        .get(format!("{}/api/projects/{b_proj}", fx.base))
        .bearer_auth(&a_token)
        .send()
        .await
        .unwrap();
    assert_eq!(get_b_proj.status(), StatusCode::NOT_FOUND);

    let get_b_wallet = http
        .get(format!(
            "{}/api/wallet-registry/wallets/{b_wallet}",
            fx.base
        ))
        .bearer_auth(&a_token)
        .send()
        .await
        .unwrap();
    assert_eq!(get_b_wallet.status(), StatusCode::NOT_FOUND);

    // A's lists contain zero of B's records.
    let a_projects: Value = http
        .get(format!("{}/api/projects", fx.base))
        .bearer_auth(&a_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let a_proj_ids: Vec<&str> = a_projects["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(a_proj_ids.contains(&a_proj));
    assert!(!a_proj_ids.contains(&b_proj));

    let a_wallets: Value = http
        .get(format!("{}/api/wallet-registry/wallets", fx.base))
        .bearer_auth(&a_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let a_wallet_ids: Vec<&str> = a_wallets["wallets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["id"].as_str())
        .collect();
    assert!(!a_wallet_ids.contains(&b_wallet));

    let a_audit: Value = http
        .get(format!("{}/api/wallet-registry/audit", fx.base))
        .bearer_auth(&a_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let a_audit_wallets: Vec<&str> = a_audit["audit"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["walletId"].as_str())
        .collect();
    assert!(!a_audit_wallets.contains(&b_wallet));

    // D3: Operator sees both A and B.
    let op_projects: Value = http
        .get(format!("{}/api/projects", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let op_proj_ids: Vec<&str> = op_projects["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(op_proj_ids.contains(&a_proj));
    assert!(op_proj_ids.contains(&b_proj));

    // D5: Merchant A cannot call node-scope endpoints.
    for (method, path) in [
        ("POST", "/api/merchants"),
        ("GET", "/api/secrets"),
        ("GET", "/api/sweeps"),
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
        let resp = req.bearer_auth(&a_token).send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "D5 must forbid merchant root on {method} {path}"
        );
    }

    fx.cleanup();
}

#[tokio::test]
async fn mt2_item8_failed_provisioning_rolls_back_atomically() {
    let fx = setup_operator_fixture().await;
    let http = client();

    let (st1, _) = provision_merchant(
        &http,
        &fx.base,
        &fx.op_token,
        "Merchant First",
        "dup@test.local",
        "First Store",
        "0x3000000000000000000000000000000000000003",
    )
    .await;
    assert_eq!(st1, StatusCode::CREATED);

    let counts_before = table_counts(&fx.db).await;

    // Duplicate owner email must fail and roll back everything.
    let (st2, body2) = provision_merchant(
        &http,
        &fx.base,
        &fx.op_token,
        "Merchant Second",
        "dup@test.local",
        "Second Store",
        "0x4000000000000000000000000000000000000004",
    )
    .await;
    assert_eq!(st2, StatusCode::CONFLICT, "duplicate email: {body2}");

    let counts_after = table_counts(&fx.db).await;
    assert_eq!(
        counts_before, counts_after,
        "failed provisioning must roll back every table"
    );

    fx.cleanup();
}

async fn table_counts(db: &NodeDb) -> Vec<i64> {
    let tables = [
        "tenants",
        "users",
        "projects",
        "casbin_rule",
        "rbac_policy_state",
        "password_reset_tokens",
        "wallet_registry_entries",
        "wallet_registry_audit",
    ];
    let mut out = Vec::with_capacity(tables.len());
    for t in tables {
        let row = sqlx::query(&format!("SELECT count(*) AS c FROM {t}"))
            .fetch_one(db.test_pool())
            .await
            .expect("count table");
        out.push(row.get("c"));
    }
    out
}

#[tokio::test]
async fn mt2_regression_merchant_root_can_disable_and_enable_own_project() {
    let fx = setup_operator_fixture().await;
    let http = client();

    let (status, body) = provision_merchant(
        &http,
        &fx.base,
        &fx.op_token,
        "Merchant Toggle",
        "toggle-owner@test.local",
        "Toggle Store",
        "0x3000000000000000000000000000000000000003",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "provision: {body}");

    let tenant_id: Uuid = body["tenant"]["id"].as_str().unwrap().parse().unwrap();
    let owner_id: Uuid = body["owner"]["id"].as_str().unwrap().parse().unwrap();
    let project_id = body["project"]["id"].as_str().unwrap();
    let merch_token = fx
        .token_for(tenant_id, owner_id, "toggle-owner@test.local", "root")
        .await;

    let disable_resp = http
        .post(format!("{}/api/projects/{project_id}/disable", fx.base))
        .bearer_auth(&merch_token)
        .send()
        .await
        .expect("disable own project");
    assert_eq!(
        disable_resp.status(),
        StatusCode::OK,
        "merchant root must be able to disable own project"
    );

    let enable_resp = http
        .post(format!("{}/api/projects/{project_id}/enable", fx.base))
        .bearer_auth(&merch_token)
        .send()
        .await
        .expect("enable own project");
    assert_eq!(
        enable_resp.status(),
        StatusCode::OK,
        "merchant root must be able to re-enable own project"
    );

    fx.cleanup();
}

#[tokio::test]
async fn mt2_regression_merchant_root_cannot_provision_while_operator_can() {
    let fx = setup_operator_fixture().await;
    let http = client();

    let (status, body) = provision_merchant(
        &http,
        &fx.base,
        &fx.op_token,
        "Merchant Caller",
        "caller-owner@test.local",
        "Caller Store",
        "0x3000000000000000000000000000000000000003",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "operator provision: {body}");

    let tenant_id: Uuid = body["tenant"]["id"].as_str().unwrap().parse().unwrap();
    let owner_id: Uuid = body["owner"]["id"].as_str().unwrap().parse().unwrap();
    let merch_token = fx
        .token_for(tenant_id, owner_id, "caller-owner@test.local", "root")
        .await;

    let (rogue_status, rogue_body) = provision_merchant(
        &http,
        &fx.base,
        &merch_token,
        "Rogue Merchant",
        "rogue-owner@test.local",
        "Rogue Store",
        "0x4000000000000000000000000000000000000004",
    )
    .await;
    assert_eq!(
        rogue_status,
        StatusCode::FORBIDDEN,
        "merchant root must be forbidden from provisioning: {rogue_body}"
    );

    fx.cleanup();
}

#[tokio::test]
async fn mt2_regression_bsc_provisioned_wallet_uses_usdt() {
    let url = test_db_url();
    let suffix = format!("mt2_bsc_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");

    let (op_tenant, op_root) = db
        .create_initial_setup(
            "Operator BSC",
            "operator",
            "0x2000000000000000000000000000000000000002",
            "op-bsc@test.local",
            "test-password-hash",
        )
        .await
        .expect("create operator setup");

    let signing_bytes: Vec<u8> = std::iter::repeat_n(11_u8, 32).collect();
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        signing_bytes.clone(),
    );
    {
        let state_mut = Arc::get_mut(&mut state).expect("unique test state");
        state_mut.db = db.clone();
        state_mut.factories.insert(
            97,
            sweeproute_core::evm::parse_address("0x1000000000000000000000000000000000000001")
                .expect("factory"),
        );
    }
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    let fx = Mt2Fixture {
        base,
        server,
        secrets_dir,
        db,
        op_tenant_id: op_tenant.id,
        op_token: String::new(),
        signing_bytes,
    };
    let op_token = fx
        .token_for(op_tenant.id, op_root.id, &op_root.email, "root")
        .await;

    let http = client();
    let (status, body) = provision_merchant(
        &http,
        &fx.base,
        &op_token,
        "Merchant BSC",
        "bsc-owner@test.local",
        "BSC Store",
        "0x3000000000000000000000000000000000000003",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "bsc provision: {body}");
    assert_eq!(body["walletEntry"]["kind"]["chain"], "bsc");
    assert_eq!(body["walletEntry"]["currency"], "USDT");

    fx.cleanup();
}
