use std::str::FromStr;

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

fn fixture_client(server: &MockServer) -> ReqwestExchangeClient {
    ReqwestExchangeClient::new(
        &server.uri(),
        "secret://exchange/trade-key",
        Arc::new(StubResolver),
        ExchangeEnvironment::TestFixtures,
    )
    .expect("client")
}

#[tokio::test]
async fn offramp_deposit_address_and_credit_watch_round_trip() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/deposit-addresses"))
        .and(header("x-api-key", "test-trade-key-value"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "address": "0xEXCHANGEDEPOSIT", "network": "bsc"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/deposits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "dep-1", "status": "credited", "creditedAmount": "100.00"
        })))
        .mount(&server)
        .await;
    let client = fixture_client(&server);
    let address = client
        .deposit_address("USDT", "bsc")
        .await
        .expect("deposit address");
    assert_eq!(address.address, "0xEXCHANGEDEPOSIT");
    assert_eq!(address.network, "bsc");
    let deposit = client
        .deposit_by_tx("0xTXHASH")
        .await
        .expect("deposit watch")
        .expect("deposit present");
    assert_eq!(deposit.deposit_id, "dep-1");
    assert_eq!(deposit.status, DepositStatus::Credited);
    assert_eq!(
        deposit.credited_amount,
        Some(Decimal::from_str("100.00").expect("decimal"))
    );
}

#[tokio::test]
async fn offramp_unseen_deposit_and_missing_quote_are_none_not_errors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/deposits"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/quotes/sell"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let client = fixture_client(&server);
    assert!(client
        .deposit_by_tx("0xUNSEEN")
        .await
        .expect("watch")
        .is_none());
    let sell = SellRequest {
        asset: "USDT".to_string(),
        fiat_currency: "AED".to_string(),
        amount: Decimal::from_str("100.00").expect("decimal"),
        rule: SellRule::Market,
    };
    assert!(client.quote_sell(&sell).await.expect("quote").is_none());
}

#[tokio::test]
async fn offramp_sell_and_withdrawal_round_trip_with_fiat_fields() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/sell-orders"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "sell-1", "status": "filled", "filledAmount": "100.00",
            "grossFiat": "367.25", "tradingFeeFiat": "2.76", "netFiat": "364.49"
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/fiat-withdrawals"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "wd-1", "status": "requested", "amount": "364.49", "fee": "25.00"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/fiat-withdrawals/wd-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "wd-1", "status": "completed", "amount": "364.49", "fee": "25.00"
        })))
        .mount(&server)
        .await;
    let client = fixture_client(&server);
    let order = client
        .place_sell(&SellRequest {
            asset: "USDT".to_string(),
            fiat_currency: "AED".to_string(),
            amount: Decimal::from_str("100.00").expect("decimal"),
            rule: SellRule::Limit {
                floor_rate: Decimal::from_str("3.60").expect("decimal"),
            },
        })
        .await
        .expect("sell");
    assert_eq!(order.status, OrderStatus::Filled);
    assert_eq!(
        order.gross_fiat,
        Some(Decimal::from_str("367.25").expect("decimal"))
    );
    assert_eq!(
        order.trading_fee_fiat,
        Some(Decimal::from_str("2.76").expect("decimal"))
    );
    assert_eq!(
        order.net_fiat,
        Some(Decimal::from_str("364.49").expect("decimal"))
    );
    let withdrawal = client
        .request_fiat_withdrawal(&FiatWithdrawalRequest {
            fiat_currency: "AED".to_string(),
            amount: Decimal::from_str("364.49").expect("decimal"),
            bank_account_id: "bank-7".to_string(),
        })
        .await
        .expect("withdrawal");
    assert_eq!(withdrawal.status, WithdrawalStatus::Requested);
    assert_eq!(
        withdrawal.fee,
        Some(Decimal::from_str("25.00").expect("decimal"))
    );
    let status = client
        .fiat_withdrawal_status("wd-1")
        .await
        .expect("withdrawal status");
    assert_eq!(status.status, WithdrawalStatus::Completed);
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
