//! C42 per-region fiat rail switch handler tests (feature
//! `fiat`): with the signed-config gate disabled, the local
//! fallback (the fixture gate's override, standing in for the
//! `FIAT_REGION_*` central-config keys) refuses NEW
//! instruction creation with 403 naming the region, while
//! registration stays open and instructions already created
//! keep claiming, confirming and statement-matching — money
//! already moving always completes.

use std::sync::Arc;

use reqwest::StatusCode;
use sweeproute_core::signedconfig::RailRegion;

use crate::signed_config::WireConfig;

use super::fiat_tests::{client, fixture, fixture_with_gate, merchant_fixture};

async fn register_upi_operator(fx: &super::fiat_tests::Fixture) -> String {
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

async fn create_upi_invoice(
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

#[tokio::test]
async fn region_switch_in_flight_upi_completes_after_switch_off() {
    let fx = fixture("root").await;
    let http = client();
    let account_id = register_upi_operator(&fx).await;
    let created = create_upi_invoice(&fx, &account_id, "order-flight").await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let invoice: serde_json::Value = created.json().await.expect("invoice json");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();

    // Flip the region off mid-flight: the payer's claim and
    // the operator's confirmation still complete, and only
    // new creation is refused.
    fx.region_gate
        .set_local_fallback(RailRegion::Upi, Some(false));
    let reported = http
        .post(format!("{}/api/fiat/checkout/{invoice_id}/utr", fx.base))
        .json(&serde_json::json!({ "utr": "123456789012" }))
        .send()
        .await
        .expect("report utr while off");
    assert_eq!(reported.status(), StatusCode::OK);
    let confirmed = http
        .post(format!(
            "{}/api/fiat/invoices/{invoice_id}/confirm",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("confirm while off");
    assert_eq!(confirmed.status(), StatusCode::OK);
    let confirmed: serde_json::Value = confirmed.json().await.expect("confirmed json");
    assert_eq!(confirmed["status"], "operator_confirmed");
    let refused = create_upi_invoice(&fx, &account_id, "order-after-off").await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    fx.cleanup();
}

#[tokio::test]
async fn region_switch_in_flight_sepa_statement_match_completes_after_switch_off() {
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
    let qr = http
        .post(format!("{}/api/fiat/sepa/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "DE89370400440532013000",
            "amountMinor": 15542,
            "invoiceId": "INVSEPAFLIGHT",
        }))
        .send()
        .await
        .expect("sepa qr while on");
    assert_eq!(qr.status(), StatusCode::OK);
    let qr: serde_json::Value = qr.json().await.expect("qr json");
    let reference = qr["structuredReference"]
        .as_str()
        .expect("structured reference")
        .to_string();

    fx.region_gate
        .set_local_fallback(RailRegion::Sepa, Some(false));
    let refused = http
        .post(format!("{}/api/fiat/sepa/qr", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "iban": "DE89370400440532013000",
            "amountMinor": 100,
            "invoiceId": "INVSEPAAfter",
        }))
        .send()
        .await
        .expect("sepa qr while off");
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    // The statement match for the in-flight invoice still
    // confirms: matching is never gated.
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08">
  <BkToCstmrStmt>
    <GrpHdr><MsgId>STMT-1</MsgId><CreDtTm>2026-07-14T23:59:00</CreDtTm></GrpHdr>
    <Stmt>
      <Id>S1</Id>
      <Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>
      <Bal><Tp><CdOrPrtry><Cd>CLBD</Cd></CdOrPrtry></Tp><Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd><Dt><Dt>2026-07-14</Dt></Dt></Bal>
      <Ntry>
        <Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts>BOOK</Sts>
        <BookgDt><Dt>2026-07-14</Dt></BookgDt>
        <NtryDtls><TxDtls>
          <Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd>
          <RmtInf><Strd><CdtrRefInf><Ref>{reference}</Ref><Tp><CdOrPrtry><Cd>SCOR</Cd></CdOrPrtry><Issr>ISO</Issr></Tp></CdtrRefInf></Strd></RmtInf>
        </TxDtls></NtryDtls>
      </Ntry>
    </Stmt>
  </BkToCstmrStmt>
</Document>"#
    );
    let matched = http
        .post(format!("{}/api/fiat/sepa/statements/match", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "xml": xml,
            "kind": "camt053",
            "expectations": [{ "invoiceId": "INVSEPAFLIGHT", "amountMinor": 15542 }],
        }))
        .send()
        .await
        .expect("statement match while off");
    assert_eq!(matched.status(), StatusCode::OK);
    let matched: serde_json::Value = matched.json().await.expect("match json");
    assert_eq!(
        matched["confirmed"].as_array().map(Vec::len),
        Some(1),
        "in-flight match must confirm while off: {matched}"
    );
    assert_eq!(
        matched["confirmed"][0]["confirmationSource"],
        "bank statement match"
    );
    fx.cleanup();
}

