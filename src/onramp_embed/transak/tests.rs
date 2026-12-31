//! Fixture tests for the Transak adapter, mirroring the PR 297
//! exchange-adapter proofs: wiremock serves the recorded staging
//! response shapes, and the tests assert the exact requests the
//! adapter sends (locked wallet, our partner order id) and the
//! exact normalisation of what comes back. No live account, no
//! real key: the resolver is a stub and every value is a fixture.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use base64::Engine as _;
use hmac::{Hmac, Mac};
use rust_decimal::Decimal;
use serde_json::json;
use sha2::Sha256;
use wiremock::matchers::{body_string_contains, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::exchange_conversion::SecretResolver;
use crate::onramp_embed::{
    CreateSessionRequest, FeeBearer, OnrampEnvironment, OnrampProvider, ProviderOrderStatus,
};

use super::TransakClient;

const API_KEY_REF: &str = "secret://transak/api-key";
const WEBHOOK_SECRET_REF: &str = "secret://transak/webhook-secret";
const API_KEY: &str = "fixture-api-key";
const WEBHOOK_SECRET: &str = "fixture-webhook-secret";
const WALLET: &str = "0x1111111111111111111111111111111111111111";

#[derive(Default)]
struct StubResolver {
    values: HashMap<String, String>,
}

impl SecretResolver for StubResolver {
    fn resolve(&self, reference: &str) -> Option<String> {
        self.values.get(reference).cloned()
    }
}

fn resolver() -> Arc<dyn SecretResolver> {
    let mut values = HashMap::new();
    values.insert(API_KEY_REF.to_string(), API_KEY.to_string());
    values.insert(WEBHOOK_SECRET_REF.to_string(), WEBHOOK_SECRET.to_string());
    Arc::new(StubResolver { values })
}

fn client(base: &str) -> TransakClient {
    TransakClient::new(
        base.to_string(),
        API_KEY_REF.to_string(),
        WEBHOOK_SECRET_REF.to_string(),
        "checkout.example.test".to_string(),
        resolver(),
    )
    .expect("fixture client builds")
}

#[test]
fn construction_refuses_plain_secrets_and_production_hosts() {
    // A credential that is not a secret:// reference is refused.
    assert!(TransakClient::new(
        "https://api-stg.transak.com".to_string(),
        "plain-api-key".to_string(),
        WEBHOOK_SECRET_REF.to_string(),
        "checkout.example.test".to_string(),
        resolver(),
    )
    .is_err());
    // The production host is refused: this build has no live mode.
    assert!(TransakClient::new(
        "https://api.transak.com".to_string(),
        API_KEY_REF.to_string(),
        WEBHOOK_SECRET_REF.to_string(),
        "checkout.example.test".to_string(),
        resolver(),
    )
    .is_err());
    // The staging host is the sandbox.
    let staging = client("https://api-stg.transak.com");
    assert_eq!(staging.environment(), OnrampEnvironment::Sandbox);
    assert_eq!(staging.provider_id(), "transak");
}

async fn mount_refresh_token(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/partners/api/v2/refresh-token"))
        .and(body_string_contains("\"apiKey\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "accessToken": "fixture-access-token" }
        })))
        .mount(server)
        .await;
}

#[tokio::test]
async fn create_session_locks_the_wallet_and_round_trips_our_id() {
    let server = MockServer::start().await;
    mount_refresh_token(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/auth/session"))
        // The destination wallet is ours and locked: both facts
        // must be in the request body the provider receives.
        .and(body_string_contains("\"disableWalletAddressForm\":true"))
        .and(body_string_contains(WALLET))
        .and(body_string_contains("session-uuid-1"))
        .and(body_string_contains("\"cryptoCurrencyCode\":\"USDC\""))
        .and(body_string_contains("\"network\":\"base\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "widgetUrl": "https://global-stg.transak.com/?sessionId=fixture",
                "sessionId": "fixture-session"
            }
        })))
        .mount(&server)
        .await;

    let client = client(&server.uri());
    assert_eq!(client.environment(), OnrampEnvironment::TestFixtures);
    let created = client
        .create_session(&CreateSessionRequest {
            partner_order_id: "session-uuid-1".to_string(),
            wallet_address: WALLET.to_string(),
            asset: "USDC".to_string(),
            network: "base".to_string(),
            chain_id: 8453,
            fiat_currency: "USD".to_string(),
            fiat_amount: Decimal::from_str("100.00").unwrap(),
            fee_bearer: FeeBearer::Payer,
        })
        .await
        .expect("session creation succeeds against the fixture");
    assert!(created.widget_url.contains("global-stg.transak.com"));
    assert!(created.expires_at_unix > 0);
}

#[tokio::test]
async fn session_status_maps_completed_and_amounts_exactly() {
    let server = MockServer::start().await;
    mount_refresh_token(&server).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/orders"))
        .and(query_param("partnerOrderId", "session-uuid-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{
                "id": "order-1",
                "partnerOrderId": "session-uuid-1",
                "status": "COMPLETED",
                "cryptoAmount": 97.25,
                "transactionHash": "0xdeadbeef"
            }]
        })))
        .mount(&server)
        .await;

    let client = client(&server.uri());
    let order = client
        .session_status("session-uuid-1")
        .await
        .expect("status read succeeds against the fixture");
    assert_eq!(order.status, ProviderOrderStatus::Settled);
    assert_eq!(order.provider_order_id, "order-1");
    assert_eq!(
        order.delivered_amount,
        Some(Decimal::from_str("97.25").unwrap())
    );
    assert_eq!(order.tx_hash.as_deref(), Some("0xdeadbeef"));
}

