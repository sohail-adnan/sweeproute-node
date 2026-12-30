//! In-flight, regions-endpoint, and cloud-wire tests for C42
//! per-region fiat rail switch handlers (split from `tests.rs`).

use std::sync::Arc;

use reqwest::StatusCode;
use sweeproute_core::signedconfig::RailRegion;

use crate::signed_config::WireConfig;

use super::super::fiat_tests::{client, fixture, fixture_with_gate};
use super::{create_upi_invoice, register_upi_operator};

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
