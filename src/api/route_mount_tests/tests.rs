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

#[cfg(feature = "card-onramp")]
#[tokio::test]
async fn card_onramp_session_nonpositive_amount_rejected() {
    let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL")
        .expect("SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres");
    let suffix = format!("card_onramp_amt_{}", uuid::Uuid::new_v4().simple());
    let db = crate::db::NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root_row) = db
        .create_initial_setup(
            "tenant-card-amt",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-card-amt@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let family_id = db
        .create_refresh_family(
            tenant.id,
            root_row.id,
            &crate::auth::sha256_hex("refresh-card-amt"),
            1,
        )
        .await
        .expect("create session family");
    let session_secret = b"card-onramp-amt-test-secret-0123456789".to_vec();
    let token = crate::auth::issue_session_token(
        &session_secret,
        &crate::auth::SessionClaims {
            user_id: root_row.id,
            tenant_id: tenant.id,
            email: "root-card-amt@test.local".to_string(),
            role: "root".to_string(),
            family_id: Some(family_id),
            exp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token");
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(100, 60),
        RateLimiter::new(100, 60),
        session_secret,
    );
    std::sync::Arc::get_mut(&mut state)
        .expect("unique test state")
        .db = db;
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();

    let cfg = client
        .post(format!("{base}/api/card-onramp/config"))
        .bearer_auth(&token)
        .json(&json!({
            "providerId": "provider-sandbox",
            "environment": "sandbox",
            "providerBaseUrl": "https://sandbox.provider.example/api/v1",
            "webhookSecret": "sandbox-card-onramp-webhook-secret-0123456789",
            "apiKey": "sandbox-card-onramp-api-key-0123456789abcdef",
        }))
        .send()
        .await
        .expect("configure card-onramp");
    assert_eq!(cfg.status(), reqwest::StatusCode::OK);

    for bad in [0_i64, -5_i64] {
        let resp = client
            .post(format!("{base}/api/card-onramp/sessions"))
            .bearer_auth(&token)
            .json(&json!({
                "id": format!("sess-bad-{bad}"),
                "amountCents": bad,
                "currency": "USD",
            }))
            .send()
            .await
            .expect("create bad card-onramp session");
        assert_eq!(
            resp.status(),
            reqwest::StatusCode::BAD_REQUEST,
            "expected 400 for amountCents={bad}"
        );
    }
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}
