//! KHQR handler tests (feature `fiat`): the full register ->
//! QR -> claim -> confirm path over HTTP, pinning the honest
//! confirmation vocabulary (a payer reference is a claim,
//! only the operator confirms) and the SDK timestamp rule
//! (dynamic codes carry creation and expiry in tag 99).

use reqwest::StatusCode;

use super::fiat_tests::{client, fixture};

#[tokio::test]
async fn khqr_full_flow_with_honest_confirmation_states() {
    let fx = fixture("root").await;
    let http = client();

    // Info: the fee label is the researched one, and nothing
    // on this rail auto-confirms.
    let info = http
        .get(format!("{}/api/fiat/khqr/info", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("khqr info");
    assert_eq!(info.status(), StatusCode::OK);
    let info: serde_json::Value = info.json().await.expect("info json");
    assert_eq!(info["automaticConfirmation"], false);
    let fee = info["rails"][0]["feeReality"].as_str().expect("fee label");
    assert!(fee.contains("KHQR: free"), "fee label: {fee}");
    assert!(fee.contains("ABA Pay"), "fee label: {fee}");

    // A corporate registration without a merchant ID is
    // refused; with one it starts unverified.
    let refused = http
        .post(format!("{}/api/fiat/khqr/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "accountId": "shop@devb",
            "kind": "corporate",
            "currency": "KHR",
        }))
        .send()
        .await
        .expect("refused registration");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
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
        .expect("create registration");
    assert_eq!(created.status(), StatusCode::CREATED);
    let account: serde_json::Value = created.json().await.expect("account json");
    assert_eq!(account["verification"], "unverified");
    assert_eq!(account["kind"], "corporate");
    assert_eq!(account["currency"], "KHR");

    // Dynamic QR: tag 30 template, riel, whole-riel amount,
    // tag 99 with creation and expiry subtags.
    let qr = http
        .post(format!("{}/api/fiat/khqr/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-kh-1",
            "merchantName": "Shop",
            "merchantCity": "Phnom Penh",
            "amountMinor": 1000,
        }))
        .send()
        .await
        .expect("dynamic qr");
    assert_eq!(qr.status(), StatusCode::OK);
    let qr: serde_json::Value = qr.json().await.expect("qr json");
    assert_eq!(qr["state"], "awaiting");
    assert!(qr["expiresAtMs"].as_i64().is_some_and(|v| v > 0));
    let payload = qr["payload"].as_str().expect("payload").to_string();
    assert!(payload.starts_with("00020101021230"), "payload: {payload}");
    assert!(payload.contains("5303116"), "payload: {payload}");
    assert!(payload.contains("54041000"), "payload: {payload}");
    assert!(payload.contains("0013"), "creation subtag: {payload}");
    assert!(payload.contains("0113"), "expiry subtag: {payload}");
    assert!(
        qr["qrSvg"].as_str().expect("svg").contains("<svg"),
        "qr must be svg"
    );

    // Static QR: no amount, no expiry.
    let static_qr = http
        .post(format!("{}/api/fiat/khqr/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-kh-2",
            "merchantName": "Shop",
            "merchantCity": "Phnom Penh",
        }))
        .send()
        .await
        .expect("static qr");
    assert_eq!(static_qr.status(), StatusCode::OK);
    let static_qr: serde_json::Value = static_qr.json().await.expect("static qr json");
    assert!(static_qr["expiresAtMs"].is_null());
    let static_payload = static_qr["payload"].as_str().expect("payload");
    assert!(
        static_payload.starts_with("00020101021130"),
        "payload: {static_payload}"
    );

    // Claim: a payer reference is recorded as a claim, in
    // those words, and confirms nothing.
    let claimed = http
        .post(format!("{}/api/fiat/khqr/payments/inv-kh-1/claim", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "payerReference": "bank-ref-1" }))
        .send()
        .await
        .expect("claim");
    assert_eq!(claimed.status(), StatusCode::OK);
    let claimed: serde_json::Value = claimed.json().await.expect("claimed json");
    assert_eq!(claimed["state"], "claimed");
    assert_eq!(
        claimed["confirmationSource"],
        "payer-submitted reference (claim, not proof)"
    );

    // Only the operator's confirmation confirms.
    let confirmed = http
        .post(format!(
            "{}/api/fiat/khqr/payments/inv-kh-1/confirm",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("confirm");
    assert_eq!(confirmed.status(), StatusCode::OK);
    let confirmed: serde_json::Value = confirmed.json().await.expect("confirmed json");
    assert_eq!(confirmed["state"], "confirmed");
    assert_eq!(
        confirmed["confirmationSource"],
        "operator confirmation (operator's own bank app)"
    );

    // Terminal: no second confirmation.
    let again = http
        .post(format!(
            "{}/api/fiat/khqr/payments/inv-kh-1/confirm",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("confirm again");
    assert_eq!(again.status(), StatusCode::BAD_REQUEST);

    fx.cleanup();
}

#[tokio::test]
async fn khqr_qr_nonpositive_amount_rejected() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/khqr/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "accountId": "shop-neg@devb",
            "kind": "corporate",
            "merchantId": "123456",
            "acquiringBank": "Dev Bank",
            "currency": "KHR",
        }))
        .send()
        .await
        .expect("create khqr account");
    assert_eq!(created.status(), StatusCode::CREATED);

    for bad in [0_i64, -5_i64] {
        let resp = http
            .post(format!("{}/api/fiat/khqr/qr", fx.base))
            .bearer_auth(&fx.token)
            .json(&serde_json::json!({
                "invoiceId": format!("inv-kh-bad-{bad}"),
                "merchantName": "Shop",
                "merchantCity": "Phnom Penh",
                "amountMinor": bad,
            }))
            .send()
            .await
            .expect("khqr bad qr");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for khqr amountMinor={bad}"
        );
    }
    fx.cleanup();
}
