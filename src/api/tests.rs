use axum::{http::HeaderMap, Json};
use serde_json::{json, Value};

use super::session::{
    new_refresh_token, presented_refresh_token, refresh_cookie_header, session_cookie_header,
    RefreshReq,
};
use super::terms::{effective_operator_collector, resolve_invoice_fees};
use super::*;
use sweeproute_core::constants::{MAX_PLATFORM_FEE_BPS, MAX_PLATFORM_FLAT_USD_MICROS};

#[cfg(feature = "fiat")]
#[path = "fiat_tests/tests.rs"]
mod fiat_tests;
#[cfg(feature = "fiat-gmail")]
#[path = "gmail_poll_tests/tests.rs"]
mod gmail_poll_tests;
#[cfg(feature = "fiat-gmail")]
#[path = "gmail_tests/tests.rs"]
mod gmail_tests;
#[cfg(feature = "onramp-embed")]
#[path = "onramp_embed_tests/tests.rs"]
mod onramp_embed_tests;
#[path = "owasp_tests/tests.rs"]
mod owasp_tests;
#[path = "rbac_tests/tests.rs"]
mod rbac_tests;
#[cfg(feature = "shopify")]
#[path = "shopify_tests/tests.rs"]
mod shopify_tests;
#[cfg(feature = "fiat")]
#[path = "unified_checkout_tests/tests.rs"]
mod unified_checkout_tests;
#[cfg(all(feature = "fiat", feature = "wallet-registry"))]
#[path = "wallet_registry_tests/tests.rs"]
mod wallet_registry_tests;

use std::time::{SystemTime, UNIX_EPOCH};

use crate::auth::{issue_session_token, SessionClaims};

fn test_state(
    rate_limiter: RateLimiter,
    sensitive_auth_rate_limiter: RateLimiter,
    session_secret: Vec<u8>,
) -> (Arc<NodeState>, std::path::PathBuf) {
    let secrets_dir = std::env::temp_dir().join(format!("sweeproute-api-test-{}", Uuid::new_v4()));
    let state = NodeState {
        db: NodeDb::connect_lazy("postgres://test:test@127.0.0.1/sweeproute")
            .expect("lazy test database pool"),
        secrets: Arc::new(
            crate::secrets::FileSecretProvider::with_master_key(
                &secrets_dir,
                &secrecy::SecretString::from("api-test-master-key-material-32-chars".to_string()),
            )
            .expect("test secret directory"),
        ),
        setup_token: Some("setup-test-token".to_string()),
        allowed_origin: None,
        session_secret,
        init_code_hash: parse_bytes32(sweeproute_core::constants::VERIFIED_INIT_CODE_HASH)
            .expect("verified init code hash"),
        factories: HashMap::new(),
        bsc_testnet_usdt: None,
        chain_rpcs: HashMap::new(),
        chain_integrity: Arc::new(std::sync::RwLock::new(HashMap::new())),
        allow_dev_defaults: true,
        cloud: CloudFailoverClient::from_csv(""),
        signed_config: Arc::new(crate::signed_config::SignedConfigGate::disabled()),
        modules: sweeproute_modules::ModuleSet::all_compiled(),
        rate_limiter: Arc::new(std::sync::Mutex::new(rate_limiter)),
        sensitive_auth_rate_limiter: Arc::new(std::sync::Mutex::new(sensitive_auth_rate_limiter)),
        #[cfg(feature = "remote-patch")]
        remote_patch: Arc::new(std::sync::Mutex::new(
            crate::remote_patch::PatchBook::default(),
        )),
        #[cfg(feature = "card-onramp")]
        card_onramp: Arc::new(std::sync::Mutex::new(crate::card_onramp::OnrampStore::new())),
        #[cfg(feature = "fiat")]
        fiat: Arc::new(std::sync::Mutex::new(crate::fiat::FiatRouteState::new(
            None,
        ))),
        #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
        wallet_registry: Arc::new(std::sync::Mutex::new(
            crate::wallet_registry::WalletRegistry::new(),
        )),
        #[cfg(feature = "shopify")]
        shopify: None,
        #[cfg(feature = "fiat-gmail")]
        gmail: None,
        #[cfg(feature = "onramp-embed")]
        onramp: Arc::new(crate::onramp_embed::OnrampRuntime {
            provider: None,
            fee_bearer: crate::onramp_embed::FeeBearer::Payer,
            unconfigured_reason: Some("test state".to_string()),
        }),
    };
    (Arc::new(state), secrets_dir)
}

