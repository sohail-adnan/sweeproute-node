//! Shopify install-flow handler tests (feature `shopify`).
//!
//! Scratch Postgres + a wiremock token endpoint: the full
//! install -> callback -> stored-reference path runs for real,
//! and the assertions prove the token VALUE lives only in the
//! secret provider while the database holds a reference.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use reqwest::StatusCode;
use secrecy::SecretString;
use sha2::Sha256;
use uuid::Uuid;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;

const SHOP: &str = "dev-store.myshopify.com";
const CLIENT_ID: &str = "test-client-id";
const CLIENT_SECRET: &str = "test-client-secret-value";

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         shopify handler tests must not silently skip",
    )
}

struct Fixture {
    db: NodeDb,
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    state: Arc<super::NodeState>,
    token: String,
    tenant_id: Uuid,
}

impl Fixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn fixture(role: &str, shopify_base: &str) -> Fixture {
    fixture_inner(role, shopify_base, false, false).await
}

async fn fixture_with_factory(role: &str, shopify_base: &str) -> Fixture {
    fixture_inner(role, shopify_base, true, false).await
}

async fn fixture_paused_licence(role: &str, shopify_base: &str) -> Fixture {
    fixture_inner(role, shopify_base, true, true).await
}

async fn fixture_inner(
    role: &str,
    shopify_base: &str,
    with_factory: bool,
    paused_licence: bool,
) -> Fixture {
    let url = test_db_url();
    let suffix = format!("shopify_{}_{}", role, Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, _root) = db
        .create_initial_setup(
            &format!("tenant-{role}"),
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            &format!("root-{role}@test.local"),
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let user_id = db
        .create_user(
            tenant.id,
            &format!("{role}@test.local"),
            "test-password-hash",
            role,
        )
        .await
        .expect("create test user");
    let family_id = db
        .create_refresh_family(
            tenant.id,
            user_id,
            &crate::auth::sha256_hex(&format!("refresh-{role}-{user_id}")),
            1,
        )
        .await
        .expect("create session family");
    let session_secret: Vec<u8> = (0u8..32).map(|i| i.wrapping_add(7)).collect();
    let token = issue_session_token(
        &session_secret,
        &SessionClaims {
            user_id,
            tenant_id: tenant.id,
            email: format!("{role}@test.local"),
            role: role.to_string(),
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
    if with_factory {
        state_mut.factories.insert(
            84532,
            sweeproute_core::evm::parse_address("0x1000000000000000000000000000000000000001")
                .expect("factory address"),
        );
    }
    if paused_licence {
        // An enabled signed-config gate with no verified config
        // applied pauses new invoice creation with a 503 — the
        // transient refusal the webhook bridge must retry. The
        // key below is the signed_config module's published test
        // fixture key, not a real key.
        let public_key: [u8; 32] =
            hex::decode("ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c")
                .expect("fixture public key hex")
                .try_into()
                .expect("fixture public key length");
        state_mut.signed_config = Arc::new(crate::signed_config::SignedConfigGate::enabled(
            "op-A",
            "platform-test".to_string(),
            public_key,
            secrets_dir.join("signed-config-cache.json"),
        ));
    }
    // The client secret value goes into the secret provider; the
    // app config carries only the returned reference.
    let (secret_ref, _fingerprint) = state_mut
        .secrets
        .put(
            "shopify-client-secret",
            &SecretString::from(CLIENT_SECRET.to_string()),
        )
        .expect("store client secret");
    state_mut.shopify = Some(crate::api::ShopifyAppConfig {
        client_id: CLIENT_ID.to_string(),
        client_secret_ref: secret_ref.as_str().to_string(),
        redirect_uri: "http://node.test/api/shopify/oauth/callback".to_string(),
        scopes: vec!["read_orders".to_string()],
        api_base_url: Some(shopify_base.to_string()),
    });
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        db,
        base,
        server,
        secrets_dir,
        state,
        token,
        tenant_id: tenant.id,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("test client")
}

fn callback_hmac(params: &[(&str, &str)]) -> String {
    let mut pairs: Vec<(&str, &str)> = params.to_vec();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let message = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let mut mac = Hmac::<Sha256>::new_from_slice(CLIENT_SECRET.as_bytes()).expect("hmac key");
    mac.update(message.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

#[tokio::test]
async fn shopify_install_callback_stores_only_a_secret_reference() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/admin/oauth/access_token"))
        .and(body_string_contains("grant_type=authorization_code"))
        .and(body_string_contains("expiring=1"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"access_token":"shpua_test_token","scope":"read_orders","expires_in":3599,"refresh_token":"shprt_test_token"}"#,
            "application/json",
        ))
        .mount(&mock)
        .await;
    let fx = fixture("root", &mock.uri()).await;

    // Install: a state nonce is bound and the browser is sent to
    // Shopify's authorize URL for the validated shop.
    let install = client()
        .get(format!("{}/api/shopify/install?shop={SHOP}", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("install response");
    assert_eq!(install.status(), StatusCode::SEE_OTHER);
    let location = install
        .headers()
        .get("location")
        .expect("location header")
        .to_str()
        .expect("location text")
        .to_string();
    assert!(
        location.starts_with(&format!(
            "https://{SHOP}/admin/oauth/authorize?client_id={CLIENT_ID}"
        )),
        "{location}"
    );
    let nonce = location
        .split("state=")
        .nth(1)
        .expect("state in authorize url")
        .to_string();

    // Callback: signed query + the bound nonce + a real (mocked)
    // grant answer. The shop row must hold references only.
    let params = [
        ("shop", SHOP),
        ("code", "test-code"),
        ("state", nonce.as_str()),
        ("timestamp", "1700000000"),
    ];
    let hmac = callback_hmac(&params);
    let callback = client()
        .get(format!(
            "{}/api/shopify/oauth/callback?shop={SHOP}&code=test-code&state={nonce}&timestamp=1700000000&hmac={hmac}",
            fx.base
        ))
        .send()
        .await
        .expect("callback response");
    assert_eq!(callback.status(), StatusCode::SEE_OTHER);
    let shop = fx
        .db
        .get_shopify_shop_by_domain(SHOP)
        .await
        .expect("shop lookup")
        .expect("shop registered");
    assert_eq!(shop.tenant_id, fx.tenant_id);
    assert_eq!(shop.status, "connected");
    assert_eq!(shop.scopes, "read_orders");
    assert!(shop.token_expires_at.is_some());
    let access_ref = shop.access_token_ref.clone().expect("access token ref");
    assert!(access_ref.starts_with("secret://"), "{access_ref}");
    let stored = fx
        .state
        .secrets
        .get(&crate::secrets::SecretRef::parse(&access_ref).expect("stored ref parses"))
        .expect("stored token readable");
    assert_eq!(
        secrecy::ExposeSecret::expose_secret(&stored),
        "shpua_test_token"
    );

    // Replay: the nonce is consumed, so the same callback is refused.
    let replay = client()
        .get(format!(
            "{}/api/shopify/oauth/callback?shop={SHOP}&code=test-code&state={nonce}&timestamp=1700000000&hmac={hmac}",
            fx.base
        ))
        .send()
        .await
        .expect("replay response");
    assert_eq!(replay.status(), StatusCode::UNAUTHORIZED);
    fx.cleanup();
}

#[tokio::test]
async fn shopify_callback_rejects_a_bad_signature() {
    let mock = MockServer::start().await;
    let fx = fixture("root", &mock.uri()).await;
    let callback = client()
        .get(format!(
            "{}/api/shopify/oauth/callback?shop={SHOP}&code=test-code&state=deadbeef&timestamp=1700000000&hmac=0000000000000000000000000000000000000000000000000000000000000000",
            fx.base
        ))
        .send()
        .await
        .expect("callback response");
    assert_eq!(callback.status(), StatusCode::UNAUTHORIZED);
    assert!(
        fx.db
            .get_shopify_shop_by_domain(SHOP)
            .await
            .expect("shop lookup")
            .is_none(),
        "a refused callback must not register a shop"
    );
    fx.cleanup();
}

#[tokio::test]
async fn shopify_install_requires_operator_role_and_a_real_shop_domain() {
    let mock = MockServer::start().await;
    let fx = fixture("viewer", &mock.uri()).await;
    let forbidden = client()
        .get(format!("{}/api/shopify/install?shop={SHOP}", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("install response");
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    fx.cleanup();

    let fx = fixture("root", &mock.uri()).await;
    let bad_shop = client()
        .get(format!(
            "{}/api/shopify/install?shop=evil.example.com",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("install response");
    assert_eq!(bad_shop.status(), StatusCode::BAD_REQUEST);
    let anonymous = client()
        .get(format!("{}/api/shopify/install?shop={SHOP}", fx.base))
        .send()
        .await
        .expect("install response");
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    fx.cleanup();
}

fn mint_id_token(shop: &str, exp_offset_secs: i64) -> String {
    use base64::Engine as _;
    let encode = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_secs() as i64;
    let header = encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = serde_json::json!({
        "iss": format!("https://{shop}/admin"),
        "dest": format!("https://{shop}"),
        "aud": CLIENT_ID,
        "sub": "12345678",
        "exp": now + exp_offset_secs,
        "nbf": now - 60,
        "iat": now - 60,
        "jti": "test-jti",
        "sid": "test-sid"
    });
    let body = encode(payload.to_string().as_bytes());
    let mut mac = Hmac::<Sha256>::new_from_slice(CLIENT_SECRET.as_bytes()).expect("hmac key");
    mac.update(format!("{header}.{body}").as_bytes());
    let signature = encode(&mac.finalize().into_bytes());
    format!("{header}.{body}.{signature}")
}

async fn seed_registered_shop(
    fx: &Fixture,
    refresh_value: Option<&str>,
) -> crate::db::ShopifyShopRecord {
    let (access_ref, access_fp) = fx
        .state
        .secrets
        .put(
            &format!("shopify-{SHOP}-access-token"),
            &SecretString::from("shpua_seed_token".to_string()),
        )
        .expect("seed access token");
    let refresh = match refresh_value {
        Some(value) => {
            let (reference, fingerprint) = fx
                .state
                .secrets
                .put(
                    &format!("shopify-{SHOP}-refresh-token"),
                    &SecretString::from(value.to_string()),
                )
                .expect("seed refresh token");
            Some((reference, fingerprint))
        }
        None => None,
    };
    let refresh_parts = refresh
        .as_ref()
        .map(|(reference, fingerprint)| (reference.as_str(), fingerprint.as_str()));
    fx.db
        .upsert_shopify_tokens(
            fx.tenant_id,
            SHOP,
            access_ref.as_str(),
            &access_fp,
            refresh_parts,
            "read_orders",
            Some(3600),
        )
        .await
        .expect("seed shop registration")
}

#[tokio::test]
async fn shopify_token_exchange_stores_the_new_pair() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/admin/oauth/access_token"))
        .and(body_string_contains("token-exchange"))
        .and(body_string_contains("subject_token_type"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"access_token":"shpua_exchanged","scope":"read_orders","expires_in":3599,"refresh_token":"shprt_exchanged"}"#,
            "application/json",
        ))
        .mount(&mock)
        .await;
    let fx = fixture("root", &mock.uri()).await;
    seed_registered_shop(&fx, None).await;

    let exchanged = client()
        .post(format!("{}/api/shopify/token-exchange", fx.base))
        .json(&serde_json::json!({ "shop": SHOP, "idToken": mint_id_token(SHOP, 120) }))
        .send()
        .await
        .expect("exchange response");
    assert_eq!(exchanged.status(), StatusCode::OK);
    let shop = fx
        .db
        .get_shopify_shop_by_domain(SHOP)
        .await
        .expect("shop lookup")
        .expect("shop registered");
    let stored = fx
        .state
        .secrets
        .get(
            &crate::secrets::SecretRef::parse(
                shop.access_token_ref.as_deref().expect("access ref"),
            )
            .expect("stored ref parses"),
        )
        .expect("stored token readable");
    assert_eq!(
        secrecy::ExposeSecret::expose_secret(&stored),
        "shpua_exchanged"
    );

    // A token for a shop this node never registered is refused
    // before any grant is attempted.
    let other = "other-store.myshopify.com";
    let refused = client()
        .post(format!("{}/api/shopify/token-exchange", fx.base))
        .json(&serde_json::json!({ "shop": other, "idToken": mint_id_token(other, 120) }))
        .send()
        .await
        .expect("exchange response");
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);

    // A tampered token is refused at verification.
    let mut bad = mint_id_token(SHOP, 120);
    bad.push('x');
    let tampered = client()
        .post(format!("{}/api/shopify/token-exchange", fx.base))
        .json(&serde_json::json!({ "shop": SHOP, "idToken": bad }))
        .send()
        .await
        .expect("exchange response");
    assert_eq!(tampered.status(), StatusCode::UNAUTHORIZED);
    fx.cleanup();
}

#[tokio::test]
async fn shopify_token_refresh_rotates_the_pair() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/admin/oauth/access_token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=shprt_old"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"access_token":"shpua_refreshed","scope":"read_orders","expires_in":3599,"refresh_token":"shprt_new"}"#,
            "application/json",
        ))
        .mount(&mock)
        .await;
    let fx = fixture("root", &mock.uri()).await;
    let seeded = seed_registered_shop(&fx, Some("shprt_old")).await;
    let old_refresh_ref = seeded
        .refresh_token_ref
        .clone()
        .expect("seeded refresh ref");

    let refreshed = client()
        .post(format!("{}/api/shopify/token-refresh", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "shop": SHOP }))
        .send()
        .await
        .expect("refresh response");
    assert_eq!(refreshed.status(), StatusCode::OK);
    let shop = fx
        .db
        .get_shopify_shop_by_domain(SHOP)
        .await
        .expect("shop lookup")
        .expect("shop registered");
    let new_refresh_ref = shop.refresh_token_ref.clone().expect("new refresh ref");
    // Secret names are deterministic per shop, so rotation stores
    // the new pair under the same references: the reference stays
    // stable and the stored values must be the rotated pair, with
    // the retired values gone.
    assert_eq!(new_refresh_ref, old_refresh_ref);
    let stored_refresh = fx
        .state
        .secrets
        .get(&crate::secrets::SecretRef::parse(&new_refresh_ref).expect("new ref parses"))
        .expect("rotated refresh token readable");
    assert_eq!(
        secrecy::ExposeSecret::expose_secret(&stored_refresh),
        "shprt_new"
    );
    let new_access_ref = shop.access_token_ref.clone().expect("new access ref");
    let stored_access = fx
        .state
        .secrets
        .get(&crate::secrets::SecretRef::parse(&new_access_ref).expect("access ref parses"))
        .expect("rotated access token readable");
    assert_eq!(
        secrecy::ExposeSecret::expose_secret(&stored_access),
        "shpua_refreshed"
    );
    fx.cleanup();

    // Refresh spends a stored credential: a viewer session is refused.
    let fx = fixture("viewer", &mock.uri()).await;
    let refused = client()
        .post(format!("{}/api/shopify/token-refresh", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "shop": SHOP }))
        .send()
        .await
        .expect("refresh response");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    fx.cleanup();
}

async fn bridge_fixture() -> (Fixture, Uuid) {
    let mock = MockServer::start().await;
    let fx = fixture("root", &mock.uri()).await;
    let project_id = fx
        .db
        .create_project(
            fx.tenant_id,
            "Bridge Project",
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("bridge-key-{}", fx.tenant_id)),
            0,
        )
        .await
        .expect("create bridge project")
        .id;
    (fx, project_id)
}

