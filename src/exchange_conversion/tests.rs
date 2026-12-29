use super::*;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct StubResolver;
impl SecretResolver for StubResolver {
    fn resolve(&self, reference: &str) -> Option<String> {
        (reference == "secret://exchange/trade-key").then(|| "test-trade-key-value".to_string())
    }
}

fn request() -> ConversionRequest {
    ConversionRequest {
        from_currency: "EUR".to_string(),
        to_asset: "USDC".to_string(),
        amount: Decimal::from_str("1000.00").expect("decimal"),
    }
}

#[test]
fn config_refuses_raw_keys_and_production_urls() {
    let resolver: Arc<dyn SecretResolver> = Arc::new(StubResolver);
    assert!(ReqwestExchangeClient::new(
        "https://api.example.com",
        "raw-key-value-not-a-ref",
        resolver.clone(),
        ExchangeEnvironment::TestFixtures,
    )
    .is_err());
    // Sandbox against a production-looking host: refused.
    assert!(ReqwestExchangeClient::new(
        "https://api.exchange.example",
        "secret://exchange/trade-key",
        resolver.clone(),
        ExchangeEnvironment::Sandbox,
    )
    .is_err());
    assert!(ReqwestExchangeClient::new(
        "https://testnet.exchange.example",
        "secret://exchange/trade-key",
        resolver,
        ExchangeEnvironment::Sandbox,
    )
    .is_ok());
}

#[tokio::test]
async fn fixture_server_round_trip_produces_locked_withdrawal_instruction() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/orders"))
        .and(header("x-api-key", "test-trade-key-value"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ord-1", "status": "filled", "filledAmount": "1084.20"
        })))
        .mount(&server)
        .await;
    let client = ReqwestExchangeClient::new(
        &server.uri(),
        "secret://exchange/trade-key",
        Arc::new(StubResolver),
        ExchangeEnvironment::TestFixtures,
    )
    .expect("client");
    let flow = ConversionFlow::new(client, "0xNODEDEPOSIT");
    let instruction = flow.convert(&request()).await.expect("instruction");
    assert_eq!(instruction.order_id, "ord-1");
    assert_eq!(instruction.amount.to_string(), "1084.20");
    assert_eq!(instruction.withdrawal_address, "0xNODEDEPOSIT");
    assert_eq!(flow.node_deposit_address(), "0xNODEDEPOSIT");
}

#[tokio::test]
async fn unfilled_order_produces_no_instruction() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/orders"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ord-2", "status": "rejected"
        })))
        .mount(&server)
        .await;
    let client = ReqwestExchangeClient::new(
        &server.uri(),
        "secret://exchange/trade-key",
        Arc::new(StubResolver),
        ExchangeEnvironment::TestFixtures,
    )
    .expect("client");
    let flow = ConversionFlow::new(client, "0xNODEDEPOSIT");
    assert!(flow.convert(&request()).await.is_err());
}

#[test]
fn withdrawal_address_change_needs_a_second_approver() {
    struct NeverClient;
    impl ExchangeClient for NeverClient {
        fn environment(&self) -> ExchangeEnvironment {
            ExchangeEnvironment::TestFixtures
        }
        async fn place_conversion(
            &self,
            _request: &ConversionRequest,
        ) -> Result<ConversionOrder, ExchangeError> {
            Err(ExchangeError::Transport("not used".to_string()))
        }
        async fn order_status(&self, _order_id: &str) -> Result<ConversionOrder, ExchangeError> {
            Err(ExchangeError::Transport("not used".to_string()))
        }
    }
    let mut flow = ConversionFlow::new(NeverClient, "0xNODEDEPOSIT");
    flow.propose_withdrawal_address_change("0xOTHER", "operator-a")
        .expect("propose");
    // The proposer cannot approve their own change.
    assert!(flow
        .approve_withdrawal_address_change("operator-a")
        .is_err());
    assert_eq!(flow.withdrawal_address(), "0xNODEDEPOSIT");
    // A second approver can.
    flow.approve_withdrawal_address_change("operator-b")
        .expect("approve");
    assert_eq!(flow.withdrawal_address(), "0xOTHER");
}