async fn start_test_server(state: Arc<NodeState>) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("test listener");
    let addr = listener.local_addr().expect("test listener address");
    let server = tokio::spawn(async move {
        axum::serve(listener, build_router(state))
            .await
            .expect("test server");
    });
    (format!("http://{addr}"), server)
}

#[tokio::test]
async fn unproven_invoice_chain_returns_503_before_database_access() {
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(60, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        vec![0; 32],
    );
    let state = Arc::get_mut(&mut state).expect("unique test state");
    state.allow_dev_defaults = false;
    state.factories.insert(
        84532,
        parse_address("0x1000000000000000000000000000000000000001").expect("factory address"),
    );
    state
        .chain_integrity
        .write()
        .expect("chain integrity lock")
        .insert(
            84532,
            crate::integrity::ChainIntegrityStatus {
                chain_id: 84532,
                verified: false,
                error: Some("RPC preflight failed".to_string()),
            },
        );
    let project = crate::db::ProjectRecord {
        id: Uuid::new_v4(),
        tenant_id: Uuid::new_v4(),
        name: "test".to_string(),
        recipient_address: "0x0000000000000000000000000000000000000001".to_string(),
        fee_payer_mode: "merchant_absorbs".to_string(),
        webhook_url: None,
        operator_fee_bps: 0,
        created_at: time::OffsetDateTime::now_utc(),
        disabled_at: None,
    };
    let result = create_payment_inner(
        state,
        project.tenant_id,
        project,
        84532,
        "unproven-chain",
        "50000000",
        30,
    )
    .await;
    let (status, Json(body)) = result.unwrap_err();
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("integrity unproven"));
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