fn webhook_signature(body: &[u8]) -> String {
    use base64::Engine as _;
    let mut mac = Hmac::<Sha256>::new_from_slice(CLIENT_SECRET.as_bytes()).expect("hmac key");
    mac.update(body);
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

async fn send_webhook(
    fx: &Fixture,
    topic: &str,
    body: &[u8],
    signature: &str,
) -> (StatusCode, serde_json::Value) {
    let response = client()
        .post(format!("{}/api/shopify/webhook", fx.base))
        .header("x-shopify-shop-domain", SHOP)
        .header("x-shopify-hmac-sha256", signature)
        .header("x-shopify-topic", topic)
        .body(body.to_vec())
        .send()
        .await
        .expect("webhook response");
    let status = response.status();
    let value = response
        .json::<serde_json::Value>()
        .await
        .unwrap_or(serde_json::Value::Null);
    (status, value)
}

fn order_body(id: u64, total: &str, currency: &str, financial_status: &str) -> Vec<u8> {
    serde_json::json!({
        "id": id,
        "total_price": total,
        "currency": currency,
        "financial_status": financial_status
    })
    .to_string()
    .into_bytes()
}

#[tokio::test]
async fn shopify_webhook_records_transient_failure_when_licence_paused() {
    let mock = MockServer::start().await;
    let fx = fixture_paused_licence("root", &mock.uri()).await;
    let project_id = fx
        .db
        .create_project(
            fx.tenant_id,
            "Bridge Project",
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("bridge-key-{}", fx.tenant_id)),
            0,
        )
        .await
        .expect("create bridge project")
        .id;
    // The factory exists, but the licence gate pauses new invoice
    // creation with a 503; the bridge must record that as a
    // transient failure (and answer 503 so Shopify retries),
    // never as a created invoice.
    seed_registered_shop(&fx, None).await;
    let link = client()
        .post(format!("{}/api/shopify/link", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "shop": SHOP, "projectId": project_id, "chainId": 84532 }))
        .send()
        .await
        .expect("link response");
    assert_eq!(link.status(), StatusCode::OK);
    let body = order_body(987_654, "25.00", "USD", "paid");
    let (status, value) = send_webhook(&fx, "orders/paid", &body, &webhook_signature(&body)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{value}");
    assert_eq!(value["recorded"], "failed_transient");
    let recorded = fx
        .db
        .get_shopify_order_link(SHOP, 987_654)
        .await
        .expect("link lookup")
        .expect("link recorded");
    assert_eq!(recorded.status, "failed_transient");
    fx.cleanup();
}