#[tokio::test]
async fn session_status_without_an_order_is_pending_not_an_error() {
    let server = MockServer::start().await;
    mount_refresh_token(&server).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/orders"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;

    let client = client(&server.uri());
    let order = client.session_status("not-started").await.unwrap();
    assert_eq!(order.status, ProviderOrderStatus::Pending);
}

#[test]
fn webhook_hmac_header_verifies_and_tampering_fails() {
    let client = client("http://127.0.0.1:9");
    let body = br#"{"webhookData":{"id":"o1","partnerOrderId":"s1","status":"COMPLETED","cryptoAmount":"10.5"},"eventID":"ORDER_COMPLETED"}"#;
    let mut mac = Hmac::<Sha256>::new_from_slice(WEBHOOK_SECRET.as_bytes()).unwrap();
    mac.update(body);
    let signature = hex::encode(mac.finalize().into_bytes());
    assert!(client.verify_provider_webhook(body, Some(&signature)));
    assert!(!client.verify_provider_webhook(body, Some("00".repeat(32).as_str())));
    let mut tampered = body.to_vec();
    tampered[20] = b'X';
    assert!(!client.verify_provider_webhook(&tampered, Some(&signature)));
    // No signature header and no JWT body: refused.
    assert!(!client.verify_provider_webhook(body, None));
}

fn jwt_for(payload: &serde_json::Value, secret: &str) -> String {
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = engine.encode(json!({ "alg": "HS256", "typ": "JWT" }).to_string());
    let body = engine.encode(payload.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{header}.{body}").as_bytes());
    let signature = engine.encode(mac.finalize().into_bytes());
    format!("{header}.{body}.{signature}")
}

#[test]
fn webhook_jwt_scheme_verifies_and_parses() {
    let client = client("http://127.0.0.1:9");
    let payload = json!({
        "webhookData": {
            "id": "order-9",
            "partnerOrderId": "session-uuid-9",
            "status": "COMPLETED",
            "cryptoAmount": "42.5",
            "transactionHash": "0xbeef"
        },
        "eventID": "ORDER_COMPLETED"
    });
    let jwt = jwt_for(&payload, WEBHOOK_SECRET);
    let body = json!({ "data": jwt }).to_string();
    assert!(client.verify_provider_webhook(body.as_bytes(), None));
    // The same token signed with the wrong secret is refused.
    let forged = jwt_for(&payload, "some-other-secret");
    let forged_body = json!({ "data": forged }).to_string();
    assert!(!client.verify_provider_webhook(forged_body.as_bytes(), None));

    let order = client.parse_webhook(body.as_bytes()).unwrap();
    assert_eq!(order.status, ProviderOrderStatus::Settled);
    assert_eq!(order.provider_order_id, "order-9");
    assert_eq!(order.partner_order_id, "session-uuid-9");
    assert_eq!(
        order.delivered_amount,
        Some(Decimal::from_str("42.5").unwrap())
    );
}

#[test]
fn webhook_flat_shape_parses_and_unknown_status_stays_unknown() {
    let client = client("http://127.0.0.1:9");
    let body = br#"{"webhookData":{"id":"o2","partnerOrderId":"s2","status":"SOME_FUTURE_STATUS"},"eventID":"ORDER_PROCESSING"}"#;
    let order = client.parse_webhook(body).unwrap();
    assert_eq!(order.status, ProviderOrderStatus::Unknown);
    let bad = client.parse_webhook(b"not json");
    assert!(bad.is_err());
}

#[test]
fn webhook_jwt_rejects_algorithm_confusion_and_alg_none() {
    let client = client("http://127.0.0.1:9");
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let payload = json!({
        "webhookData": {
            "id": "order-10",
            "partnerOrderId": "session-uuid-10",
            "status": "COMPLETED",
            "cryptoAmount": "10.0"
        },
        "eventID": "ORDER_COMPLETED"
    });
    let body_b64 = engine.encode(payload.to_string());

    // alg=RS256 signed with HMAC using the webhook secret (algorithm confusion).
    let rs_hdr = engine.encode(json!({ "alg": "RS256", "typ": "JWT" }).to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(WEBHOOK_SECRET.as_bytes()).unwrap();
    mac.update(format!("{rs_hdr}.{body_b64}").as_bytes());
    let rs_sig = engine.encode(mac.finalize().into_bytes());
    let rs_body = json!({ "data": format!("{rs_hdr}.{body_b64}.{rs_sig}") }).to_string();
    assert!(
        !client.verify_provider_webhook(rs_body.as_bytes(), None),
        "RS256 algorithm confusion must be refused"
    );

    // alg=HS384 signed with HMAC-SHA256 must be refused.
    let hs384_hdr = engine.encode(json!({ "alg": "HS384", "typ": "JWT" }).to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(WEBHOOK_SECRET.as_bytes()).unwrap();
    mac.update(format!("{hs384_hdr}.{body_b64}").as_bytes());
    let hs384_sig = engine.encode(mac.finalize().into_bytes());
    let hs384_body = json!({ "data": format!("{hs384_hdr}.{body_b64}.{hs384_sig}") }).to_string();
    assert!(
        !client.verify_provider_webhook(hs384_body.as_bytes(), None),
        "HS384 must be refused when HS256 is pinned"
    );

    // alg=none must be refused.
    let none_hdr = engine.encode(json!({ "alg": "none", "typ": "JWT" }).to_string());
    let none_body = json!({ "data": format!("{none_hdr}.{body_b64}.") }).to_string();
    assert!(
        !client.verify_provider_webhook(none_body.as_bytes(), None),
        "alg=none must be refused"
    );
}