#[tokio::test]
async fn c10_auth_route_rate_limits_are_enforced_over_http() {
    let user_id = Uuid::new_v4();
    let tenant_id = Uuid::new_v4();
    let family_id = Uuid::new_v4();
    let session_secret = b"test-session-secret-with-at-least-32-bytes".to_vec();
    let token = issue_session_token(
        &session_secret,
        &SessionClaims {
            user_id,
            tenant_id,
            email: "admin@example.com".to_string(),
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
    let api_key = "sr_live_http_rate_limit_test";
    let keys = [
        "auth:setup".to_string(),
        format!("apikey:{}", &sha256_hex(api_key)[..12]),
    ];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_secs();
    let mut limiter = RateLimiter::new(1, 60);
    for key in keys {
        assert!(limiter.allow(&key, now));
    }
    let mut sensitive_auth_limiter =
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS);
    for key in [
        "auth:login:admin@example.com".to_string(),
        format!("auth:totp:setup:{user_id}"),
        format!("auth:totp:verify:{user_id}"),
        format!("auth:totp:disable:{user_id}"),
    ] {
        for _ in 0..SENSITIVE_AUTH_MAX_ATTEMPTS {
            assert!(sensitive_auth_limiter.allow(&key, now));
        }
    }
    let (state, secrets_dir) = test_state(limiter, sensitive_auth_limiter, session_secret);
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    let requests = [
        client.post(format!("{base}/api/auth/setup")).json(&json!({
            "setupToken": "setup-test-token", "tenantName": "test", "mode": "hybrid",
            "email": "admin@example.com", "password": "StrongPassword123!"
        })),
        client.post(format!("{base}/api/auth/login")).json(&json!({
            "email": "admin@example.com", "password": "StrongPassword123!"
        })),
        client
            .post(format!("{base}/api/auth/totp/setup"))
            .bearer_auth(&token)
            .json(&json!({"password": "StrongPassword123!"})),
        client
            .post(format!("{base}/api/auth/totp/verify"))
            .bearer_auth(&token)
            .json(&json!({"code": "123456"})),
        client
            .post(format!("{base}/api/auth/totp/disable"))
            .bearer_auth(&token)
            .json(&json!({"password": "StrongPassword123!", "code": "123456"})),
        client
            .post(format!("{base}/api/v1/invoices"))
            .header("X-API-Key", api_key)
            .json(&json!({"chainId": 84532, "orderId": "rate-limit", "baseAmount": "1"})),
    ];
    for request in requests {
        let response = request.send().await.expect("HTTP request");
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    }
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

#[test]
fn c10_sensitive_auth_rate_limit_is_five_attempts_per_identity_per_minute() {
    assert_eq!(SENSITIVE_AUTH_MAX_ATTEMPTS, 5);
    assert_eq!(SENSITIVE_AUTH_WINDOW_SECS, 60);
    let mut limiter = RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS);
    let now = 1_000;
    for _ in 0..SENSITIVE_AUTH_MAX_ATTEMPTS {
        assert!(limiter.allow("auth:login:user@example.com", now));
        assert!(limiter.allow("auth:totp:user-1", now));
    }
    assert!(!limiter.allow("auth:login:user@example.com", now));
    assert!(!limiter.allow("auth:totp:user-1", now));
    assert!(limiter.allow("auth:login:other@example.com", now));
    assert!(limiter.allow("auth:totp:user-2", now));
    assert!(limiter.allow(
        "auth:login:user@example.com",
        now + SENSITIVE_AUTH_WINDOW_SECS,
    ));
}

#[tokio::test]
async fn c10_totp_secret_cleanup_removes_pending_secret_from_provider() {
    let (state, secrets_dir) = test_state(
        RateLimiter::new(60, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        b"test-session-secret-with-at-least-32-bytes".to_vec(),
    );
    let (reference, _) = state
        .secrets
        .put(
            "pending-totp-test",
            &secrecy::SecretString::from("pending-secret"),
        )
        .expect("store pending TOTP secret");
    assert!(state.secrets.get(&reference).is_ok());

    delete_secret_ref(&state, reference.as_str());

    assert!(state.secrets.get(&reference).is_err());
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

#[tokio::test]
async fn c20_session_signature_is_checked_on_the_http_auth_path() {
    let session_secret = b"test-session-secret-with-at-least-32-bytes".to_vec();
    let (state, secrets_dir) = test_state(
        RateLimiter::new(60, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret.clone(),
    );
    let (base, server) = start_test_server(state).await;
    let claims = SessionClaims {
        user_id: Uuid::new_v4(),
        tenant_id: Uuid::new_v4(),
        email: "auth@example.com".to_string(),
        role: "root".to_string(),
        family_id: Some(Uuid::new_v4()),
        exp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_secs()
            + 600,
    };
    let valid = issue_session_token(&session_secret, &claims).expect("session token");
    let (payload, signature) = valid.split_once('.').expect("token separator");
    let replacement = if signature.starts_with('0') { '1' } else { '0' };
    let tampered = format!("{payload}.{replacement}{}", &signature[1..]);
    let client = reqwest::Client::new();
    let invalid = client
        .get(format!("{base}/api/cloud/status"))
        .bearer_auth(tampered)
        .send()
        .await
        .expect("invalid-token request");
    let invalid_body: Value = invalid.json().await.expect("invalid-token response");
    assert_eq!(invalid_body["error"], "invalid or expired session token");
    let valid = client
        .get(format!("{base}/api/cloud/status"))
        .bearer_auth(valid)
        .send()
        .await
        .expect("valid-token request");
    let valid_body: Value = valid.json().await.expect("valid-token response");
    assert_eq!(valid_body["error"], "session revoked");
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
    assert!(
        include_str!("../auth.rs").contains("expected.as_bytes().ct_eq(sig_hex.as_bytes())"),
        "session token verification must use subtle constant-time comparison"
    );
}

#[test]
fn cookie_headers_are_httponly_strict_and_scoped() {
    let session = session_cookie_header("tok123");
    let v = session.to_str().unwrap();
    assert!(v.starts_with("sr_session=tok123; HttpOnly; SameSite=Strict; Path=/;"));
    assert!(v.contains("Max-Age=900"));
    let refresh = refresh_cookie_header("rtok");
    let v = refresh.to_str().unwrap();
    assert!(v.starts_with("sr_refresh=rtok;"));
    assert!(v.contains("Path=/api/auth"));
    assert!(v.contains(&format!("Max-Age={}", 30 * 86_400)));
}

#[test]
fn extract_cookie_finds_named_nonempty_value() {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("sr_session=abc; sr_refresh=xyz; empty="),
    );
    assert_eq!(extract_cookie(&headers, "sr_session"), Some("abc"));
    assert_eq!(extract_cookie(&headers, "sr_refresh"), Some("xyz"));
    assert_eq!(extract_cookie(&headers, "empty"), None);
    assert_eq!(extract_cookie(&headers, "missing"), None);
    assert_eq!(extract_cookie(&HeaderMap::new(), "sr_session"), None);
}

#[test]
fn presented_refresh_token_prefers_body_then_cookie() {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("sr_refresh=cookie-tok"),
    );
    let body = Json(RefreshReq {
        refresh_token: Some(" body-tok ".to_string()),
    });
    assert_eq!(
        presented_refresh_token(&headers, Some(&body)).as_deref(),
        Some("body-tok")
    );
    let empty = Json(RefreshReq {
        refresh_token: Some("  ".to_string()),
    });
    assert_eq!(
        presented_refresh_token(&headers, Some(&empty)).as_deref(),
        Some("cookie-tok")
    );
    assert_eq!(
        presented_refresh_token(&headers, None).as_deref(),
        Some("cookie-tok")
    );
    assert_eq!(presented_refresh_token(&HeaderMap::new(), None), None);
}

#[test]
fn auth_response_keeps_refresh_token_cookie_only() {
    let resp = auth_response(StatusCode::OK, json!({"ok": true}), "access1", "refresh1");
    assert_eq!(resp.status(), StatusCode::OK);
    let cookies: Vec<String> = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect();
    assert_eq!(cookies.len(), 2);
    assert!(cookies.iter().any(|c| c.starts_with("sr_session=access1;")));
    assert!(cookies
        .iter()
        .any(|c| c.starts_with("sr_refresh=refresh1;")));
}

#[test]
fn error_shape_and_defaults() {
    let (status, Json(body)) = err(StatusCode::BAD_REQUEST, "nope");
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({"error": "nope"}));
    assert_eq!(default_fee_payer(), "merchant_absorbs");
    assert_eq!(default_zero(), "0");
    assert_eq!(default_status(), "planned");
    assert_eq!(default_wait(), 21600);
    assert_eq!(default_rate(), 100);
    assert!(new_refresh_token().starts_with("sr_refresh_"));
}

#[test]
fn c_core_zero_operator_bps_zeroes_collector() {
    let collector = parse_address("0x00000000000000000000000000000000000009E2").unwrap();
    assert_eq!(effective_operator_collector(collector, 0), ZERO_ADDRESS);
    assert_eq!(effective_operator_collector(collector, 200), collector);
    assert_eq!(
        effective_operator_collector(ZERO_ADDRESS, 200),
        ZERO_ADDRESS
    );
}

#[cfg(feature = "sweeper")]
#[test]
fn c8_empty_ui_confirmation_payload_is_rejected_before_database_access() {
    let request: ConfirmSweepReq = serde_json::from_value(json!({})).unwrap();
    let (status, Json(body)) = required_confirm_tx_hash(&request).unwrap_err();
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        "txHash is required (confirm-without-tx is forbidden)"
    );
}

