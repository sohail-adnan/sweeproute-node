//! Egypt IPN handler tests (feature `fiat`): register ->
//! instruction -> claim -> confirm over HTTP, pinning the
//! exact fee label (never "free"), the IPA safe rule, the
//! limit note and the no-QR rule.

use reqwest::StatusCode;

use super::fiat_tests::{client, fixture};

#[tokio::test]
async fn egypt_full_flow_with_honest_confirmation_states() {
    let fx = fixture("root").await;
    let http = client();

    let info = http
        .get(format!("{}/api/fiat/egypt/info", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("egypt info");
    assert_eq!(info.status(), StatusCode::OK);
    let info: serde_json::Value = info.json().await.expect("info json");
    assert_eq!(info["automaticConfirmation"], false);
    assert_eq!(
        info["rails"][0]["feeReality"],
        "The sender pays 0.1% of the amount (minimum EGP 0.50, maximum EGP 20). The receiver pays nothing."
    );

    // An IPA that does not end in @instapay is refused; a
    // mixed-case IPA is stored exactly as entered.
    let refused = http
        .post(format!("{}/api/fiat/egypt/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "addressForm": "ipa",
            "addressValue": "shop@other",
            "beneficiaryName": "Shop Cairo",
        }))
        .send()
        .await
        .expect("refused registration");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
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
        .expect("create registration");
    assert_eq!(created.status(), StatusCode::CREATED);
    let account: serde_json::Value = created.json().await.expect("account json");
    assert_eq!(account["verification"], "unverified");
    assert_eq!(account["address"], "Ahmed.Shop@instapay");
    assert_eq!(account["currency"], "EGP");

    let instruction = http
        .post(format!("{}/api/fiat/egypt/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-eg-1",
            "amountText": "250.00",
        }))
        .send()
        .await
        .expect("instruction");
    assert_eq!(instruction.status(), StatusCode::OK);
    let instruction: serde_json::Value = instruction.json().await.expect("instruction json");
    assert_eq!(instruction["state"], "awaiting");
    let fields = &instruction["instruction"];
    assert_eq!(fields["ipa"], "Ahmed.Shop@instapay");
    assert_eq!(fields["beneficiaryName"], "Shop Cairo");
    assert_eq!(fields["amountText"], "250.00");
    assert_eq!(fields["currency"], "EGP");
    assert_eq!(fields["reference"], "inv-eg-1");
    assert!(
        instruction["limitNote"]
            .as_str()
            .expect("limit note")
            .contains("EGP 70,000"),
        "limit note"
    );
    assert!(
        instruction["addressNote"]
            .as_str()
            .expect("ipa note")
            .contains("cannot be typed"),
        "ipa note"
    );
    // No QR is offered on this rail, ever.
    assert!(instruction.get("qrSvg").is_none());

    let claimed = http
        .post(format!(
            "{}/api/fiat/egypt/payments/inv-eg-1/claim",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "payerReference": "ipn-ref-9" }))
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
            "{}/api/fiat/egypt/payments/inv-eg-1/confirm",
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
