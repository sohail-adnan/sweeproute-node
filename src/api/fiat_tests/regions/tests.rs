//! C42 per-region fiat rail switch handler tests (feature
//! `fiat`): with the signed-config gate disabled, the local
//! fallback (the fixture gate's override, standing in for the
//! `FIAT_REGION_*` central-config keys) refuses NEW
//! instruction creation with 403 naming the region, while
//! registration stays open and instructions already created
//! keep claiming, confirming and statement-matching — money
//! already moving always completes.

use reqwest::StatusCode;
use sweeproute_core::signedconfig::RailRegion;

use super::fiat_tests::{client, fixture, merchant_fixture};

#[path = "in_flight/tests.rs"]
mod in_flight;

pub(super) async fn register_upi_operator(fx: &super::fiat_tests::Fixture) -> String {
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/rail-accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "pilot@okhdfcbank",
            "payeeName": "Pilot Shop",
        }))
        .send()
        .await
        .expect("create rail account");
    assert_eq!(created.status(), StatusCode::CREATED);
    let account: serde_json::Value = created.json().await.expect("account json");
    let account_id = account["id"].as_str().expect("account id").to_string();
    let attested = http
        .post(format!(
            "{}/api/fiat/rail-accounts/{account_id}/attest",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("attest");
    assert_eq!(attested.status(), StatusCode::OK);
    account_id
}

pub(super) async fn create_upi_invoice(
    fx: &super::fiat_tests::Fixture,
    account_id: &str,
    external_ref: &str,
) -> reqwest::Response {
    client()
        .post(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": external_ref,
            "amountFiatMinor": 10050,
            "amountUsdMicros": 120000,
        }))
        .send()
        .await
        .expect("create invoice")
}

