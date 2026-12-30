//! Fixture tests for the Whop wire client, mirroring the
//! PR 311 Transak proofs: wiremock serves the documented
//! response shapes and the tests assert the exact requests
//! the adapter sends (the account id, our round-tripping
//! metadata, the idempotency key) and the exact normalisation
//! of what comes back. No live account, no real key: the
//! resolver is a stub and every value is a fixture.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use rust_decimal::Decimal;
use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::exchange_conversion::SecretResolver;
use crate::whop_gateway::{CreateCheckoutRequest, WhopEnvironment, WhopProvider};

use super::WhopApiClient;

const API_KEY_REF: &str = "secret://whop/api-key";
const API_KEY: &str = "fixture-api-key";
const ACCOUNT: &str = "biz_fixture";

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
    Arc::new(StubResolver { values })
}

fn client(base: &str) -> WhopApiClient {
    WhopApiClient::new(
        base.to_string(),
        API_KEY_REF.to_string(),
        resolver(),
        WhopEnvironment::TestFixtures,
    )
    .expect("fixture client builds")
}

#[test]
fn c39_construction_refuses_plain_secrets_and_production_hosts() {
    // A credential that is not a secret:// reference is refused.
    assert!(WhopApiClient::new(
        "https://sandbox-api.whop.com/api/v1".to_string(),
        "plain-api-key".to_string(),
        resolver(),
        WhopEnvironment::Sandbox,
    )
    .is_err());
    // The production host is refused: this build has no live mode.
    assert!(WhopApiClient::new(
        "https://api.whop.com/api/v1".to_string(),
        API_KEY_REF.to_string(),
        resolver(),
        WhopEnvironment::Sandbox,
    )
    .is_err());
    assert!(WhopApiClient::new(
        "https://api.whop.com/api/v2".to_string(),
        API_KEY_REF.to_string(),
        resolver(),
        WhopEnvironment::Sandbox,
    )
    .is_err());
}

#[tokio::test]
async fn c39_verify_account_uses_the_documented_account_read() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/webhooks"))
        .and(query_param("account_id", ACCOUNT))
        .and(header("authorization", format!("Bearer {API_KEY}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;
    client(&server.uri())
        .verify_account(ACCOUNT)
        .await
        .expect("the account read succeeds");
    // The read that reached Whop is the documented one:
    // GET /webhooks scoped to the account, the key riding
    // as the bearer credential (the mock above only answers
    // that exact shape; this asserts it outright).
    let requests = server
        .received_requests()
        .await
        .expect("wiremock records requests");
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method.as_str(), "GET");
    assert_eq!(request.url.path(), "/webhooks");
    assert!(request
        .url
        .query_pairs()
        .any(|(key, value)| key == "account_id" && value == ACCOUNT));
}

#[tokio::test]
async fn c39_verify_account_fails_on_a_wrong_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/webhooks"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    assert!(client(&server.uri()).verify_account(ACCOUNT).await.is_err());
}

#[tokio::test]
async fn c39_create_checkout_sends_account_variant_and_round_trip_metadata() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/checkout_configurations"))
        .and(body_string_contains("\"account_id\":\"biz_fixture\""))
        .and(body_string_contains("\"billing_type\":\"one_time\""))
        .and(body_string_contains("\"initial_price\":10.5"))
        .and(body_string_contains("\"currency\":\"usd\""))
        .and(body_string_contains("\"sweeproute_session_id\":\"sess-1\""))
        .and(body_string_contains("\"sweeproute_checkout_id\":\"chk-1\""))
        .and(body_string_contains("\"sweeproute_invoice_id\":\"inv-1\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "ch_fixture",
            "purchase_url": "https://whop.com/checkout/ch_fixture/"
        })))
        .mount(&server)
        .await;
    let created = client(&server.uri())
        .create_checkout(&CreateCheckoutRequest {
            account_id: ACCOUNT.to_string(),
            session_id: "sess-1".to_string(),
            checkout_id: "chk-1".to_string(),
            invoice_id: "inv-1".to_string(),
            amount: Decimal::from_str("10.50").unwrap(),
            currency: "usd".to_string(),
            redirect_url: Some("https://checkout.example.test/done".to_string()),
        })
        .await
        .expect("checkout configuration is created");
    assert_eq!(created.configuration_id, "ch_fixture");
    assert_eq!(
        created.purchase_url,
        "https://whop.com/checkout/ch_fixture/"
    );
}

#[tokio::test]
async fn c39_refund_sends_the_idempotency_key_and_reads_the_cumulative_amount() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/payments/pay_fixture/refund"))
        .and(header("idempotency-key", "idem-fixture-1"))
        .and(body_string_contains("\"partial_amount\":400"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "pay_fixture",
            "refunded_amount": 400
        })))
        .mount(&server)
        .await;
    let outcome = client(&server.uri())
        .refund_payment("pay_fixture", Some(400), "idem-fixture-1")
        .await
        .expect("refund succeeds");
    assert_eq!(outcome.payment_id, "pay_fixture");
    assert_eq!(outcome.refunded_amount_minor, Some(400));
}

#[tokio::test]
async fn c39_refund_refuses_a_non_payment_id_without_a_call() {
    let server = MockServer::start().await;
    // No mock mounted: any call would fail the transport, so a
    // clean InvalidRequest proves the refusal happened first.
    let error = client(&server.uri())
        .refund_payment("ch_not_a_payment", None, "idem-x")
        .await
        .expect_err("a non-payment id is refused");
    assert!(error.to_string().contains("pay_"), "got: {error}");
    assert!(
        client(&server.uri())
            .refund_payment("pay_fixture", Some(0), "idem-x")
            .await
            .is_err(),
        "a zero partial amount is refused"
    );
}
