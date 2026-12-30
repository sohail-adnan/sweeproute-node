//! Whop adapter route proofs (feature `fiat-whop`,
//! CONTRACTS C39).
//!
//! Scratch Postgres + a real HTTP server + a wiremock Whop,
//! same harness as the blacklist and Gmail route tests. The
//! assertions pin the design's rules:
//! - a prohibited category is refused at connect time with
//!   the reason, and no connection row is created;
//! - connect demands the terms acknowledgement and
//!   `secret://` credential references, proves the key
//!   against the account, and stores references only;
//! - merchant scope is per project; the operator's only
//!   route is the read-only tenant list;
//! - session create prices from the fiat invoice, returns
//!   Whop's hosted URL with Whop's fees shown separately,
//!   and is idempotent per checkout;
//! - a webhook with a bad signature is a 401 that applies
//!   nothing and records nothing;
//! - a verified `payment.succeeded` confirms the invoice and
//!   closes the checkout exactly once; a duplicate delivery
//!   is acknowledged without re-applying;
//! - the fee gate (C39.E12): with no funded fee wallet the
//!   success confirms nothing — the session parks in
//!   `fee_owed` with the reason audited and the delivery
//!   released; once funded, the redelivery pulls the fee
//!   (USD 1.00 + 1%, exactly once) and only then confirms;
//! - an amount mismatch goes to review, never to confirmed;
//! - disputes land as first-class ledger states;
//! - a refund click is ledgered before the provider call and
//!   the session state follows Whop's cumulative report.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use secrecy::SecretString;
use serde_json::{json, Value};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::api::tests::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;
use crate::whop_gateway::{NodeSecretResolver, WhopEnvironment, WhopRuntime, DISCLOSURE_VERSION};

const ACCOUNT: &str = "biz_fixture";
// The fixture webhook secret (a test value, assembled from
// fragments).
const WEBHOOK_SECRET: &str = concat!("ws_test_", "webhook_secret_value");
const AMOUNT_MINOR: i64 = 1050;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         whop handler tests must not silently skip",
    )
}

struct Fixture {
    // The mock Whop must outlive the fixture: dropping the
    // MockServer shuts its HTTP server down, and provider
    // calls after that race the shutdown and fail as
    // transport errors (intermittent 502s at session create).
    _whop: MockServer,
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    db: NodeDb,
    tenant_id: Uuid,
    project_id: Uuid,
    other_project_id: Uuid,
    operator_token: String,
    merchant_token: String,
    other_merchant_token: String,
    api_key_ref: String,
    webhook_secret_ref: String,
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
    fixture_with_fee_wallet(true).await
}

/// The same fixture with an untouched wallet registry: no
/// funded operator main wallet exists, so no fee pull can
/// be recorded (the fee-gate failure case, C39.E12).
async fn fixture_without_fee_wallet() -> Fixture {
    fixture_with_fee_wallet(false).await
}

/// Register the operator's main Base wallet, attest it,
/// activate it and approve its fee allowance — the wallet
/// the platform fee pull draws from (the wallet-registry
/// tests' helper, mirrored). The cap is in USD minor units
/// (USDC 6dp): 100_000_000 = USD 100.00, far above the
/// fixture invoice's fee of USD 1.12.
async fn fund_operator_main_wallet(base: &str, token: &str) {
    let http = client();
    let resp = http
        .post(format!("{base}/api/wallet-registry/wallets"))
        .bearer_auth(token)
        .json(&json!({
            "id": "op-main-base",
            "kind": { "kind": "stablecoin", "chain": "base" },
            "identifier": "0x1000000000000000000000000000000000000001",
            "currency": "USDC",
        }))
        .send()
        .await
        .expect("register main wallet");
    assert_eq!(resp.status(), StatusCode::CREATED, "register main wallet");
    let resp = http
        .post(format!(
            "{base}/api/wallet-registry/wallets/op-main-base/verify"
        ))
        .bearer_auth(token)
        .json(&json!({ "verification": { "evidence": "attestation", "by": "operator", "at": 1 } }))
        .send()
        .await
        .expect("verify main wallet");
    assert_eq!(resp.status(), StatusCode::OK, "verify main wallet");
    for target in ["verified", "active"] {
        let resp = http
            .post(format!(
                "{base}/api/wallet-registry/wallets/op-main-base/status"
            ))
            .bearer_auth(token)
            .json(&json!({ "status": target }))
            .send()
            .await
            .expect("main wallet status");
        assert_eq!(resp.status(), StatusCode::OK, "main wallet status {target}");
    }
    let resp = http
        .post(format!(
            "{base}/api/wallet-registry/wallets/op-main-base/allowance"
        ))
        .bearer_auth(token)
        .json(&json!({ "capMinor": 100_000_000_u64 }))
        .send()
        .await
        .expect("main wallet allowance");
    assert_eq!(resp.status(), StatusCode::OK, "main wallet allowance");
}

