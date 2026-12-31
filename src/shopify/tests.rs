use super::*;

// Shopify's own documented webhook example digest for the body
// `{"foo":"bar"}` under the shared secret `hush`.
const DOC_SECRET: &str = "hush";
const DOC_BODY: &[u8] = br#"{"foo":"bar"}"#;
const DOC_SIGNATURE: &str = "kxsFTgDOlihbs91PqCBFjROWdTQGkFF0NzCvVuvOLsU=";

#[test]
fn shopify_webhook_valid_signature_accepted() {
    assert!(verify_shopify_webhook(DOC_SECRET, DOC_BODY, DOC_SIGNATURE));
}

#[test]
fn shopify_webhook_tampered_body_rejected() {
    assert!(!verify_shopify_webhook(
        DOC_SECRET,
        br#"{"foo":"baz"}"#,
        DOC_SIGNATURE
    ));
}

#[test]
fn shopify_webhook_wrong_secret_rejected() {
    assert!(!verify_shopify_webhook(
        "not-the-secret",
        DOC_BODY,
        DOC_SIGNATURE
    ));
}

#[test]
fn shopify_webhook_malformed_signatures_rejected() {
    assert!(!verify_shopify_webhook(
        DOC_SECRET,
        DOC_BODY,
        "!!!not-base64!!!"
    ));
    assert!(!verify_shopify_webhook(DOC_SECRET, DOC_BODY, ""));
    assert!(!verify_shopify_webhook("", DOC_BODY, DOC_SIGNATURE));
    // Valid base64, wrong digest length.
    assert!(!verify_shopify_webhook(DOC_SECRET, DOC_BODY, "aHVzaA=="));
}

#[test]
fn shopify_oauth_hmac_roundtrip_and_tamper() {
    let secret = "oauth-test-secret-value";
    let params = vec![
        ("shop".to_string(), "dev-store.myshopify.com".to_string()),
        ("timestamp".to_string(), "1700000000".to_string()),
    ];
    let message = "shop=dev-store.myshopify.com&timestamp=1700000000";
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(message.as_bytes());
    let digest = hex::encode(mac.finalize().into_bytes());
    assert!(verify_shopify_oauth_hmac(secret, &params, &digest));
    let tampered = vec![
        ("shop".to_string(), "evil-store.myshopify.com".to_string()),
        ("timestamp".to_string(), "1700000000".to_string()),
    ];
    assert!(!verify_shopify_oauth_hmac(secret, &tampered, &digest));
    assert!(!verify_shopify_oauth_hmac("", &params, &digest));
    assert!(!verify_shopify_oauth_hmac(secret, &params, "zzzz"));
}

#[test]
fn shopify_auth_url_and_token_form_shape() {
    let url = build_shopify_auth_url(
        "client-123",
        "https://node.example/api/shopify/oauth/callback",
        &["read_orders", "write_orders"],
        "dev-store.myshopify.com",
        "state-abc",
    );
    assert!(url.starts_with("https://dev-store.myshopify.com/admin/oauth/authorize?"));
    assert!(url.contains("client_id=client-123"));
    assert!(url.contains("scope=read_orders,write_orders"));
    assert!(url.contains("state=state-abc"));
    let form = build_token_exchange_form("client-123", "client-secret-value", "code-xyz");
    assert_eq!(form.len(), 4);
    assert!(form.contains(&("code".to_string(), "code-xyz".to_string())));
    assert!(form.contains(&("grant_type".to_string(), "authorization_code".to_string())));
}

#[test]
fn shopify_domain_validation() {
    assert_eq!(
        validate_shop_domain("Dev-Store.myshopify.com").as_deref(),
        Some("dev-store.myshopify.com")
    );
    assert_eq!(
        validate_shop_domain("  dev-store.myshopify.com ").as_deref(),
        Some("dev-store.myshopify.com")
    );
    for bad in [
        "",
        "myshopify.com",
        ".myshopify.com",
        "a.b.myshopify.com",
        "dev-store.example.com",
        "https://dev-store.myshopify.com",
        "dev-store.myshopify.com/admin",
        "-dev.myshopify.com",
        "dev-.myshopify.com",
        "dev_store.myshopify.com",
        "dev store.myshopify.com",
    ] {
        assert_eq!(validate_shop_domain(bad), None, "{bad}");
    }
}