#[tokio::test]
async fn shopify_webhook_records_rejected_without_a_factory() {
    let (fx, project_id) = bridge_fixture().await;
    // No factory for the chain is a permanent configuration
    // refusal (400), not a transient one: recorded rejected,
    // answered 200 so Shopify does not retry forever.
    seed_registered_shop(&fx, None).await;
    let link = client()
        .post(format!("{}/api/shopify/link", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "shop": SHOP, "projectId": project_id, "chainId": 84532 }))
        .send()
        .await
        .expect("link response");
    assert_eq!(link.status(), StatusCode::OK);
    let body = order_body(987_655, "25.00", "USD", "paid");
    let (status, value) = send_webhook(&fx, "orders/paid", &body, &webhook_signature(&body)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["recorded"], "rejected");
    fx.cleanup();
}

#[tokio::test]
async fn shopify_webhook_refusals_and_recorded_outcomes() {
    let (fx, _project_id) = bridge_fixture().await;
    seed_registered_shop(&fx, None).await;
    let body = order_body(555_001, "25.00", "USD", "paid");

    // Bad signature: refused, nothing recorded.
    let (status, _) = send_webhook(&fx, "orders/paid", &body, "aHVzaA==").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(fx
        .db
        .get_shopify_order_link(SHOP, 555_001)
        .await
        .expect("link lookup")
        .is_none());

    // Paid but unlinked shop: recorded, no invoice.
    let (status, value) = send_webhook(&fx, "orders/paid", &body, &webhook_signature(&body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["recorded"], "unlinked");

    // Unpaid order: recorded as awaiting payment.
    let unpaid = order_body(555_002, "25.00", "USD", "pending");
    let (status, value) =
        send_webhook(&fx, "orders/create", &unpaid, &webhook_signature(&unpaid)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["recorded"], "awaiting_payment");

    // Unknown topic: acknowledged, not recorded as an order.
    let (status, value) =
        send_webhook(&fx, "products/update", &body, &webhook_signature(&body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["ignored"], "topic");
    fx.cleanup();
}

#[tokio::test]
async fn shopify_status_surfaces_report_the_shop() {
    let (fx, _project_id) = bridge_fixture().await;
    seed_registered_shop(&fx, None).await;
    let status = client()
        .get(format!("{}/api/shopify/status", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("status response");
    assert_eq!(status.status(), StatusCode::OK);
    let value = status
        .json::<serde_json::Value>()
        .await
        .expect("status json");
    assert_eq!(value["configured"], true);
    assert_eq!(value["shops"][0]["shop"], SHOP);
    assert_eq!(value["shops"][0]["invoicesCreated"], 0);

    let page = client()
        .get(format!("{}/shopify/status", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("page response");
    assert_eq!(page.status(), StatusCode::OK);
    let html = page.text().await.expect("page body");
    assert!(html.contains(SHOP), "{html}");
    assert!(
        !html.contains("secret://"),
        "page must never render a secret reference"
    );

    let anonymous = client()
        .get(format!("{}/api/shopify/status", fx.base))
        .send()
        .await
        .expect("status response");
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    fx.cleanup();
}

#[tokio::test]
async fn shopify_webhook_with_factory_creates_and_dedupes() {
    let mock = MockServer::start().await;
    let fx = fixture_with_factory("root", &mock.uri()).await;
    let project_id = fx
        .db
        .create_project(
            fx.tenant_id,
            "Bridge Project",
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("bridge-key-{}", fx.tenant_id)),
            0,
        )
        .await
        .expect("create bridge project")
        .id;
    seed_registered_shop(&fx, None).await;
    let link = client()
        .post(format!("{}/api/shopify/link", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "shop": SHOP, "projectId": project_id, "chainId": 84532 }))
        .send()
        .await
        .expect("link response");
    assert_eq!(link.status(), StatusCode::OK);

    let body = order_body(777_001, "25.00", "USD", "paid");
    let signature = webhook_signature(&body);
    let (status, value) = send_webhook(&fx, "orders/paid", &body, &signature).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["recorded"], "invoice_created");
    let payment_id = value["paymentId"].as_str().expect("payment id").to_string();
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert_eq!(payments.len(), 1);
    assert_eq!(payments[0].id.to_string(), payment_id);

    // The same delivery again: recorded duplicate, still one invoice.
    let (status, value) = send_webhook(&fx, "orders/paid", &body, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["duplicate"], true);
    assert_eq!(value["paymentId"], payment_id);
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert_eq!(
        payments.len(),
        1,
        "duplicate delivery must not create a second invoice"
    );

    // A euro order on the linked shop: recorded, never converted
    // with an invented rate.
    let eur = order_body(777_002, "25.00", "EUR", "paid");
    let (status, value) = send_webhook(&fx, "orders/paid", &eur, &webhook_signature(&eur)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["recorded"], "unsupported_currency");
    fx.cleanup();
}