async fn fixture_with_fee_wallet(fund_fee_wallet: bool) -> Fixture {
    let whop = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/webhooks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&whop)
        .await;
    Mock::given(method("POST"))
        .and(path("/checkout_configurations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "ch_fixture",
            "purchase_url": "https://whop.com/checkout/ch_fixture/"
        })))
        .mount(&whop)
        .await;
    Mock::given(method("POST"))
        .and(path("/payments/pay_fixture/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "pay_fixture",
            "refunded_amount": AMOUNT_MINOR
        })))
        .mount(&whop)
        .await;

    let url = test_db_url();
    let suffix = format!("whop_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root_row) = db
        .create_initial_setup(
            "tenant-whop",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-whop@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let session_secret: Vec<u8> = "whop-test-session-secret".bytes().collect();
    let operator_token = token_for(
        &db,
        tenant.id,
        root_row.id,
        "root-whop@test.local",
        "root",
        &session_secret,
    )
    .await;
    let mut project_ids = Vec::new();
    let mut merchant_tokens = Vec::new();
    for (name, email) in [
        ("Whop A", "merchant-whop@test.local"),
        ("Whop B", "other-whop@test.local"),
    ] {
        let api_key = format!("test-api-key-{name}-{}", tenant.id);
        let project = db
            .create_project(
                tenant.id,
                name,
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
        let user_id = db
            .create_user(tenant.id, email, "test-password-hash", "merchant_admin")
            .await
            .expect("create merchant user");
        db.upsert_membership(tenant.id, user_id, project.id, "merchant_admin")
            .await
            .expect("grant membership");
        merchant_tokens.push(
            token_for(
                &db,
                tenant.id,
                user_id,
                email,
                "merchant_admin",
                &session_secret,
            )
            .await,
        );
        project_ids.push(project.id);
    }
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (api_key_ref, _) = state_mut
        .secrets
        .put(
            "whop-test-api-key",
            &SecretString::from("fixture-whop-api-key".to_string()),
        )
        .expect("store test api key");
    let (webhook_secret_ref, _) = state_mut
        .secrets
        .put(
            "whop-test-webhook-secret",
            &SecretString::from(WEBHOOK_SECRET.to_string()),
        )
        .expect("store test webhook secret");
    state_mut.whop = Arc::new(WhopRuntime {
        environment: WhopEnvironment::TestFixtures,
        api_base_url: whop.uri(),
        resolver: Arc::new(NodeSecretResolver(Arc::clone(&state_mut.secrets))),
        unconfigured_reason: None,
    });
    let api_key_ref = api_key_ref.as_str().to_string();
    let webhook_secret_ref = webhook_secret_ref.as_str().to_string();
    let (base, server) = start_test_server(state).await;
    if fund_fee_wallet {
        fund_operator_main_wallet(&base, &operator_token).await;
    }
    Fixture {
        _whop: whop,
        base,
        server,
        secrets_dir,
        db,
        tenant_id: tenant.id,
        project_id: project_ids[0],
        other_project_id: project_ids[1],
        operator_token,
        merchant_token: merchant_tokens.remove(0),
        other_merchant_token: merchant_tokens.remove(0),
        api_key_ref,
        webhook_secret_ref,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

fn connect_body(fx: &Fixture, category: &str) -> Value {
    json!({
        "accountId": ACCOUNT,
        "apiKeyRef": fx.api_key_ref,
        "webhookSecretRef": fx.webhook_secret_ref,
        "category": category,
        "termsAcknowledged": true,
    })
}

async fn post_connect(
    fx: &Fixture,
    token: &str,
    project_id: Uuid,
    body: Value,
) -> (StatusCode, Value) {
    let resp = client()
        .post(format!(
            "{}/api/projects/{project_id}/whop/connect",
            fx.base
        ))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .expect("connect request");
    let status = resp.status();
    let body: Value = resp.json().await.expect("connect response body");
    (status, body)
}

/// Seed a connection row directly (the HTTP connect path has
/// its own tests; the session and webhook tests start here).
async fn seed_connection(fx: &Fixture) -> Uuid {
    fx.db
        .upsert_whop_connection(
            fx.tenant_id,
            fx.project_id,
            ACCOUNT,
            &fx.api_key_ref,
            &fx.webhook_secret_ref,
            "software",
            None,
            DISCLOSURE_VERSION,
        )
        .await
        .expect("seed connection")
        .id
}

/// Seed a payable unified checkout for project A: deposit,
/// payment, merchant rail account, fiat invoice, checkout —
/// the on-ramp tests' seeding pattern.
async fn seed_checkout(fx: &Fixture) -> (Uuid, Uuid) {
    let pool = fx.db.test_pool();
    let deposit_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt, recipient_address, operator_collector, deposit_address)
         VALUES ($1, $2, 8453, 'whop-order-1', '0x00', 'salt-1', $3, $3, $3)",
    )
    .bind(deposit_id)
    .bind(fx.project_id)
    .bind("0x3000000000000000000000000000000000000003")
    .execute(pool)
    .await
    .expect("seed deposit address");
    let payment_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol, token_decimals, base_amount, expected_amount, fee_payer_mode, expires_at)
         VALUES ($1, $2, $3, 8453, '0x833589fcd6edb6e08f4c7c32d4f71b54bda02913', 'USDC', 6, '10000000', '10000000', 'merchant_absorbs', now() + interval '1 hour')",
    )
    .bind(payment_id)
    .bind(fx.project_id)
    .bind(deposit_id)
    .execute(pool)
    .await
    .expect("seed payment");
    let rail_account_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fiat_rail_accounts (id, tenant_id, project_id, rail, vpa, payee_name, verification_status)
         VALUES ($1, $2, $3, 'upi', 'whop-merchant@okaxis', 'Merchant A', 'verified')",
    )
    .bind(rail_account_id)
    .bind(fx.tenant_id)
    .bind(fx.project_id)
    .execute(pool)
    .await
    .expect("seed rail account");
    let invoice_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO fiat_invoices (id, tenant_id, project_id, rail_account_id, external_ref, amount_fiat_minor, currency, amount_usd_micros, txn_ref)
         VALUES ($1, $2, $3, $4, 'whop-order-1', $5, 'USD', 12000000, 'whop-txn-1')",
    )
    .bind(invoice_id)
    .bind(fx.tenant_id)
    .bind(fx.project_id)
    .bind(rail_account_id)
    .bind(AMOUNT_MINOR)
    .execute(pool)
    .await
    .expect("seed fiat invoice");
    let checkout = fx
        .db
        .create_unified_checkout(fx.tenant_id, payment_id, invoice_id)
        .await
        .expect("create unified checkout")
        .expect("checkout created");
    (checkout.id, invoice_id)
}

