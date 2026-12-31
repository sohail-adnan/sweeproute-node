//! Fiat API non-positive amount tests (audit NA-1, tests 8, 11, 12).

use reqwest::StatusCode;
use serde_json::json;

use super::fiat_tests::{client, fixture};

#[tokio::test]
async fn upi_invoice_create_nonpositive_amounts_rejected() {
    let fx = fixture("root").await;
    let http = client();

    for (fiat_minor, usd_micros) in [(0_i64, 1_000_000_i64), (-1, 1_000_000), (10_000, 0)] {
        let resp = http
            .post(format!("{}/api/fiat/invoices", fx.base))
            .bearer_auth(&fx.token)
            .json(&json!({
                "railAccountId": uuid::Uuid::new_v4(),
                "externalRef": "upi-neg-test",
                "amountFiatMinor": fiat_minor,
                "amountUsdMicros": usd_micros,
            }))
            .send()
            .await
            .expect("upi invoice request");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for amountFiatMinor={fiat_minor}, amountUsdMicros={usd_micros}"
        );
    }
    fx.cleanup();
}

#[tokio::test]
async fn emvco_qr_nonpositive_amount_rejected() {
    let fx = fixture("root").await;
    let http = client();

    let reg = http
        .post(format!("{}/api/fiat/emvco/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&json!({
            "rail": "promptpay",
            "accountId": "0066812345678",
        }))
        .send()
        .await
        .expect("register emvco account");
    assert_eq!(reg.status(), StatusCode::CREATED);

    for bad in [0_i64, -5_i64] {
        let resp = http
            .post(format!("{}/api/fiat/emvco/qr", fx.base))
            .bearer_auth(&fx.token)
            .json(&json!({
                "rail": "promptpay",
                "invoiceId": format!("inv-emvco-{bad}"),
                "merchantName": "Shop",
                "merchantCity": "Bangkok",
                "amountMinor": bad,
            }))
            .send()
            .await
            .expect("emvco qr request");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for emvco amountMinor={bad}"
        );
    }
    fx.cleanup();
}

#[tokio::test]
async fn sepa_epc_nonpositive_amount_rejected() {
    let fx = fixture("root").await;
    let http = client();

    let reg = http
        .post(format!("{}/api/fiat/sepa/accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&json!({
            "iban": "DE89370400440532013000",
            "bic": "COBADEHDXXX",
            "holderName": "Shop GmbH",
        }))
        .send()
        .await
        .expect("register sepa account");
    assert_eq!(reg.status(), StatusCode::CREATED);

    for bad in [0_i64, -5_i64] {
        let resp = http
            .post(format!("{}/api/fiat/sepa/qr", fx.base))
            .bearer_auth(&fx.token)
            .json(&json!({
                "iban": "DE89370400440532013000",
                "invoiceId": format!("inv-sepa-{bad}"),
                "amountMinor": bad,
            }))
            .send()
            .await
            .expect("sepa qr request");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "expected 400 for sepa amountMinor={bad}"
        );
    }
    fx.cleanup();
}
