//! Shopify order-bridge handler tests (feature `shopify`):
//! webhook -> invoice creation, recorded outcomes, link and
//! status surfaces. Split from tests.rs for the file-size cap;
//! shared fixtures and helpers live in the parent module.

use super::*;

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

#[tokio::test]
async fn shopify_webhook_negative_total_price_creates_no_invoice() {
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

    let body = order_body(777_101, "-1.00", "USD", "paid");
    let (status, value) = send_webhook(&fx, "orders/paid", &body, &webhook_signature(&body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["recorded"], "invalid_payload");
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert!(
        payments.is_empty(),
        "negative Shopify total_price must create no invoice"
    );
    fx.cleanup();
}

#[tokio::test]
async fn shopify_webhook_zero_total_price_creates_no_invoice() {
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

    let body = order_body(777_102, "0.00", "USD", "paid");
    let (status, value) = send_webhook(&fx, "orders/paid", &body, &webhook_signature(&body)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["recorded"], "rejected");
    let payments = fx
        .db
        .list_payments(fx.tenant_id, 10)
        .await
        .expect("list payments");
    assert!(
        payments.is_empty(),
        "zero Shopify total_price must create no invoice"
    );
    fx.cleanup();
}
