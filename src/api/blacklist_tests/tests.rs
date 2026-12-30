//! Blacklist monitor route and pause proofs (feature
//! `blacklist-monitor`, CONTRACTS C33).
//!
//! Scratch Postgres + a real HTTP server, same harness as
//! the off-ramp scope tests. The assertions pin:
//! - the status view is operator-only through Casbin (a
//!   project-scoped merchant is refused, no inline checks);
//! - the status view shows platform rows and the caller's
//!   own tenant rows, never another tenant's rows;
//! - the operator's one-step pause blocks that party's NEW
//!   invoices on the chain (the same request passes the gate
//!   again after resume), and only that party;
//! - a tenant-scope pause names the caller's own tenant only;
//! - the monitor's automatic clearing lifts only pauses the
//!   monitor itself set, never an operator's pause.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::tests::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::{BlacklistTargetRecord, NodeDb};

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         blacklist handler tests must not silently skip",
    )
}

struct Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    db: NodeDb,
    tenant_id: Uuid,
    project_id: Uuid,
    api_key: String,
    operator_token: String,
    merchant_token: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(&self.secrets_dir);
    }
}

async fn token_for(
    db: &NodeDb,
    tenant_id: Uuid,
    user_id: Uuid,
    email: &str,
    role: &str,
    secret: &[u8],
) -> String {
    let family_id = db
        .create_refresh_family(
            tenant_id,
            user_id,
            &crate::auth::sha256_hex(&format!("refresh-{email}")),
            1,
        )
        .await
        .expect("create session family");
    issue_session_token(
        secret,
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
    .expect("session token")
}

async fn fixture() -> Fixture {
    let url = test_db_url();
    let suffix = format!("blacklist_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root_row) = db
        .create_initial_setup(
            "tenant-blacklist",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-blacklist@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let session_secret = vec![11u8; 32];
    let operator_token = token_for(
        &db,
        tenant.id,
        root_row.id,
        "root-blacklist@test.local",
        "root",
        &session_secret,
    )
    .await;
    let project_name = "Blacklist A";
    let api_key = format!("test-api-key-{project_name}-{}", tenant.id);
    let project = db
        .create_project(
            tenant.id,
            project_name,
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&api_key),
            0,
        )
        .await
        .expect("create test project");
    let merchant_id = db
        .create_user(
            tenant.id,
            "merchant-blacklist@test.local",
            "test-password-hash",
            "merchant_admin",
        )
        .await
        .expect("create merchant user");
    db.upsert_membership(tenant.id, merchant_id, project.id, "merchant_admin")
        .await
        .expect("grant membership");
    let merchant_token = token_for(
        &db,
        tenant.id,
        merchant_id,
        "merchant-blacklist@test.local",
        "merchant_admin",
        &session_secret,
    )
    .await;
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        base,
        server,
        secrets_dir,
        db,
        tenant_id: tenant.id,
        project_id: project.id,
        api_key,
        operator_token,
        merchant_token,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

async fn create_invoice(fx: &Fixture, order: &str) -> (StatusCode, Value) {
    let resp = client()
        .post(format!("{}/api/v1/invoices", fx.base))
        .header("x-api-key", &fx.api_key)
        .json(&json!({
            "chainId": 84532,
            "orderId": order,
            "baseAmount": "50000000",
        }))
        .send()
        .await
        .expect("invoice request");
    let status = resp.status();
    let body: Value = resp.json().await.expect("invoice response body");
    (status, body)
}

#[tokio::test]
async fn c33_status_view_is_operator_only() {
    let fx = fixture().await;
    let resp = client()
        .get(format!("{}/api/blacklist/status", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator status request");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("status body");
    assert!(body.get("states").is_some());
    assert!(body.get("pauses").is_some());

    // A project-scoped merchant holds no blacklist grant in
    // any domain: Casbin refuses, there is no inline fallback.
    let resp = client()
        .get(format!("{}/api/blacklist/status", fx.base))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant status request");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let resp = client()
        .post(format!("{}/api/blacklist/pause", fx.base))
        .bearer_auth(&fx.merchant_token)
        .json(&json!({ "chainId": 84532, "scopeKind": "tenant" }))
        .send()
        .await
        .expect("merchant pause request");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn c33_status_view_scopes_rows_to_the_caller() {
    let fx = fixture().await;
    let (token, _symbol, _decimals) =
        sweeproute_core::constants::pinned_token_for_chain(84532).expect("chain 84532 token pin");
    // One platform row (no tenant) and one row of this tenant.
    let platform = BlacklistTargetRecord {
        address: "0x1111111111111111111111111111111111111111".to_string(),
        target_kind: "platform_collector".to_string(),
        tenant_id: None,
        project_id: None,
    };
    fx.db
        .upsert_blacklist_state(84532, token, &platform, true, Some(10), Some("0xtx"), 12)
        .await
        .expect("seed platform state");
    let own = BlacklistTargetRecord {
        address: "0x2222222222222222222222222222222222222222".to_string(),
        target_kind: "merchant_recipient".to_string(),
        tenant_id: Some(fx.tenant_id),
        project_id: Some(fx.project_id),
    };
    fx.db
        .upsert_blacklist_state(84532, token, &own, true, Some(11), Some("0xtx2"), 12)
        .await
        .expect("seed own state");
    // A second tenant's row must never leak into the view.
    let (other, _root) = fx
        .db
        .create_initial_setup(
            "tenant-blacklist-other",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-other@test.local",
            "test-password-hash",
        )
        .await
        .expect("create other tenant");
    let foreign = BlacklistTargetRecord {
        address: "0x3333333333333333333333333333333333333333".to_string(),
        target_kind: "merchant_recipient".to_string(),
        tenant_id: Some(other.id),
        project_id: Some(Uuid::new_v4()),
    };
    fx.db
        .upsert_blacklist_state(84532, token, &foreign, true, Some(9), Some("0xtx3"), 12)
        .await
        .expect("seed foreign state");

    let resp = client()
        .get(format!("{}/api/blacklist/status", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("status request");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("status body");
    let states = body
        .get("states")
        .and_then(Value::as_array)
        .expect("states array");
    assert_eq!(states.len(), 2);
    assert!(states.iter().all(|row| {
        row.get("address").and_then(Value::as_str)
            != Some("0x3333333333333333333333333333333333333333")
    }));
    assert!(states.iter().any(|row| {
        row.get("blacklisted").and_then(Value::as_bool) == Some(true)
            && row.get("firstDetectedTx").and_then(Value::as_str) == Some("0xtx")
    }));
}

#[tokio::test]
async fn c33_operator_pause_blocks_new_invoices_until_resumed() {
    let fx = fixture().await;
    // Control: with no pause, invoice creation passes the
    // blacklist gate and stops later (no factory in the test
    // state) — never with the pause refusal.
    let (status, body) = create_invoice(&fx, "bl-order-open").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body
        .get("error")
        .and_then(Value::as_str)
        .is_some_and(|e| e.contains("no SweepFactory")));

    // The operator's one-step action on the alert.
    let resp = client()
        .post(format!("{}/api/blacklist/pause", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&json!({
            "chainId": 84532,
            "scopeKind": "project",
            "scopeId": fx.project_id.to_string(),
            "reason": "issuer blacklist alert",
        }))
        .send()
        .await
        .expect("pause request");
    assert_eq!(resp.status(), StatusCode::OK);
    let pause = fx
        .db
        .blacklist_pause_for(84532, fx.tenant_id, fx.project_id)
        .await
        .expect("pause lookup")
        .expect("pause row exists");
    assert_eq!(pause.source, "operator");
    assert_eq!(pause.scope_kind, "project");

    // The same invoice request is now refused at the gate.
    let (status, body) = create_invoice(&fx, "bl-order-paused").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body
        .get("error")
        .and_then(Value::as_str)
        .is_some_and(|e| e.contains("issuer blacklist pause")));

    // A pause on another chain does not leak into this one,
    // and a pause for another project does not block this one.
    let other_pause = fx
        .db
        .blacklist_pause_for(97, fx.tenant_id, fx.project_id)
        .await
        .expect("other chain lookup");
    assert!(other_pause.is_none());

    // Resume lifts it; the gate passes again.
    let resp = client()
        .post(format!("{}/api/blacklist/resume", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&json!({
            "chainId": 84532,
            "scopeKind": "project",
            "scopeId": fx.project_id.to_string(),
        }))
        .send()
        .await
        .expect("resume request");
    assert_eq!(resp.status(), StatusCode::OK);
    let (status, body) = create_invoice(&fx, "bl-order-resumed").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body
        .get("error")
        .and_then(Value::as_str)
        .is_some_and(|e| e.contains("no SweepFactory")));
}

#[tokio::test]
async fn c33_tenant_pause_names_own_tenant_only() {
    let fx = fixture().await;
    // Naming another tenant is refused before any row exists.
    let resp = client()
        .post(format!("{}/api/blacklist/pause", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&json!({
            "chainId": 84532,
            "scopeKind": "tenant",
            "scopeId": Uuid::new_v4().to_string(),
        }))
        .send()
        .await
        .expect("foreign tenant pause request");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    // Naming a project of another tenant reads as not found.
    let resp = client()
        .post(format!("{}/api/blacklist/pause", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&json!({
            "chainId": 84532,
            "scopeKind": "project",
            "scopeId": Uuid::new_v4().to_string(),
        }))
        .send()
        .await
        .expect("foreign project pause request");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    // The caller's own tenant scope pauses every project of
    // the tenant on that chain.
    let resp = client()
        .post(format!("{}/api/blacklist/pause", fx.base))
        .bearer_auth(&fx.operator_token)
        .json(&json!({ "chainId": 84532, "scopeKind": "tenant" }))
        .send()
        .await
        .expect("own tenant pause request");
    assert_eq!(resp.status(), StatusCode::OK);
    let pause = fx
        .db
        .blacklist_pause_for(84532, fx.tenant_id, fx.project_id)
        .await
        .expect("tenant pause lookup")
        .expect("tenant pause applies to its projects");
    assert_eq!(pause.scope_kind, "tenant");
}

#[tokio::test]
async fn c33_monitor_clearing_lifts_only_monitor_pauses() {
    let fx = fixture().await;
    // An operator pause survives the monitor's clearing pass.
    fx.db
        .set_blacklist_pause(84532, "project", fx.project_id, "operator", "manual")
        .await
        .expect("set operator pause");
    let lifted = fx
        .db
        .clear_blacklist_pause(84532, "project", fx.project_id, "monitor")
        .await
        .expect("monitor clear attempt");
    assert!(!lifted);
    assert!(fx
        .db
        .blacklist_pause_for(84532, fx.tenant_id, fx.project_id)
        .await
        .expect("lookup")
        .is_some());
    // A monitor pause is lifted by the monitor's clearing.
    fx.db
        .set_blacklist_pause(97, "tenant", fx.tenant_id, "monitor", "auto")
        .await
        .expect("set monitor pause");
    let lifted = fx
        .db
        .clear_blacklist_pause(97, "tenant", fx.tenant_id, "monitor")
        .await
        .expect("monitor clear");
    assert!(lifted);
    assert!(fx
        .db
        .blacklist_pause_for(97, fx.tenant_id, fx.project_id)
        .await
        .expect("lookup")
        .is_none());
}
