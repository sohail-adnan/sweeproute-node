//! Negative and zero amount HTTP-layer tests (audit NA-1, tests 1-5, 17-19, 21).
//!
//! Scratch Postgres + real HTTP server: every test hits the production
//! axum routes, never test-only structs.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         amount tests must not silently skip",
    )
}

struct Fixture {
    db: NodeDb,
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    tenant_id: Uuid,
    project_id: Uuid,
    api_key: String,
    token: String,
}

impl Fixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn fixture() -> Fixture {
    let url = test_db_url();
    let suffix = format!("amounts_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root_row) = db
        .create_initial_setup(
            "tenant-amounts",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-amounts@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let api_key = format!("sr_test_{}", Uuid::new_v4().simple());
    let project = db
        .create_project(
            tenant.id,
            "Amounts Project",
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
    let family_id = db
        .create_refresh_family(
            tenant.id,
            root_row.id,
            &crate::auth::sha256_hex(&format!("refresh-amounts-{}", root_row.id)),
            1,
        )
        .await
        .expect("create session family");
    let session_secret: Vec<u8> = (0u8..32).map(|i| i.wrapping_add(17)).collect();
    let token = issue_session_token(
        &session_secret,
        &SessionClaims {
            user_id: root_row.id,
            tenant_id: tenant.id,
            email: "root-amounts@test.local".to_string(),
            role: "root".to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token");
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    state_mut.factories.insert(
        84532,
        sweeproute_core::evm::parse_address("0x1000000000000000000000000000000000000001")
            .expect("factory address"),
    );
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        db,
        base,
        server,
        secrets_dir,
        tenant_id: tenant.id,
        project_id: project.id,
        api_key,
        token,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

#[tokio::test]
async fn invoice_create_session_negative_base_amount_rejected() {
    let fx = fixture().await;
    let resp = client()
        .post(format!("{}/api/payments", fx.base))
        .bearer_auth(&fx.token)
        .json(&json!({
            "projectId": fx.project_id,
            "chainId": 84532,
            "orderId": "neg-session-1",
            "baseAmount": "-5"
        }))
        .send()
        .await
        .expect("session create payment");
    // N-O1: garde boundary failures on converted routes return
    // the stable 422 shape, not the pre-conversion 400.
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert!(
        payments.is_empty(),
        "negative baseAmount must create no row"
    );
    fx.cleanup();
}

#[tokio::test]
async fn invoice_create_session_zero_base_amount_rejected() {
    let fx = fixture().await;
    let resp = client()
        .post(format!("{}/api/payments", fx.base))
        .bearer_auth(&fx.token)
        .json(&json!({
            "projectId": fx.project_id,
            "chainId": 84532,
            "orderId": "zero-session-1",
            "baseAmount": "0"
        }))
        .send()
        .await
        .expect("session create payment");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert!(payments.is_empty(), "zero baseAmount must create no row");
    fx.cleanup();
}

#[tokio::test]
async fn invoice_create_api_key_negative_base_amount_rejected() {
    let fx = fixture().await;
    let resp = client()
        .post(format!("{}/api/v1/invoices", fx.base))
        .header("x-api-key", &fx.api_key)
        .json(&json!({
            "chainId": 84532,
            "orderId": "neg-apikey-1",
            "baseAmount": "-5"
        }))
        .send()
        .await
        .expect("api key create invoice");
    // N-O1: garde boundary failures on converted routes return
    // the stable 422 shape (field/code/message), not the
    // pre-conversion 400.
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: serde_json::Value = resp.json().await.expect("422 body is JSON");
    assert_eq!(body["errors"][0]["field"], "baseAmount");
    assert_eq!(body["errors"][0]["code"], "invalid_amount");
    assert!(body["errors"][0]["message"].is_string());
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert!(
        payments.is_empty(),
        "negative baseAmount must create no row"
    );
    fx.cleanup();
}

#[tokio::test]
async fn invoice_create_api_key_zero_base_amount_rejected() {
    let fx = fixture().await;
    let resp = client()
        .post(format!("{}/api/v1/invoices", fx.base))
        .header("x-api-key", &fx.api_key)
        .json(&json!({
            "chainId": 84532,
            "orderId": "zero-apikey-1",
            "baseAmount": "0"
        }))
        .send()
        .await
        .expect("api key create invoice");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert!(payments.is_empty(), "zero baseAmount must create no row");
    fx.cleanup();
}

#[tokio::test]
async fn invoice_create_base_amount_string_edges_rejected() {
    let fx = fixture().await;
    for (idx, bad) in ["-0", "5-", "  -5  ", "5.5"].iter().enumerate() {
        let resp = client()
            .post(format!("{}/api/payments", fx.base))
            .bearer_auth(&fx.token)
            .json(&json!({
                "projectId": fx.project_id,
                "chainId": 84532,
                "orderId": format!("edge-{idx}"),
                "baseAmount": bad
            }))
            .send()
            .await
            .expect("edge create payment");
        // N-O1: unparseable amounts fail garde at the boundary of
        // a converted route, so the status is the stable 422.
        assert_eq!(
            resp.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "expected 422 for baseAmount={bad:?}"
        );
    }
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert!(payments.is_empty());
    fx.cleanup();
}

#[cfg(feature = "sweeper")]
#[tokio::test]
async fn sweep_setting_amount_strings_validated() {
    let fx = fixture().await;
    let url = format!("{}/api/projects/{}/sweep-settings", fx.base, fx.project_id);

    // Negative minSweepAmount -> 400
    let resp = client()
        .put(&url)
        .bearer_auth(&fx.token)
        .json(&json!({
            "chainId": 84532,
            "minSweepAmount": "-5",
            "addressActivationBalance": "0"
        }))
        .send()
        .await
        .expect("negative minSweepAmount");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Non-numeric minSweepAmount -> 400
    let resp = client()
        .put(&url)
        .bearer_auth(&fx.token)
        .json(&json!({
            "chainId": 84532,
            "minSweepAmount": "abc",
            "addressActivationBalance": "0"
        }))
        .send()
        .await
        .expect("alpha minSweepAmount");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Negative addressActivationBalance -> 400
    let resp = client()
        .put(&url)
        .bearer_auth(&fx.token)
        .json(&json!({
            "chainId": 84532,
            "minSweepAmount": "0",
            "addressActivationBalance": "-1"
        }))
        .send()
        .await
        .expect("negative addressActivationBalance");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // "0" is a legitimate zero minimum -> 200
    let resp = client()
        .put(&url)
        .bearer_auth(&fx.token)
        .json(&json!({
            "chainId": 84532,
            "minSweepAmount": "0",
            "addressActivationBalance": "0"
        }))
        .send()
        .await
        .expect("zero minSweepAmount");
    assert_eq!(resp.status(), StatusCode::OK);
    fx.cleanup();
}

#[cfg(feature = "sweeper")]
#[tokio::test]
async fn sweep_setting_contract_rate_bps_range() {
    let fx = fixture().await;
    let url = format!("{}/api/projects/{}/sweep-settings", fx.base, fx.project_id);

    for bad in [-1_i16, 10001_i16] {
        let resp = client()
            .put(&url)
            .bearer_auth(&fx.token)
            .json(&json!({
                "chainId": 84532,
                "contractRateBps": bad
            }))
            .send()
            .await
            .expect("out of range contractRateBps");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for contractRateBps={bad}"
        );
    }

    for ok in [0_i16, 10000_i16] {
        let resp = client()
            .put(&url)
            .bearer_auth(&fx.token)
            .json(&json!({
                "chainId": 84532,
                "contractRateBps": ok
            }))
            .send()
            .await
            .expect("valid contractRateBps");
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "expected 200 for contractRateBps={ok}"
        );
    }
    fx.cleanup();
}

#[tokio::test]
async fn project_create_negative_operator_fee_bps_rejected() {
    let fx = fixture().await;
    for bad in [-1_i16, 1501_i16] {
        let resp = client()
            .post(format!("{}/api/projects", fx.base))
            .bearer_auth(&fx.token)
            .json(&json!({
                "name": format!("Proj {bad}"),
                "recipientAddress": "0x1000000000000000000000000000000000000003",
                "operatorFeeBps": bad
            }))
            .send()
            .await
            .expect("create project");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for operatorFeeBps={bad}"
        );
    }
    fx.cleanup();
}

#[tokio::test]
async fn checkout_page_accepts_no_amount_input() {
    let fx = fixture().await;
    let create = client()
        .post(format!("{}/api/payments", fx.base))
        .bearer_auth(&fx.token)
        .json(&json!({
            "projectId": fx.project_id,
            "chainId": 84532,
            "orderId": "checkout-pin-1",
            "baseAmount": "50000000"
        }))
        .send()
        .await
        .expect("create payment");
    assert_eq!(create.status(), StatusCode::CREATED);
    let created: Value = create.json().await.expect("created json");
    let payment_id = created["payment"]["id"].as_str().expect("payment id");

    // Public checkout GET returns the stored amount.
    let get_resp = client()
        .get(format!("{}/api/checkout/{payment_id}", fx.base))
        .send()
        .await
        .expect("get public checkout");
    assert_eq!(get_resp.status(), StatusCode::OK);
    let checkout: Value = get_resp.json().await.expect("checkout json");
    assert_eq!(checkout["payment"]["expectedAmount"], json!("50000000"));

    // No POST route on /api/checkout/{id} accepts an amount from the payer.
    let post_resp = client()
        .post(format!("{}/api/checkout/{payment_id}", fx.base))
        .json(&json!({ "amount": "-100", "baseAmount": "-100" }))
        .send()
        .await
        .expect("post public checkout");
    assert!(
        matches!(
            post_resp.status(),
            StatusCode::METHOD_NOT_ALLOWED | StatusCode::NOT_FOUND
        ),
        "unexpected status on POST /api/checkout/{{id}}: {}",
        post_resp.status()
    );
    fx.cleanup();
}