async fn create_session_via_http(fx: &Fixture, checkout_id: Uuid) -> (StatusCode, Value) {
    let resp = client()
        .post(format!(
            "{}/api/checkout/unified/{checkout_id}/whop-session",
            fx.base
        ))
        .json(&json!({}))
        .send()
        .await
        .expect("create session request");
    let status = resp.status();
    let body: Value = resp.json().await.expect("create session body");
    (status, body)
}

#[tokio::test]
async fn c39_connect_refuses_a_prohibited_category_and_creates_nothing() {
    let fx = fixture().await;
    let (status, body) = post_connect(
        &fx,
        &fx.merchant_token.clone(),
        fx.project_id,
        connect_body(&fx, "adult"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = body["error"].as_str().unwrap_or_default();
    assert!(
        message.contains("prohibits adult"),
        "the refusal must carry Whop's reason, got: {message}"
    );
    // No row was created: the connection view reads null.
    let resp = client()
        .get(format!(
            "{}/api/projects/{}/whop/connection",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("connection read");
    assert_eq!(resp.status(), StatusCode::OK);
    let view: Value = resp.json().await.expect("connection view");
    assert_eq!(view["connection"], Value::Null);
}

#[tokio::test]
async fn c39_connect_requires_terms_acknowledgement_and_secret_references() {
    let fx = fixture().await;
    let mut body = connect_body(&fx, "software");
    body["termsAcknowledged"] = json!(false);
    let (status, _) = post_connect(&fx, &fx.merchant_token.clone(), fx.project_id, body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut body = connect_body(&fx, "software");
    body["apiKeyRef"] = json!("plain-api-key-value");
    let (status, _) = post_connect(&fx, &fx.merchant_token.clone(), fx.project_id, body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn c39_connect_stores_references_only_and_returns_the_disclosure() {
    let fx = fixture().await;
    let (status, body) = post_connect(
        &fx,
        &fx.merchant_token.clone(),
        fx.project_id,
        connect_body(&fx, "software"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let disclosure = body["disclosure"].as_str().unwrap_or_default();
    assert!(disclosure.contains("120 days"), "disclosure: {disclosure}");
    assert!(disclosure.contains("up to 100%"));
    assert!(disclosure.contains("180 days"));
    assert_eq!(body["connection"]["accountId"], json!(ACCOUNT));
    assert_eq!(body["connection"]["apiKeyRef"], json!(fx.api_key_ref));
    // The stored row holds references, never values.
    let stored = fx
        .db
        .get_whop_connection_for_project(fx.project_id)
        .await
        .expect("read stored connection")
        .expect("connection stored");
    assert!(stored.api_key_ref.starts_with("secret://"));
    assert!(stored.webhook_secret_ref.starts_with("secret://"));
    assert!(!stored.api_key_ref.contains("fixture-whop-api-key"));
}

#[tokio::test]
async fn c39_merchant_isolation_and_operator_oversight() {
    let fx = fixture().await;
    seed_connection(&fx).await;
    // Another project's merchant cannot read this connection.
    let resp = client()
        .get(format!(
            "{}/api/projects/{}/whop/connection",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("foreign merchant read");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    // The operator cannot use the merchant project routes...
    let resp = client()
        .get(format!(
            "{}/api/projects/{}/whop/connection",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator project read");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let (status, _) = post_connect(
        &fx,
        &fx.operator_token.clone(),
        fx.project_id,
        connect_body(&fx, "software"),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // ...but reads the tenant-wide oversight list.
    let resp = client()
        .get(format!("{}/api/whop/connections", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator oversight list");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("oversight body");
    assert_eq!(body["connections"].as_array().map(Vec::len), Some(1));
    // A merchant cannot use the operator route.
    let resp = client()
        .get(format!("{}/api/whop/connections", fx.base))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant oversight attempt");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn c39_session_create_prices_from_the_invoice_and_is_idempotent() {
    let fx = fixture().await;
    seed_connection(&fx).await;
    let (checkout_id, _invoice_id) = seed_checkout(&fx).await;
    let (status, body) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(
        body["purchaseUrl"],
        json!("https://whop.com/checkout/ch_fixture/")
    );
    assert_eq!(body["session"]["amountMinor"], json!(AMOUNT_MINOR));
    assert_eq!(body["providerFees"]["cardDomestic"], json!("2.7% + $0.30"));
    let fee_note = body["feeNote"].as_str().unwrap_or_default();
    assert!(fee_note.contains("bank"), "fee note: {fee_note}");
    assert!(fee_note.contains("does not settle in stablecoin"));
    let session_id = body["session"]["id"]
        .as_str()
        .expect("session id")
        .to_string();
    // A retry returns the same live session, not a second one.
    let (status, again) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["session"]["id"], json!(session_id));
}

#[path = "webhook/tests.rs"]
mod webhook_tests;

#[path = "payout/tests.rs"]
mod payout_tests;