#[tokio::test]
async fn regions_endpoint_reports_local_and_default_sources() {
    let fx = fixture("root").await;
    let http = client();
    let read = http
        .get(format!("{}/api/fiat/regions", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("regions read");
    assert_eq!(read.status(), StatusCode::OK);
    let read: serde_json::Value = read.json().await.expect("regions json");
    let regions = read["regions"].as_array().expect("regions array");
    assert_eq!(regions.len(), 13);
    for entry in regions {
        assert_eq!(entry["enabled"], true, "default on: {entry}");
        assert_eq!(entry["source"], "default", "default source: {entry}");
    }

    fx.region_gate
        .set_local_fallback(RailRegion::Upi, Some(false));
    fx.region_gate
        .set_local_fallback(RailRegion::Spei, Some(true));
    let read = http
        .get(format!("{}/api/fiat/regions", fx.base))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("regions read with locals");
    assert_eq!(read.status(), StatusCode::OK);
    let read: serde_json::Value = read.json().await.expect("regions json");
    let find = |name: &str| {
        read["regions"]
            .as_array()
            .expect("regions array")
            .iter()
            .find(|entry| entry["region"] == name)
            .expect("region entry")
            .clone()
    };
    assert_eq!(find("upi")["enabled"], false);
    assert_eq!(find("upi")["source"], "local");
    assert_eq!(find("spei")["enabled"], true);
    assert_eq!(find("spei")["source"], "local");
    assert_eq!(find("gulf")["enabled"], true);
    assert_eq!(find("gulf")["source"], "default");
    fx.cleanup();
}

const CLOUD_PUBLIC_KEY_HEX: &str =
    "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
const UPI_OFF_EPOCH9_WIRE_JSON: &str = r#"{"keyId":"platform-test","operatorId":"op-A","epoch":9,"issuedAt":1000,"expiresAt":10000,"graceSecs":1000,"revokedAt":0,"revocationMode":"grace","revocationGraceDays":0,"revocationReasonCode":0,"revocationEffectiveAt":0,"revocationRequestedBy":"","revocationSecondApprover":"","feePolicy":{"defaultTerms":{"flatMicros":1000000,"platformBps":100},"tiers":[],"operatorOverride":null,"merchantOverrides":[],"operatorMarkupBps":0,"operatorBpsCap":1500},"flags":0,"regionSwitches":[{"region":"upi","enabled":false}],"signatureHex":"76628f1dbf31b30ad1071e3025d30c18e84aebe329e85dc911f1f654ed6573a5f61f44be80acef3a663f15ab69696057af17bf38d8bc20417e32d2db16c5680c"}"#;
const UPI_ON_EPOCH10_WIRE_JSON: &str = r#"{"keyId":"platform-test","operatorId":"op-A","epoch":10,"issuedAt":1000,"expiresAt":10000,"graceSecs":1000,"revokedAt":0,"revocationMode":"grace","revocationGraceDays":0,"revocationReasonCode":0,"revocationEffectiveAt":0,"revocationRequestedBy":"","revocationSecondApprover":"","feePolicy":{"defaultTerms":{"flatMicros":1000000,"platformBps":100},"tiers":[],"operatorOverride":null,"merchantOverrides":[],"operatorMarkupBps":0,"operatorBpsCap":1500},"flags":0,"regionSwitches":[{"region":"upi","enabled":true}],"signatureHex":"127cfe43d6818348e8e914fac07b86ed96c509400326d842f7a2bee9911f8370837fcbd818dc79f013fc2b0a946157104826a70043074a1a57dbfb041e055a01"}"#;

#[tokio::test]
async fn cloud_wire_switches_upi_off_and_back_on_over_http(
) -> Result<(), Box<dyn std::error::Error>> {
    let public_key: [u8; 32] = hex::decode(CLOUD_PUBLIC_KEY_HEX)?
        .try_into()
        .map_err(|_| "fixture public key length")?;
    let cache_path = std::env::temp_dir().join(format!(
        "sweeproute-c42-http-{}.json",
        uuid::Uuid::new_v4().simple()
    ));
    let gate = Arc::new(crate::signed_config::SignedConfigGate::enabled(
        "op-A",
        "platform-test".to_string(),
        public_key,
        cache_path.clone(),
    ));
    let fx = fixture_with_gate("root", gate).await;
    let http = client();

    let account_id = register_upi_operator(&fx).await;
    let spei_account = http
        .post(format!("{}/api/fiat/spei/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "clabe": "002010077777777771",
            "beneficiaryName": "Tienda SA",
        }))
        .send()
        .await?;
    assert_eq!(spei_account.status(), StatusCode::CREATED);

    // Epoch 9 switches UPI off; SPEI is undecided in the signed payload.
    let epoch9: WireConfig = serde_json::from_str(UPI_OFF_EPOCH9_WIRE_JSON)?;
    fx.region_gate.apply_wire(&epoch9, 1_000)?;

    let refused = create_upi_invoice(&fx, &account_id, "order-cloud-off").await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let refused: serde_json::Value = refused.json().await?;
    let error = refused["error"].as_str().ok_or("error text")?;
    assert!(error.contains("upi"), "refusal names the region: {error}");
    assert!(
        error.contains("source: cloud"),
        "refusal names cloud source: {error}"
    );

    let spei_ok = http
        .post(format!("{}/api/fiat/spei/instructions", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "invoiceId": "inv-mx-undecided",
            "amountText": "1250.50",
        }))
        .send()
        .await?;
    assert_eq!(spei_ok.status(), StatusCode::OK);

    // Epoch 10 switches UPI back on.
    let epoch10: WireConfig = serde_json::from_str(UPI_ON_EPOCH10_WIRE_JSON)?;
    fx.region_gate.apply_wire(&epoch10, 1_100)?;
    let created = create_upi_invoice(&fx, &account_id, "order-cloud-on").await;
    assert_eq!(created.status(), StatusCode::CREATED);

    let _ = std::fs::remove_file(&cache_path);
    fx.cleanup();
    Ok(())
}
