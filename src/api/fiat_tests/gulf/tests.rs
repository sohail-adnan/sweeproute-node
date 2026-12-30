//! Gulf alias pack handler tests (feature `fiat`):
//! register -> bank-terms gate -> instruction -> claim
//! -> confirm over HTTP, pinning the gate (no
//! instruction before the bank merchant terms are on
//! file), the exact fee labels (Aani UNPRICED, never
//! "free"), the per-rail address forms and the no-QR
//! rule.

use reqwest::StatusCode;

use super::fiat_tests::{client, fixture};

#[tokio::test]
async fn gulf_full_flow_with_bank_terms_gate_and_honest_states() {
    let fx = fixture("root").await;
    let http = client();

    let info = http
        .get(format!("{}/api/fiat/gulf/info", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("gulf info");
    assert_eq!(info.status(), StatusCode::OK);
    let info: serde_json::Value = info.json().await.expect("info json");
    assert_eq!(info["automaticConfirmation"], false);
    let rails = info["rails"].as_array().expect("rails array");
    assert_eq!(rails.len(), 4);
    assert_eq!(rails[0]["rail"], "aani");
    assert_eq!(
        rails[0]["feeReality"],
        "Aani the platform is fee-free. Your price is set by your bank or payment service provider. There is no published Aani tariff."
    );
    // Aani is UNPRICED, shown as UNPRICED — never as free.
    assert_eq!(rails[0]["priceStatus"], "unpriced");
    assert_eq!(rails[2]["rail"], "wamd");
    assert_eq!(rails[2]["priceStatus"], "free");

    // Register an Aani account by merchant tag. It
    // starts unverified with the bank terms NOT on file.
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
    let account: serde_json::Value = created.json().await.expect("account json");
    assert_eq!(account["verification"], "unverified");
    assert_eq!(account["bankTermsOnFile"], false);
    assert_eq!(account["currency"], "AED");

    // The gate: no instruction while the bank merchant
    // terms are not on file.
    let gated = http
        .post(format!("{}/api/fiat/gulf/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "aani",
            "invoiceId": "inv-g-1",
            "amountText": "120.00",
        }))
        .send()
        .await
        .expect("gated instruction");
    assert_eq!(gated.status(), StatusCode::FORBIDDEN);

    // Record the terms on file; the account switches on.
    let terms = http
        .post(format!("{}/api/fiat/gulf/accounts/bank-terms", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "rail": "aani" }))
        .send()
        .await
        .expect("record bank terms");
    assert_eq!(terms.status(), StatusCode::OK);
    let terms: serde_json::Value = terms.json().await.expect("terms json");
    assert_eq!(terms["bankTermsOnFile"], true);

    let instruction = http
        .post(format!("{}/api/fiat/gulf/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "aani",
            "invoiceId": "inv-g-1",
            "amountText": "120.00",
        }))
        .send()
        .await
        .expect("instruction");
    assert_eq!(instruction.status(), StatusCode::OK);
    let instruction: serde_json::Value = instruction.json().await.expect("instruction json");
    assert_eq!(instruction["state"], "awaiting");
    assert_eq!(instruction["priceStatus"], "unpriced");
    let fields = &instruction["instruction"];
    assert_eq!(fields["merchantTag"], "shop.tag.001");
    assert_eq!(fields["beneficiaryName"], "Shop Dubai");
    assert_eq!(fields["amountText"], "120.00");
    assert_eq!(fields["currency"], "AED");
    assert_eq!(fields["reference"], "inv-g-1");
    assert!(
        instruction["limitNote"]
            .as_str()
            .expect("limit note")
            .contains("AED 50,000"),
        "limit note"
    );
    assert!(
        instruction["nameCheckNote"]
            .as_str()
            .expect("name check note")
            .contains("check the beneficiary name"),
        "name check note"
    );
    // No QR is offered on any Gulf rail, ever.
    assert!(instruction.get("qrSvg").is_none());

    let claimed = http
        .post(format!("{}/api/fiat/gulf/payments/inv-g-1/claim", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "payerReference": "aani-ref-9" }))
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
            "{}/api/fiat/gulf/payments/inv-g-1/confirm",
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

#[tokio::test]
async fn gulf_wamd_is_mobile_only_and_kwd_has_three_decimals() {
    let fx = fixture("root").await;
    let http = client();

    // WAMD refuses an IBAN form: a Kuwaiti IBAN transfer
    // is an ordinary bank transfer, not WAMD.
    let refused = http
        .post(format!("{}/api/fiat/gulf/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "wamd",
            "addressForm": "iban",
            "addressValue": "KW81CBKU0000000000001234560101",
            "beneficiaryName": "Shop Kuwait",
        }))
        .send()
        .await
        .expect("refused registration");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);

    let created = http
        .post(format!("{}/api/fiat/gulf/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "wamd",
            "addressForm": "mobile",
            "addressValue": "+96599112233",
            "beneficiaryName": "Shop Kuwait",
        }))
        .send()
        .await
        .expect("create registration");
    assert_eq!(created.status(), StatusCode::CREATED);

    let terms = http
        .post(format!("{}/api/fiat/gulf/accounts/bank-terms", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "rail": "wamd" }))
        .send()
        .await
        .expect("record bank terms");
    assert_eq!(terms.status(), StatusCode::OK);

    // A three-fraction-digit KWD amount is valid on
    // this rail (fils), and the purpose rides along.
    let instruction = http
        .post(format!("{}/api/fiat/gulf/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "wamd",
            "invoiceId": "inv-g-2",
            "amountText": "10.500",
            "purpose": "Invoice inv-g-2",
        }))
        .send()
        .await
        .expect("instruction");
    assert_eq!(instruction.status(), StatusCode::OK);
    let instruction: serde_json::Value = instruction.json().await.expect("instruction json");
    let fields = &instruction["instruction"];
    assert_eq!(fields["mobileNumber"], "+96599112233");
    assert_eq!(fields["amountText"], "10.500");
    assert_eq!(fields["currency"], "KWD");
    assert_eq!(fields["purpose"], "Invoice inv-g-2");
    // WAMD's researched flow has no name check.
    assert!(instruction["nameCheckNote"].is_null());
    assert!(instruction.get("qrSvg").is_none());

    fx.cleanup();
}
