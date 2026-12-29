//! Unified checkout tests (feature `fiat`): one link, one
//! page, rail payloads only after the customer's choice, and
//! an exactly-once close when both rails complete.
//!
//! Fixtures are shared with the fiat handler tests
//! (`super::fiat_tests`).

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use super::fiat_tests::{client, merchant_fixture, MerchantFixture};

const DEPOSIT_ADDRESS: &str = "0x2000000000000000000000000000000000000002";

async fn post_json(
    http: &reqwest::Client,
    url: String,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = http.post(url).json(&body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.expect("post");
    let status = response.status();
    let value: Value = response.json().await.expect("json body");
    (status, value)
}

async fn get_json(http: &reqwest::Client, url: String) -> (StatusCode, Value) {
    let response = http.get(url).send().await.expect("get");
    let status = response.status();
    let value: Value = response.json().await.expect("json body");
    (status, value)
}

/// Insert a crypto payment row for the merchant's project
/// directly (the factory deposit flow is another packet's
/// surface; the unified checkout only links the payment).
async fn seed_payment(fx: &MerchantFixture, project_id: Uuid) -> Uuid {
    let pool = fx.db.test_pool();
    let deposit_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt, recipient_address, operator_collector, deposit_address)
         VALUES ($1, $2, 84532, 'unified-order-1', '0x00', 'salt-1', '0x1000000000000000000000000000000000000003', '0x1000000000000000000000000000000000000003', $3)",
    )
    .bind(deposit_id)
    .bind(project_id)
    .bind(DEPOSIT_ADDRESS)
    .execute(pool)
    .await
    .expect("seed deposit address");
    let payment_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol, token_decimals, base_amount, expected_amount, fee_payer_mode, expires_at)
         VALUES ($1, $2, $3, 84532, '0x4000000000000000000000000000000000000004', 'USDC', 6, '1200000', '1200000', 'merchant_absorbs', now() + interval '1 hour')",
    )
    .bind(payment_id)
    .bind(project_id)
    .bind(deposit_id)
    .execute(pool)
    .await
    .expect("seed payment");
    payment_id
}