#[test]
fn caller_fee_overrides_are_ignored_and_project_terms_are_reused() {
    let request = json!({
        "projectId": Uuid::new_v4(),
        "chainId": 84532,
        "orderId": "caller-fees",
        "baseAmount": "50000000",
        "expiresMinutes": 60,
        "feePayerMode": "customer_pays",
        "flatFeeUsdMicros": 0,
        "platformFeeBps": 0,
        "operatorFeeBps": 0
    });
    let session_request: CreatePaymentReq =
        serde_json::from_value(request.clone()).expect("session invoice request");
    let api_key_request: ApiInvoiceReq =
        serde_json::from_value(request).expect("API-key invoice request");

    assert_eq!(session_request.expires_minutes, 60);
    assert_eq!(api_key_request.expires_minutes, 60);
    assert_eq!(session_request.base_amount, "50000000");
    assert_eq!(api_key_request.base_amount, "50000000");

    let configured_collector = parse_address("0x00000000000000000000000000000000000009E2").unwrap();
    let fees = resolve_invoice_fees("merchant_absorbs", 200, configured_collector)
        .expect("project fee terms");
    assert!(!fees.customer_pays);
    assert_eq!(fees.operator_fee_bps, 200);
    assert_eq!(fees.operator_collector, configured_collector);
    assert_eq!(fees.flat_fee_usd_micros, MAX_PLATFORM_FLAT_USD_MICROS);
    assert_eq!(fees.platform_fee_bps, MAX_PLATFORM_FEE_BPS);

    let split = quote_split(&SplitRequest {
        amount: 50_000_000,
        token_decimals: 6,
        flat_fee_usd_micros: fees.flat_fee_usd_micros,
        platform_fee_bps: fees.platform_fee_bps,
        operator_fee_bps: fees.operator_fee_bps,
        has_operator: fees.operator_collector != ZERO_ADDRESS,
        customer_pays: fees.customer_pays,
    })
    .expect("configured project fee quote");
    assert!(split.sweepable);
    assert_eq!(split.gross_amount, 50_000_000);
    assert!(split.platform_fee > 0);
    assert!(split.operator_fee > 0);

    let terms = DepositTerms {
        recipient: parse_address("0x0000000000000000000000000000000000000003").unwrap(),
        operator_collector: fees.operator_collector,
        order_id: [0; 32],
        token: parse_address("0x0000000000000000000000000000000000000004").unwrap(),
        expected_decimals: 6,
        flat_fee_usd_micros: fees.flat_fee_usd_micros,
        platform_fee_bps: fees.platform_fee_bps,
        operator_fee_bps: fees.operator_fee_bps,
        min_gross_amount: split.gross_amount,
    };
    assert_eq!(terms.operator_collector, configured_collector);
    assert_eq!(terms.flat_fee_usd_micros, MAX_PLATFORM_FLAT_USD_MICROS);
    assert_eq!(terms.platform_fee_bps, MAX_PLATFORM_FEE_BPS);
    assert_eq!(terms.operator_fee_bps, 200);
    assert_eq!(terms.min_gross_amount, split.gross_amount);

    assert!(resolve_invoice_fees("nobody_pays", 200, configured_collector).is_err());
}

