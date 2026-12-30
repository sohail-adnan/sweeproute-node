//! Europe pack handler tests (feature `fiat`): register ->
//! QR -> claim -> confirm over HTTP for the SPAYD rail, QR
//! builds for the other three rails, and the honest labels
//! (free at scheme level, bank tariff note, Hungary parked).

use reqwest::StatusCode;

use super::fiat_tests::{client, fixture};

#[tokio::test]
async fn europe_full_flow_with_honest_confirmation_states() {
    let fx = fixture("root").await;
    let http = client();

    // Info: four rails with honest labels, nothing
    // auto-confirms, Hungary is parked with its reason.
    let info = http
        .get(format!("{}/api/fiat/europe/info", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("europe info");
    assert_eq!(info.status(), StatusCode::OK);
    let info: serde_json::Value = info.json().await.expect("info json");
    assert_eq!(info["automaticConfirmation"], false);
    let rails = info["rails"].as_array().expect("rails array");
    assert_eq!(rails.len(), 4);
    for rail in rails {
        let fee = rail["feeReality"].as_str().expect("fee label");
        assert!(fee.contains("free at scheme level"), "fee label: {fee}");
        assert!(fee.contains("bank tariff"), "fee label: {fee}");
    }
    let parked = &info["parked"][0];
    assert_eq!(parked["country"], "Hungary");
    assert!(
        parked["reason"]
            .as_str()
            .expect("parked reason")
            .contains("retired"),
        "parked: {parked}"
    );

    // PAY by square registration without the beneficiary name
    // (mandatory in specification 1.2.0) is refused.
    let refused = http
        .post(format!("{}/api/fiat/europe/paybysquare/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({ "iban": "SK7700000000000000000000" }))
        .send()
        .await
        .expect("refused registration");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);

    // SPAYD: register, build, claim, confirm.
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
    let account: serde_json::Value = created.json().await.expect("account json");
    assert_eq!(account["verification"], "unverified");
    assert_eq!(account["rail"], "spayd");

    let qr = http
        .post(format!("{}/api/fiat/europe/spayd/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-cz-1",
            "amountText": "450.00",
            "reference": "1234567890",
        }))
        .send()
        .await
        .expect("spayd qr");
    assert_eq!(qr.status(), StatusCode::OK);
    let qr: serde_json::Value = qr.json().await.expect("qr json");
    assert_eq!(qr["state"], "awaiting");
    let payload = qr["payload"].as_str().expect("payload").to_string();
    assert!(
        payload.starts_with("SPD*1.0*ACC:CZ9106000000000000000123*AM:450.00*CC:CZK*CRC32:"),
        "payload: {payload}"
    );
    assert!(payload.ends_with("*X-VS:1234567890"), "payload: {payload}");
    assert!(qr["qrSvg"].as_str().expect("svg").contains("<svg"));

    let claimed = http
        .post(format!(
            "{}/api/fiat/europe/spayd/payments/inv-cz-1/claim",
            fx.base
        ))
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

    let confirmed = http
        .post(format!(
            "{}/api/fiat/europe/spayd/payments/inv-cz-1/confirm",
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

    // The other three rails build their payloads.
    let pbs = http
        .post(format!("{}/api/fiat/europe/paybysquare/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "SK7700000000000000000000",
            "beneficiaryName": "Foo",
            "currency": "EUR",
        }))
        .send()
        .await
        .expect("create pbs registration");
    assert_eq!(pbs.status(), StatusCode::CREATED);
    let pbs_qr = http
        .post(format!("{}/api/fiat/europe/paybysquare/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-sk-1",
            "amountText": "1.00",
            "reference": "11",
        }))
        .send()
        .await
        .expect("pbs qr");
    assert_eq!(pbs_qr.status(), StatusCode::OK);
    let pbs_qr: serde_json::Value = pbs_qr.json().await.expect("pbs qr json");
    assert!(
        pbs_qr["payload"]
            .as_str()
            .expect("payload")
            .starts_with("000"),
        "pbs payload"
    );

    let upn = http
        .post(format!("{}/api/fiat/europe/upn/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "SI56192001234567892",
            "recipientName": "Prejemnik d.o.o.",
            "purposeCode": "COST",
        }))
        .send()
        .await
        .expect("create upn registration");
    assert_eq!(upn.status(), StatusCode::CREATED);
    let upn_qr = http
        .post(format!("{}/api/fiat/europe/upn/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-si-1",
            "amountText": "75.57",
            "reference": "SI121234567890120",
        }))
        .send()
        .await
        .expect("upn qr");
    assert_eq!(upn_qr.status(), StatusCode::OK);
    let upn_qr: serde_json::Value = upn_qr.json().await.expect("upn qr json");
    let upn_payload = upn_qr["payload"].as_str().expect("payload");
    assert!(
        upn_payload.starts_with("UPNQR\n"),
        "upn payload: {upn_payload}"
    );
    assert!(upn_payload.contains("00000007557"), "upn payload");
    assert!(upn_payload.contains("SI121234567890120"), "upn payload");

    let zbp = http
        .post(format!("{}/api/fiat/europe/zbp/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "recipientId": "5260250274",
            "accountNrb": "61109010140000071219812874",
            "recipientName": "Firma XYZ",
        }))
        .send()
        .await
        .expect("create zbp registration");
    assert_eq!(zbp.status(), StatusCode::CREATED);
    let zbp_qr = http
        .post(format!("{}/api/fiat/europe/zbp/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-pl-1",
            "amountText": "123.45",
            "reference": "FV 1/2026",
        }))
        .send()
        .await
        .expect("zbp qr");
    assert_eq!(zbp_qr.status(), StatusCode::OK);
    let zbp_qr: serde_json::Value = zbp_qr.json().await.expect("zbp qr json");
    assert_eq!(
        zbp_qr["payload"],
        "5260250274|PL|61109010140000071219812874|012345|Firma XYZ|FV 1/2026|||"
    );

    fx.cleanup();
}
