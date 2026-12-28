//! Dev-only test-infrastructure smoke proofs (wiremock + proptest + insta).
//!
//! These libraries are dev-dependencies only: they must never appear in
//! `cargo tree -e normal` (the release tree). This file proves each one
//! works against the node's real fee types from `sweeproute-core`.

use proptest::prelude::*;
use sweeproute_core::fees::{quote_split, SplitRequest};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// One wiremock test: a mock JSON-RPC/HTTP endpoint round-trip.
/// The client posts a JSON-RPC request to the mock server and the exact
/// mocked JSON response comes back over real HTTP on localhost.
#[tokio::test]
async fn wiremock_rpc_round_trip() {
    let server = MockServer::start().await;
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "eth_blockNumber",
        "params": []
    });
    let response = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": "0x2a"
    });
    Mock::given(method("POST"))
        .and(path("/rpc"))
        .and(body_json(&request))
        .respond_with(ResponseTemplate::new(200).set_body_json(&response))
        .expect(1)
        .mount(&server)
        .await;

    let client = reqwest::Client::new();
    let body: serde_json::Value = client
        .post(format!("{}/rpc", server.uri()))
        .json(&request)
        .send()
        .await
        .expect("mock RPC endpoint must respond")
        .error_for_status()
        .expect("mock RPC endpoint must return 200")
        .json()
        .await
        .expect("mock RPC response must be JSON");
    assert_eq!(body, response);
}

proptest! {
    /// Invoice amount split invariant, using the shared core's public
    /// types (`sweeproute_core::fees::quote_split` / `SplitRequest`):
    /// for every sweepable quote, merchant net + operator fee +
    /// platform fee equals the gross amount, in minor units.
    #[test]
    fn split_parts_sum_to_gross(
        amount in 1u128..10_000_000,
        flat_fee_usd_micros in 0u32..=1_000_000,
        platform_fee_bps in 1u16..=100,
        operator_fee_bps in 1u16..=1_500,
    ) {
        let quote = quote_split(&SplitRequest {
            amount,
            token_decimals: 6,
            flat_fee_usd_micros,
            platform_fee_bps,
            operator_fee_bps,
            has_operator: true,
            customer_pays: false,
        }).expect("inputs are inside the core fee caps");
        prop_assume!(quote.sweepable);
        prop_assert_eq!(
            quote.net_amount + quote.operator_fee + quote.platform_fee,
            quote.gross_amount
        );
        prop_assert_eq!(quote.gross_amount, amount);
    }
}

/// One insta snapshot: the fee-breakdown display string for a fixed
/// quote is pinned, so any display change is a reviewed diff.
#[test]
fn fee_breakdown_display_snapshot() {
    let quote = quote_split(&SplitRequest {
        amount: 100_000_000,
        token_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 200,
        has_operator: true,
        customer_pays: false,
    })
    .expect("fixed quote inputs are inside the core fee caps");
    assert!(quote.sweepable);
    let display = format!(
        "gross={} platform_fee={} operator_fee={} merchant_net={}",
        quote.gross_amount, quote.platform_fee, quote.operator_fee, quote.net_amount
    );
    insta::assert_snapshot!(
        display,
        @"gross=100000000 platform_fee=2000000 operator_fee=2000000 merchant_net=96000000"
    );
}