#[test]
fn shopify_token_response_parsing() {
    let parsed = parse_token_response(
        br#"{"access_token":"shpua_x","scope":"read_orders","expires_in":3599,"refresh_token":"shprt_y"}"#,
    )
    .expect("valid response");
    assert_eq!(parsed.access_token, "shpua_x");
    assert_eq!(parsed.scope, "read_orders");
    assert_eq!(parsed.expires_in, Some(3599));
    assert_eq!(parsed.refresh_token.as_deref(), Some("shprt_y"));
    // Non-expiring shape: no expiry, no refresh token.
    let plain = parse_token_response(br#"{"access_token":"shpat_x","scope":"read_orders"}"#)
        .expect("valid response");
    assert_eq!(plain.expires_in, None);
    assert_eq!(plain.refresh_token, None);
    // Error payloads and empty tokens fail, never parse as success.
    assert!(parse_token_response(br#"{"error":"invalid_grant"}"#).is_err());
    assert!(parse_token_response(br#"{"access_token":"","scope":"read_orders"}"#).is_err());
    assert!(parse_token_response(b"not json").is_err());
    assert_eq!(
        token_endpoint_url("dev-store.myshopify.com"),
        "https://dev-store.myshopify.com/admin/oauth/access_token"
    );
}

fn mint_id_token(secret: &str, payload: &serde_json::Value) -> String {
    use base64::Engine as _;
    let encode = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let header = encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let body = encode(payload.to_string().as_bytes());
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(format!("{header}.{body}").as_bytes());
    let signature = encode(&mac.finalize().into_bytes());
    format!("{header}.{body}.{signature}")
}

fn id_token_payload() -> serde_json::Value {
    serde_json::json!({
        "iss": "https://dev-store.myshopify.com/admin",
        "dest": "https://dev-store.myshopify.com",
        "aud": "client-123",
        "sub": "12345678",
        "exp": 2_000_000_100,
        "nbf": 1_999_999_900,
        "iat": 1_999_999_900,
        "jti": "test-jti",
        "sid": "test-sid"
    })
}

#[test]
fn shopify_id_token_verifies_and_binds_the_shop() {
    let token = mint_id_token("id-token-secret", &id_token_payload());
    let claims = verify_shopify_id_token("id-token-secret", &token, "client-123", 2_000_000_000)
        .expect("valid id token");
    assert_eq!(claims.shop_domain, "dev-store.myshopify.com");
    assert_eq!(claims.subject, "12345678");
}

#[test]
fn shopify_id_token_refusals() {
    let secret = "id-token-secret";
    let now = 2_000_000_000;
    let good = mint_id_token(secret, &id_token_payload());
    // Wrong key, wrong audience, expired, future nbf, wrong iss.
    assert_eq!(
        verify_shopify_id_token("other-secret", &good, "client-123", now),
        Err(IdTokenError::BadSignature)
    );
    assert_eq!(
        verify_shopify_id_token(secret, &good, "client-999", now),
        Err(IdTokenError::WrongAudience)
    );
    let mut expired = id_token_payload();
    expired["exp"] = serde_json::json!(1_999_999_999);
    assert_eq!(
        verify_shopify_id_token(secret, &mint_id_token(secret, &expired), "client-123", now),
        Err(IdTokenError::NotYetValidOrExpired)
    );
    let mut early = id_token_payload();
    early["nbf"] = serde_json::json!(2_000_000_050);
    assert_eq!(
        verify_shopify_id_token(secret, &mint_id_token(secret, &early), "client-123", now),
        Err(IdTokenError::NotYetValidOrExpired)
    );
    let mut bad_iss = id_token_payload();
    bad_iss["iss"] = serde_json::json!("https://dev-store.myshopify.com");
    assert_eq!(
        verify_shopify_id_token(secret, &mint_id_token(secret, &bad_iss), "client-123", now),
        Err(IdTokenError::WrongDestination)
    );
    // Shape failures: two segments, padding, garbage, empty secret.
    assert_eq!(
        verify_shopify_id_token(secret, "only.two", "client-123", now),
        Err(IdTokenError::Malformed)
    );
    assert_eq!(
        verify_shopify_id_token(secret, &format!("{good}="), "client-123", now),
        Err(IdTokenError::Malformed)
    );
    assert_eq!(
        verify_shopify_id_token("", &good, "client-123", now),
        Err(IdTokenError::BadClaims)
    );
    // Algorithm confusion and alg=none must be refused.
    {
        use base64::Engine as _;
        let encode = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let body = encode(id_token_payload().to_string().as_bytes());
        let none_hdr = encode(br#"{"alg":"none","typ":"JWT"}"#);
        assert_eq!(
            verify_shopify_id_token(secret, &format!("{none_hdr}.{body}."), "client-123", now),
            Err(IdTokenError::Malformed)
        );
        let rs_hdr = encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
        mac.update(format!("{rs_hdr}.{body}").as_bytes());
        let sig = encode(&mac.finalize().into_bytes());
        assert_eq!(
            verify_shopify_id_token(secret, &format!("{rs_hdr}.{body}.{sig}"), "client-123", now),
            Err(IdTokenError::UnexpectedAlgorithm)
        );
        let hs384_hdr = encode(br#"{"alg":"HS384","typ":"JWT"}"#);
        assert_eq!(
            verify_shopify_id_token(
                secret,
                &format!("{hs384_hdr}.{body}.{sig}"),
                "client-123",
                now
            ),
            Err(IdTokenError::UnexpectedAlgorithm)
        );
    }
    // Bad dest or empty sub must be refused.
    let mut bad_dest = id_token_payload();
    bad_dest["dest"] = serde_json::json!("http://dev-store.myshopify.com");
    assert_eq!(
        verify_shopify_id_token(secret, &mint_id_token(secret, &bad_dest), "client-123", now),
        Err(IdTokenError::WrongDestination)
    );
    let mut empty_sub = id_token_payload();
    empty_sub["sub"] = serde_json::json!("   ");
    assert_eq!(
        verify_shopify_id_token(
            secret,
            &mint_id_token(secret, &empty_sub),
            "client-123",
            now
        ),
        Err(IdTokenError::BadClaims)
    );
    // Grant form shapes.
    let form = build_token_exchange_grant_form("cid", "sec", "idtok");
    assert!(form.contains(&(
        "grant_type".to_string(),
        "urn:ietf:params:oauth:grant-type:token-exchange".to_string()
    )));
    assert!(form.contains(&("expiring".to_string(), "1".to_string())));
    let refresh = build_refresh_token_form("cid", "sec", "shprt_x");
    assert!(refresh.contains(&("grant_type".to_string(), "refresh_token".to_string())));
    assert!(refresh.contains(&("refresh_token".to_string(), "shprt_x".to_string())));
}

#[test]
fn shopify_order_mapping_exact_amounts() {
    let order = ShopifyOrderWebhook {
        id: 5_432_109,
        total_price: "109.95".to_string(),
        currency: "usd".to_string(),
        financial_status: "paid".to_string(),
    };
    let draft = order_to_invoice_draft(&order).expect("valid order");
    assert_eq!(draft.amount_minor, 10_995);
    assert_eq!(draft.currency, "USD");
    assert!(draft.shopify_reported_paid);
    let unpaid = ShopifyOrderWebhook {
        financial_status: "pending".to_string(),
        ..order.clone()
    };
    assert!(
        !order_to_invoice_draft(&unpaid)
            .expect("valid")
            .shopify_reported_paid
    );
}

#[test]
fn shopify_order_mapping_rejects_bad_inputs() {
    for (total, currency) in [
        ("-1.00", "USD"),
        ("1.005", "USD"),
        ("abc", "USD"),
        ("10.00", "US"),
        ("10.00", "US1"),
    ] {
        let order = ShopifyOrderWebhook {
            id: 7,
            total_price: total.to_string(),
            currency: currency.to_string(),
            financial_status: "paid".to_string(),
        };
        assert!(
            order_to_invoice_draft(&order).is_err(),
            "{total} {currency}"
        );
    }
    let zero = ShopifyOrderWebhook {
        id: 0,
        total_price: "1.00".to_string(),
        currency: "USD".to_string(),
        financial_status: "paid".to_string(),
    };
    assert_eq!(
        order_to_invoice_draft(&zero),
        Err(ShopifyMappingError::InvalidOrderId)
    );
}
