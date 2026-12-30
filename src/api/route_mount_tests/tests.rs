//! Route-mount and auth-first tests for the optional
//! card-onramp, smart-bridge and fiat modules (split from
//! `src/api/tests.rs`): each mounted route refuses an anonymous
//! caller, and unconfigured provider webhooks fail closed.

use serde_json::json;

use super::super::RateLimiter;
use super::{start_test_server, test_state};

#[cfg(feature = "card-onramp")]
#[tokio::test]
async fn card_onramp_routes_are_mounted_and_auth_first() {
    // require_auth needs a live session family in the database, which this lazy-pool state does not have, so the positive flow is proven at
    // the store level in `card_onramp::tests`. Here the mounted routes are proven over HTTP: every session route refuses an anonymous caller with 401 (an
    // unmounted path would fall through to the SPA fallback), and the provider webhook fails closed with 503 while no validated config is stored.
    let session_secret = b"card-onramp-route-test-secret-0123456789".to_vec();
    let (state, secrets_dir) = test_state(
        RateLimiter::new(100, 60),
        RateLimiter::new(100, 60),
        session_secret,
    );
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/api/card-onramp/config"))
        .json(&json!({
            "providerId": "provider-sandbox",
            "environment": "sandbox",
            "providerBaseUrl": "https://sandbox.provider.example/api/v1",
            "webhookSecret": "unused-anon-value",
            "apiKey": "unused-anon-value",
        }))
        .send()
        .await
        .expect("anon config");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let resp = client
        .post(format!("{base}/api/card-onramp/sessions"))
        .json(&json!({"id": "s1", "amountCents": 10000, "currency": "USD"}))
        .send()
        .await
        .expect("anon session create");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let resp = client
        .get(format!("{base}/api/card-onramp/sessions/s1"))
        .send()
        .await
        .expect("anon session read");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let resp = client
        .post(format!("{base}/api/card-onramp/webhook"))
        .body("{}")
        .send()
        .await
        .expect("unconfigured webhook");
    assert_eq!(resp.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

#[cfg(feature = "smart-bridge")]
#[tokio::test]
async fn smart_bridge_routes_are_mounted_and_auth_first() {
    // Positive validation is proven in `smart_bridge::tests`;
    // here the mounted routes are proven over HTTP: both
    // refuse an anonymous caller with 401 (an unmounted path
    // would fall through to the SPA fallback).
    let session_secret = b"smart-bridge-route-test-secret-0123456789".to_vec();
    let (state, secrets_dir) = test_state(
        RateLimiter::new(100, 60),
        RateLimiter::new(100, 60),
        session_secret,
    );
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{base}/api/smart-bridge/policy"))
        .send()
        .await
        .expect("anon policy");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let resp = client
        .post(format!("{base}/api/smart-bridge/quotes/validate"))
        .json(&json!({
            "amountIn": "1000000",
            "amountOutMin": "999000",
            "providerFee": "0",
            "reportedSpreadBps": 10,
            "expiryTs": 9999999999_u64,
            "provider": "mock-testnet",
        }))
        .send()
        .await
        .expect("anon validate");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

#[cfg(feature = "fiat")]
#[tokio::test]
async fn fiat_routes_are_mounted_and_auth_first() {
    // Positive sandbox flow is proven in `fiat::tests`; here
    // the mounted routes are proven over HTTP: the sandbox
    // routes refuse an anonymous caller with 401, and the
    // provider webhook fails closed with 503 while no webhook
    // secret is configured in this test state.
    let session_secret = b"fiat-route-test-secret-0123456789abcdef".to_vec();
    let (state, secrets_dir) = test_state(
        RateLimiter::new(100, 60),
        RateLimiter::new(100, 60),
        session_secret,
    );
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/api/fiat/sandbox/quote"))
        .json(&json!({"amountMinor": 10000, "currency": "INR"}))
        .send()
        .await
        .expect("anon quote");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let resp = client
        .post(format!("{base}/api/fiat/sandbox/collections"))
        .json(&json!({"id": "txn-1", "amountMinor": 10000, "currency": "INR"}))
        .send()
        .await
        .expect("anon collection");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let resp = client
        .get(format!("{base}/api/fiat/sandbox/collections/txn-1"))
        .send()
        .await
        .expect("anon status");
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let resp = client
        .post(format!("{base}/api/fiat/webhook"))
        .body("{}")
        .send()
        .await
        .expect("unconfigured webhook");
    assert_eq!(resp.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}
