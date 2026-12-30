//! SPEI handler tests (feature `fiat`): register ->
//! instruction -> claim -> confirm over HTTP, pinning the
//! researched instruction fields (CLABE, beneficiary name,
//! 7-digit numeric reference, 40-character concept), the
//! free fee label, the tracking-key note, and the CoDi park.

use reqwest::StatusCode;

use super::fiat_tests::{client, fixture};

#[tokio::test]
async fn spei_full_flow_with_honest_confirmation_states() {
    let fx = fixture("root").await;
    let http = client();

    let info = http
        .get(format!("{}/api/fiat/spei/info", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("spei info");
    assert_eq!(info.status(), StatusCode::OK);
    let info: serde_json::Value = info.json().await.expect("info json");
    assert_eq!(info["automaticConfirmation"], false);
    let fee = info["rails"][0]["feeReality"].as_str().expect("fee label");
    assert!(fee.contains("SPEI: free"), "fee label: {fee}");
    assert_eq!(info["parked"][0]["rail"], "codi");
    assert!(
        info["parked"][0]["reason"]
            .as_str()
            .expect("parked reason")
            .contains("confidential"),
        "parked reason"
    );

    // A CLABE with a bad check digit is refused.
    let refused = http
        .post(format!("{}/api/fiat/spei/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "clabe": "002010077777777772",
            "beneficiaryName": "Tienda SA",
        }))
        .send()
        .await
        .expect("refused registration");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);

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
    let account: serde_json::Value = created.json().await.expect("account json");
    assert_eq!(account["verification"], "unverified");
    assert_eq!(account["currency"], "MXN");

    // The instruction: details plus the unique reference.
    let instruction = http
        .post(format!("{}/api/fiat/spei/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-mx-1",
            "amountText": "1250.50",
        }))
        .send()
        .await
        .expect("instruction");
    assert_eq!(instruction.status(), StatusCode::OK);
    let instruction: serde_json::Value = instruction.json().await.expect("instruction json");
    assert_eq!(instruction["state"], "awaiting");
    let fields = &instruction["instruction"];
    assert_eq!(fields["clabe"], "002010077777777771");
    assert_eq!(fields["beneficiaryName"], "Tienda SA");
    assert_eq!(fields["amountText"], "1250.50");
    assert_eq!(fields["currency"], "MXN");
    let reference = fields["numericReference"].as_str().expect("reference");
    assert_eq!(reference.len(), 7);
    assert!(reference.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(fields["concept"], "Invoice inv-mx-1");
    assert!(
        instruction["trackingKeyNote"]
            .as_str()
            .expect("tracking note")
            .contains("created by your bank"),
        "tracking note"
    );
    assert!(
        instruction["nameCheckNote"]
            .as_str()
            .expect("name note")
            .contains("beneficiary name"),
        "name note"
    );
    // No QR is offered on this rail, ever.
    assert!(instruction.get("qrSvg").is_none());

    let claimed = http
        .post(format!("{}/api/fiat/spei/payments/inv-mx-1/claim", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "payerReference": "rastreo-123" }))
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

    let confirmed = http
        .post(format!(
            "{}/api/fiat/spei/payments/inv-mx-1/confirm",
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

    fx.cleanup();
}