#[tokio::test]
async fn region_switch_refuses_upi_creation_when_local_off() {
    let fx = fixture("root").await;
    fx.region_gate
        .set_local_fallback(RailRegion::Upi, Some(false));
    // Registration is not creation: it stays open while off.
    let account_id = register_upi_operator(&fx).await;
    let refused = create_upi_invoice(&fx, &account_id, "order-off").await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    let error = refused["error"].as_str().expect("error text");
    assert!(error.contains("upi"), "refusal names the region: {error}");
    assert!(
        error.contains("switched off"),
        "refusal says switched off: {error}"
    );
    // With the local key absent again, creation succeeds as
    // it did before the switch existed.
    fx.region_gate.set_local_fallback(RailRegion::Upi, None);
    let created = create_upi_invoice(&fx, &account_id, "order-on").await;
    assert_eq!(created.status(), StatusCode::CREATED);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_merchant_upi_creation_when_local_off() {
    let fx = merchant_fixture().await;
    let http = client();
    let project_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let created = http
        .post(format!("{project_path}/rail-accounts"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "merchant-a@okaxis",
            "payeeName": "Merchant A Store",
        }))
        .send()
        .await
        .expect("merchant create rail account");
    assert_eq!(created.status(), StatusCode::CREATED);
    let account: serde_json::Value = created.json().await.expect("account json");
    let account_id = account["id"].as_str().expect("account id").to_string();
    let attested = http
        .post(format!("{project_path}/rail-accounts/{account_id}/attest"))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant attest");
    assert_eq!(attested.status(), StatusCode::OK);

    fx.region_gate
        .set_local_fallback(RailRegion::Upi, Some(false));
    let refused = http
        .post(format!("{project_path}/invoices"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": "m-order-off",
            "amountFiatMinor": 25000,
            "amountUsdMicros": 300000,
        }))
        .send()
        .await
        .expect("merchant invoice while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    assert!(
        refused["error"]
            .as_str()
            .expect("error text")
            .contains("upi"),
        "refusal names the region: {refused}"
    );
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_spei_creation_when_local_off() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/spei/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "clabe": "002010077777777771",
            "beneficiaryName": "Tienda SA",
        }))
        .send()
        .await
        .expect("create registration");
    assert_eq!(created.status(), StatusCode::CREATED);

    fx.region_gate
        .set_local_fallback(RailRegion::Spei, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/spei/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-mx-off",
            "amountText": "1250.50",
        }))
        .send()
        .await
        .expect("instruction while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    assert!(
        refused["error"]
            .as_str()
            .expect("error text")
            .contains("spei"),
        "refusal names the region: {refused}"
    );

    fx.region_gate.set_local_fallback(RailRegion::Spei, None);
    let created = http
        .post(format!("{}/api/fiat/spei/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-mx-on",
            "amountText": "1250.50",
        }))
        .send()
        .await
        .expect("instruction while on");
    assert_eq!(created.status(), StatusCode::OK);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_gulf_creation_when_local_off() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/gulf/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "aani",
            "addressForm": "tag",
            "addressValue": "shop.tag.001",
            "beneficiaryName": "Shop Dubai",
        }))
        .send()
        .await
        .expect("create registration");
    assert_eq!(created.status(), StatusCode::CREATED);
    let terms = http
        .post(format!("{}/api/fiat/gulf/accounts/bank-terms", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "rail": "aani" }))
        .send()
        .await
        .expect("record bank terms");
    assert_eq!(terms.status(), StatusCode::OK);

    fx.region_gate
        .set_local_fallback(RailRegion::Gulf, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/gulf/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "aani",
            "invoiceId": "inv-g-off",
            "amountText": "120.00",
        }))
        .send()
        .await
        .expect("instruction while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    assert!(
        refused["error"]
            .as_str()
            .expect("error text")
            .contains("gulf"),
        "refusal names the region: {refused}"
    );

    fx.region_gate.set_local_fallback(RailRegion::Gulf, None);
    let created = http
        .post(format!("{}/api/fiat/gulf/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "aani",
            "invoiceId": "inv-g-on",
            "amountText": "120.00",
        }))
        .send()
        .await
        .expect("instruction while on");
    assert_eq!(created.status(), StatusCode::OK);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_emvco_creation_per_scheme_when_local_off() {
    let fx = fixture("root").await;
    let http = client();
    for (rail, account_id) in [("promptpay", "0066812345678"), ("vietqr", "1234567890")] {
        let created = http
            .post(format!("{}/api/fiat/emvco/accounts", fx.base))
            .bearer_auth(&fx.token)
            .json(&serde_json::json!({ "rail": rail, "accountId": account_id }))
            .send()
            .await
            .expect("register emvco account");
        assert_eq!(created.status(), StatusCode::CREATED, "rail {rail}");
    }
    let qr_body = |rail: &str, invoice: &str| {
        serde_json::json!({
            "rail": rail,
            "invoiceId": invoice,
            "merchantName": "SweepRoute Op",
            "merchantCity": "Bangkok",
            "amountMinor": 10000,
            "bankBin": "970436",
        })
    };

    // Only PromptPay is switched off: its creation is refused
    // naming the promptpay region, while VietQR — a different
    // region on the same EMVCo surface — still creates.
    fx.region_gate
        .set_local_fallback(RailRegion::PromptPay, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/emvco/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&qr_body("promptpay", "INVPPOFF"))
        .send()
        .await
        .expect("promptpay qr while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    assert!(
        refused["error"]
            .as_str()
            .expect("error text")
            .contains("promptpay"),
        "refusal names the region: {refused}"
    );
    let created = http
        .post(format!("{}/api/fiat/emvco/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&qr_body("vietqr", "INVVQON"))
        .send()
        .await
        .expect("vietqr qr while promptpay off");
    assert_eq!(created.status(), StatusCode::OK);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_sepa_creation_when_local_off() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/sepa/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "DE89370400440532013000",
            "holderName": "SweepRoute Operator",
            "bic": "COBADEHDXXX",
        }))
        .send()
        .await
        .expect("register sepa account");
    assert_eq!(created.status(), StatusCode::CREATED);
    let upi_account_id = register_upi_operator(&fx).await;

    fx.region_gate
        .set_local_fallback(RailRegion::Sepa, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/sepa/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "DE89370400440532013000",
            "amountMinor": 15542,
            "invoiceId": "INVSEPAOFF",
        }))
        .send()
        .await
        .expect("sepa qr while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    let error = refused["error"].as_str().expect("error text");
    assert!(error.contains("sepa"), "refusal names the region: {error}");
    assert!(
        error.contains("switched off"),
        "refusal says switched off: {error}"
    );

    // Another region left on still creates on the same surface.
    let upi_created = create_upi_invoice(&fx, &upi_account_id, "order-sepa-off").await;
    assert_eq!(upi_created.status(), StatusCode::CREATED);

    fx.region_gate.set_local_fallback(RailRegion::Sepa, None);
    let created = http
        .post(format!("{}/api/fiat/sepa/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "DE89370400440532013000",
            "amountMinor": 15542,
            "invoiceId": "INVSEPAON",
        }))
        .send()
        .await
        .expect("sepa qr while on");
    assert_eq!(created.status(), StatusCode::OK);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_khqr_creation_when_local_off() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/khqr/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "accountId": "shop@devb",
            "kind": "corporate",
            "merchantId": "123456",
            "acquiringBank": "Dev Bank",
            "currency": "KHR",
        }))
        .send()
        .await
        .expect("create khqr registration");
    assert_eq!(created.status(), StatusCode::CREATED);
    let upi_account_id = register_upi_operator(&fx).await;

    fx.region_gate
        .set_local_fallback(RailRegion::Khqr, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/khqr/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-kh-off",
            "merchantName": "Shop",
            "merchantCity": "Phnom Penh",
            "amountMinor": 1000,
        }))
        .send()
        .await
        .expect("khqr qr while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    let error = refused["error"].as_str().expect("error text");
    assert!(error.contains("khqr"), "refusal names the region: {error}");
    assert!(
        error.contains("switched off"),
        "refusal says switched off: {error}"
    );

    // Another region left on still creates on the same surface.
    let upi_created = create_upi_invoice(&fx, &upi_account_id, "order-khqr-off").await;
    assert_eq!(upi_created.status(), StatusCode::CREATED);

    fx.region_gate.set_local_fallback(RailRegion::Khqr, None);
    let created = http
        .post(format!("{}/api/fiat/khqr/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-kh-on",
            "merchantName": "Shop",
            "merchantCity": "Phnom Penh",
            "amountMinor": 1000,
        }))
        .send()
        .await
        .expect("khqr qr while on");
    assert_eq!(created.status(), StatusCode::OK);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_europe_creation_when_local_off() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/europe/spayd/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "CZ9106000000000000000123",
            "recipientName": "Shop Praha",
            "currency": "CZK",
        }))
        .send()
        .await
        .expect("create spayd registration");
    assert_eq!(created.status(), StatusCode::CREATED);
    let upi_account_id = register_upi_operator(&fx).await;

    fx.region_gate
        .set_local_fallback(RailRegion::Europe, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/europe/spayd/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-eu-off",
            "amountText": "450.00",
            "reference": "1234567890",
        }))
        .send()
        .await
        .expect("europe spayd qr while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    let error = refused["error"].as_str().expect("error text");
    assert!(
        error.contains("europe"),
        "refusal names the region: {error}"
    );
    assert!(
        error.contains("switched off"),
        "refusal says switched off: {error}"
    );

    // Another region left on still creates on the same surface.
    let upi_created = create_upi_invoice(&fx, &upi_account_id, "order-europe-off").await;
    assert_eq!(upi_created.status(), StatusCode::CREATED);

    fx.region_gate.set_local_fallback(RailRegion::Europe, None);
    let created = http
        .post(format!("{}/api/fiat/europe/spayd/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-eu-on",
            "amountText": "450.00",
            "reference": "1234567890",
        }))
        .send()
        .await
        .expect("europe spayd qr while on");
    assert_eq!(created.status(), StatusCode::OK);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_refuses_egypt_creation_when_local_off() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/egypt/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "addressForm": "ipa",
            "addressValue": "Ahmed.Shop@instapay",
            "beneficiaryName": "Shop Cairo",
        }))
        .send()
        .await
        .expect("create egypt registration");
    assert_eq!(created.status(), StatusCode::CREATED);
    let upi_account_id = register_upi_operator(&fx).await;

    fx.region_gate
        .set_local_fallback(RailRegion::Egypt, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/egypt/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-eg-off",
            "amountText": "250.00",
        }))
        .send()
        .await
        .expect("egypt instruction while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await.expect("refusal json");
    let error = refused["error"].as_str().expect("error text");
    assert!(error.contains("egypt"), "refusal names the region: {error}");
    assert!(
        error.contains("switched off"),
        "refusal says switched off: {error}"
    );

    // Another region left on still creates on the same surface.
    let upi_created = create_upi_invoice(&fx, &upi_account_id, "order-egypt-off").await;
    assert_eq!(upi_created.status(), StatusCode::CREATED);

    fx.region_gate.set_local_fallback(RailRegion::Egypt, None);
    let created = http
        .post(format!("{}/api/fiat/egypt/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-eg-on",
            "amountText": "250.00",
        }))
        .send()
        .await
        .expect("egypt instruction while on");
    assert_eq!(created.status(), StatusCode::OK);
    fx.cleanup();
}