/// Merchant rail account + invoice in project A; returns the
/// fiat invoice id.
async fn seed_fiat_invoice(fx: &MerchantFixture) -> String {
    let http = client();
    let rail_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let (status, account) = post_json(
        &http,
        format!("{rail_path}/rail-accounts"),
        Some(&fx.merchant_token),
        json!({ "rail": "upi", "vpa": "merchant-a@okaxis", "payeeName": "Merchant A" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "rail account: {account}");
    let account_id = account["id"].as_str().expect("account id").to_string();
    let (status, _) = post_json(
        &http,
        format!("{rail_path}/rail-accounts/{account_id}/attest"),
        Some(&fx.merchant_token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "attest");
    let (status, invoice) = post_json(
        &http,
        format!("{rail_path}/invoices"),
        Some(&fx.merchant_token),
        json!({
            "railAccountId": account_id,
            "externalRef": "unified-order-1",
            "amountFiatMinor": 10_050,
            "amountUsdMicros": 1_200_000,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "invoice: {invoice}");
    invoice["id"].as_str().expect("invoice id").to_string()
}

async fn create_unified(fx: &MerchantFixture, payment_id: Uuid, fiat_invoice_id: &str) -> Value {
    let http = client();
    let (status, created) = post_json(
        &http,
        format!("{}/api/projects/{}/checkout/unified", fx.base, fx.project_a),
        Some(&fx.merchant_token),
        json!({ "paymentId": payment_id, "fiatInvoiceId": fiat_invoice_id }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create unified: {created}");
    created
}

async fn checkout_complete_webhooks(fx: &MerchantFixture) -> i64 {
    let row: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM webhook_deliveries WHERE event_type = 'checkout.complete'",
    )
    .fetch_one(fx.db.test_pool())
    .await
    .expect("count webhooks");
    row.0
}

#[tokio::test]
async fn unified_checkout_closes_once_when_both_rails_complete() {
    let fx = merchant_fixture().await;
    let http = client();
    let payment_id = seed_payment(&fx, fx.project_a).await;
    let fiat_invoice_id = seed_fiat_invoice(&fx).await;
    let created = create_unified(&fx, payment_id, &fiat_invoice_id).await;
    let unified_id = created["id"].as_str().expect("unified id").to_string();
    let link = format!("/api/checkout/unified/{unified_id}");
    assert_eq!(created["checkoutLink"], link);
    // The QR payload is the checkout link only — never a rail
    // payload and never a crypto address.
    assert_eq!(created["qrPayload"], link);

    // Public page: both options named, NO rail payload anywhere.
    let (status, page) = get_json(&http, format!("{}{link}", fx.base)).await;
    assert_eq!(status, StatusCode::OK, "page: {page}");
    let checkout = &page["checkout"];
    assert_eq!(checkout["status"], "open");
    assert_eq!(checkout["options"][0]["rail"], "crypto");
    assert_eq!(checkout["options"][1]["rail"], "fiat");
    let page_text = page.to_string();
    assert!(
        !page_text.contains("upi://pay"),
        "no fiat payload pre-choice: {page_text}"
    );
    assert!(
        !page_text.contains(DEPOSIT_ADDRESS),
        "no crypto address pre-choice: {page_text}"
    );

    // The single QR is served and encodes the link (its payload
    // is the link field above; the SVG is the link's encoding).
    let qr = http
        .get(format!(
            "{}/api/checkout/unified/{unified_id}/qr.svg",
            fx.base
        ))
        .send()
        .await
        .expect("qr");
    assert_eq!(qr.status(), StatusCode::OK);

    // Choosing fiat reveals ONLY the fiat rail payload.
    let (status, fiat_choice) = post_json(
        &http,
        format!("{}/api/checkout/unified/{unified_id}/choose", fx.base),
        None,
        json!({ "rail": "fiat" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "fiat choice: {fiat_choice}");
    let payload = fiat_choice["upiPayload"].as_str().expect("upi payload");
    assert!(
        payload.starts_with("upi://pay?pa=merchant-a%40okaxis"),
        "{payload}"
    );
    assert!(fiat_choice.get("depositAddress").is_none());

    // Choosing crypto reveals ONLY the crypto deposit address.
    let (status, crypto_choice) = post_json(
        &http,
        format!("{}/api/checkout/unified/{unified_id}/choose", fx.base),
        None,
        json!({ "rail": "crypto" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "crypto choice: {crypto_choice}");
    assert_eq!(crypto_choice["depositAddress"], DEPOSIT_ADDRESS);
    assert!(crypto_choice.get("upiPayload").is_none());

    // The fiat rail completes first (merchant confirms the fiat
    // invoice): the SAME unified checkout closes via fiat and
    // the one webhook fires.
    let rail_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let (status, confirmed) = post_json(
        &http,
        format!("{rail_path}/invoices/{fiat_invoice_id}/confirm"),
        Some(&fx.merchant_token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirm: {confirmed}");
    assert_eq!(confirmed["unifiedCheckout"]["outcome"], "closed");
    assert_eq!(confirmed["unifiedCheckout"]["closedVia"], "fiat");
    assert_eq!(checkout_complete_webhooks(&fx).await, 1);

    // The crypto rail completes second (the reconciler's close
    // path): recorded as a duplicate — no second close, no
    // second webhook.
    let outcome = fx
        .db
        .close_unified_checkout_for_payment(payment_id, "watcher")
        .await
        .expect("crypto close attempt");
    assert!(
        matches!(outcome, crate::db::UnifiedCloseOutcome::Duplicate { .. }),
        "second completion must be a duplicate: {outcome:?}"
    );
    let unified_uuid = Uuid::parse_str(&unified_id).expect("unified uuid");
    assert_eq!(
        fx.db
            .count_unified_duplicates(unified_uuid)
            .await
            .expect("dup count"),
        1
    );
    assert_eq!(checkout_complete_webhooks(&fx).await, 1);

    let (_, page) = get_json(&http, format!("{}{link}", fx.base)).await;
    assert_eq!(page["checkout"]["status"], "closed");
    assert_eq!(page["checkout"]["closedVia"], "fiat");
    fx.cleanup();
}

#[tokio::test]
async fn unified_checkout_crypto_first_close_makes_fiat_completion_a_duplicate() {
    let fx = merchant_fixture().await;
    let http = client();
    let payment_id = seed_payment(&fx, fx.project_a).await;
    let fiat_invoice_id = seed_fiat_invoice(&fx).await;
    let created = create_unified(&fx, payment_id, &fiat_invoice_id).await;
    let unified_id = created["id"].as_str().expect("unified id").to_string();

    // Crypto completes first.
    let outcome = fx
        .db
        .close_unified_checkout_for_payment(payment_id, "watcher")
        .await
        .expect("crypto close");
    assert!(
        matches!(outcome, crate::db::UnifiedCloseOutcome::Closed(_)),
        "first completion closes: {outcome:?}"
    );
    assert_eq!(checkout_complete_webhooks(&fx).await, 1);

    // The fiat invoice still confirms on its own rail (the
    // merchant did receive the money), but the unified close
    // reports a duplicate and fires no second webhook.
    let rail_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let (status, confirmed) = post_json(
        &http,
        format!("{rail_path}/invoices/{fiat_invoice_id}/confirm"),
        Some(&fx.merchant_token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirm: {confirmed}");
    assert_eq!(confirmed["unifiedCheckout"]["outcome"], "duplicate");
    assert_eq!(confirmed["unifiedCheckout"]["closedVia"], "crypto");
    assert_eq!(checkout_complete_webhooks(&fx).await, 1);

    // A closed checkout reveals no further rail payloads.
    let (status, _) = post_json(
        &http,
        format!("{}/api/checkout/unified/{unified_id}/choose", fx.base),
        None,
        json!({ "rail": "fiat" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    fx.cleanup();
}