#[test]
fn invoice_expiry_defaults_to_thirty_minutes() {
    let request: ApiInvoiceReq = serde_json::from_value(json!({
        "chainId": 84532,
        "orderId": "default-expiry",
        "baseAmount": "50000000"
    }))
    .expect("API-key invoice request");
    assert_eq!(request.expires_minutes, 30);
}

#[tokio::test]
async fn c28_disabled_modules_answer_404_and_core_stays_mounted() {
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(60, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        vec![0; 32],
    );
    Arc::get_mut(&mut state).expect("unique test state").modules =
        sweeproute_modules::ModuleSet::minimal();
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    for path in [
        "/api/overview",
        "/api/escrow",
        "/api/cloud/status",
        "/api/watcher/status",
        "/api/sweeps",
        "/api/webhooks/deliveries",
        "/api/payments",
    ] {
        let resp = client
            .get(format!("{base}{path}"))
            .send()
            .await
            .expect("disabled module request");
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let resp = client
        .post(format!("{base}/api/v1/invoices"))
        .send()
        .await
        .expect("merchant api request");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    // Core health stays mounted; the lazy test database is down, so the
    // honest answer is 503, never 404.
    let resp = client
        .get(format!("{base}/health"))
        .send()
        .await
        .expect("health request");
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    server.abort();
    let _ = std::fs::remove_dir_all(secrets_dir);
}

#[tokio::test]
async fn keyless_invoice_creation_returns_401_before_body_validation() {
    let (state, secrets_dir) = test_state(
        RateLimiter::new(60, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        vec![7; 32],
    );
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    for path in ["/api/v1/invoices", "/api/payments"] {
        let response = client
            .post(format!("{base}{path}"))
            .json(&json!({}))
            .send()
            .await
            .expect("HTTP request");
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "keyless {path} must return 401 before body validation"
        );
    }
    server.abort();
    std::fs::remove_dir_all(secrets_dir).expect("remove test secret directory");
}

#[test]
fn c29_signed_fee_policy_overrides_invoice_fee_terms() {
    use sweeproute_core::signedconfig::{FeeSource, LockedFeeTerms, ResolvedFeeTerms};
    let collector = parse_address("0x00000000000000000000000000000000000009E2").unwrap();
    let locked = LockedFeeTerms {
        terms: ResolvedFeeTerms {
            flat_micros: 500_000,
            platform_bps: 50,
            operator_markup_bps: 200,
            source: FeeSource::MerchantOverride,
        },
        config_epoch: 9,
    };
    let fees = resolve_invoice_fees_with_signed("merchant_absorbs", 999, collector, Some(locked))
        .expect("signed fee terms");
    assert_eq!(fees.flat_fee_usd_micros, 500_000);
    assert_eq!(fees.platform_fee_bps, 50);
    assert_eq!(fees.operator_fee_bps, 200);
    assert_eq!(fees.operator_collector, collector);
    let standalone = resolve_invoice_fees_with_signed("merchant_absorbs", 200, collector, None)
        .expect("standalone fee terms");
    assert_eq!(standalone.flat_fee_usd_micros, MAX_PLATFORM_FLAT_USD_MICROS);
    assert_eq!(standalone.platform_fee_bps, MAX_PLATFORM_FEE_BPS);
    assert_eq!(standalone.operator_fee_bps, 200);
}

#[cfg(feature = "card-onramp")]
#[tokio::test]
async fn card_onramp_routes_are_mounted_and_auth_first() {
    // require_auth needs a live session family in the database,
    // which this lazy-pool state does not have, so the positive
    // flow is proven at the store level in `card_onramp::tests`.
    // Here the mounted routes are proven over HTTP: every
    // session route refuses an anonymous caller with 401 (an
    // unmounted path would fall through to the SPA fallback),
    // and the provider webhook fails closed with 503 while no
    // validated config is stored.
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

/// Feature-off proof for the Shopify product integration: in a
/// build without the `shopify` feature the module is not
/// compiled in, so none of its routes exist. The router here
/// runs with every optional module off, so no SPA fallback can
/// mask a missing route behind an index page.
#[cfg(not(feature = "shopify"))]
#[tokio::test]
async fn shopify_routes_absent_when_feature_off() {
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(60, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        vec![0; 32],
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.modules = sweeproute_modules::ModuleSet::minimal();
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    for (method, path) in [
        ("GET", "/api/shopify/install"),
        ("GET", "/api/shopify/oauth/callback"),
        ("POST", "/api/shopify/token-exchange"),
        ("POST", "/api/shopify/token-refresh"),
        ("POST", "/api/shopify/link"),
        ("POST", "/api/shopify/webhook"),
        ("GET", "/api/shopify/status"),
        ("GET", "/shopify/status"),
    ] {
        let response = match method {
            "GET" => client.get(format!("{base}{path}")).send().await,
            _ => client.post(format!("{base}{path}")).send().await,
        }
        .expect("feature-off probe");
        assert_eq!(
            response.status(),
            reqwest::StatusCode::NOT_FOUND,
            "{method} {path} must not exist without the shopify feature"
        );
    }
    server.abort();
    let _ = std::fs::remove_dir_all(secrets_dir);
}
