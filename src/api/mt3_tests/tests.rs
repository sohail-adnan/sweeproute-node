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

#[path = "items_1_4/tests.rs"]
mod items_1_4;
#[path = "items_5_8/tests.rs"]
mod items_5_8;
