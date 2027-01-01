//! Family B fee-gate handler tests (features `fiat` +
//! `wallet-registry`): every native rail that confirms
//! outside the DB invoices (KHQR, Europe, SPEI, Egypt,
//! Gulf, EMVCo, SEPA statement match) now runs the shared
//! fee gate before it may confirm — the payment is valued
//! in shared core from its own amount and its stored FX
//! rate, the $1 + 1% pull is recorded against the
//! operator's main wallet, a failed pull parks the payment
//! in `fee_owed` (visible, audited) with a 503, and a later
//! attempt confirms from `fee_owed` with exactly one pull.
//!
//! Expected fee amounts below are computed independently
//! from the core golden vectors (CORE-1): fee = USD
//! 1_000_000 micros flat + ceiling 1% of the USD value.

use std::str::FromStr;

use reqwest::StatusCode;
use serde_json::{json, Value};

use super::fiat_tests::{client, fixture, Fixture};

const MAIN_WALLET: &str = "op-main-base";

async fn post_json(
    http: &reqwest::Client,
    url: String,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = http
        .post(url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .expect("post");
    let status = response.status();
    let value: Value = response.json().await.expect("json body");
    (status, value)
}

async fn get_json(http: &reqwest::Client, url: String, token: &str) -> (StatusCode, Value) {
    let response = http.get(url).bearer_auth(token).send().await.expect("get");
    let status = response.status();
    let value: Value = response.json().await.expect("json body");
    (status, value)
}

/// Register the operator's main Base wallet, attest it,
/// activate it and approve an allowance of `cap_minor`
/// (the wallet-registry test pattern, reused).
async fn fund_operator_main_wallet(http: &reqwest::Client, base: &str, token: &str, cap: u64) {
    let (status, wallet) = post_json(
        http,
        format!("{base}/api/wallet-registry/wallets"),
        token,
        json!({
            "id": MAIN_WALLET,
            "kind": { "kind": "stablecoin", "chain": "base" },
            "identifier": "0x1000000000000000000000000000000000000001",
            "currency": "USDC",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "register: {wallet}");
    let (status, _) = post_json(
        http,
        format!("{base}/api/wallet-registry/wallets/{MAIN_WALLET}/verify"),
        token,
        json!({ "verification": { "evidence": "attestation", "by": "operator", "at": 1 } }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "verify");
    for target in ["verified", "active"] {
        let (status, _) = post_json(
            http,
            format!("{base}/api/wallet-registry/wallets/{MAIN_WALLET}/status"),
            token,
            json!({ "status": target }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "status {target}");
    }
    let (status, wallet) = post_json(
        http,
        format!("{base}/api/wallet-registry/wallets/{MAIN_WALLET}/allowance"),
        token,
        json!({ "capMinor": cap }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "allowance: {wallet}");
    assert_eq!(wallet["allowanceRemainingMinor"], cap);
}

/// Store one FX rate in the server's FX store, exactly as
/// the operator's FX fetch would have stored the provider
/// fact. Returns the stored reference a payment names.
fn store_rate(fx: &Fixture, provider: &str, base: &str, quote: &str, rate: &str) -> String {
    let stored = crate::fx_quotes::FxRate {
        provider: provider.to_string(),
        base_currency: base.to_string(),
        quote_currency: quote.to_string(),
        rate: rust_decimal::Decimal::from_str(rate).expect("rate decimal"),
        rate_date: "2026-07-14".to_string(),
        fetched_at_unix: 1_784_000_000,
    };
    let rate_ref = stored.rate_ref();
    fx.fiat_state
        .lock()
        .expect("fiat state")
        .fx_store()
        .store(vec![stored]);
    rate_ref
}

async fn fee_pulls(http: &reqwest::Client, base: &str, token: &str) -> Vec<Value> {
    let (status, pulls) =
        get_json(http, format!("{base}/api/wallet-registry/fee-pulls"), token).await;
    assert_eq!(status, StatusCode::OK);
    pulls["feePulls"].as_array().expect("pulls").clone()
}

async fn fee_owed_audit_count(fx: &Fixture) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM audit_logs WHERE action = 'fiat.fee_pull_failed'")
        .fetch_one(fx.db.test_pool())
        .await
        .expect("count fee-owed audit rows")
}

#[tokio::test]
async fn khqr_usd_operator_parks_fee_owed_then_confirms_with_one_pull() {
    let fx = fixture("root").await;
    let http = client();
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/khqr/accounts", fx.base),
        &fx.token,
        json!({
            "accountId": "shop@devb", "kind": "corporate", "merchantId": "123456",
            "acquiringBank": "Dev Bank", "currency": "USD",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/khqr/qr", fx.base),
        &fx.token,
        json!({
            "invoiceId": "inv-kh-usd-1", "merchantName": "Shop", "merchantCity": "Phnom Penh",
            "amountMinor": 10000,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // No fee wallet exists: the gate cannot record a pull,
    // so the confirmation is refused, the payment parks in
    // `fee_owed` (never confirmed), and the parking audits
    // exactly once.
    let (status, parked) = post_json(
        &http,
        format!("{}/api/fiat/khqr/payments/inv-kh-usd-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "parked: {parked}");
    assert_eq!(parked["state"], "fee_owed");
    assert_eq!(parked["feePull"]["recorded"], false);
    assert_eq!(fee_owed_audit_count(&fx).await, 1);

    // A retry while the gate is still closed parks again
    // without a second audit row and confirms nothing.
    let (status, parked) = post_json(
        &http,
        format!("{}/api/fiat/khqr/payments/inv-kh-usd-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(parked["state"], "fee_owed");
    assert_eq!(fee_owed_audit_count(&fx).await, 1);

    // Fund the fee wallet: the retry confirms from
    // `fee_owed`. USD 100.00 needs no FX rate; the fee is
    // $1.00 + 1% of $100 = 2_000_000 micros.
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/khqr/payments/inv-kh-usd-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirmed: {confirmed}");
    assert_eq!(confirmed["state"], "confirmed");
    assert_eq!(confirmed["feePull"]["recorded"], true);
    assert_eq!(confirmed["feePull"]["amountMinor"], 2_000_000);
    assert_eq!(confirmed["feePull"]["invoiceId"], "inv-kh-usd-1");

    // Replay: a second confirmation is refused by the state
    // machine and no second pull exists.
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/khqr/payments/inv-kh-usd-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let pulls = fee_pulls(&http, &fx.base, &fx.token).await;
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0]["amountMinor"], 2_000_000);
    let (_, wallet) = get_json(
        &http,
        format!("{}/api/wallet-registry/wallets/{MAIN_WALLET}", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(wallet["allowanceRemainingMinor"], 10_000_000 - 2_000_000);
    fx.cleanup();
}

#[tokio::test]
async fn khqr_khr_merchant_pull_names_merchant_at_stored_rate() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let rate_ref = store_rate(&fx, "frankfurter", "USD", "KHR", "4100");
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/merchant/khqr/accounts", fx.base),
        &fx.token,
        json!({ "accountId": "shop@devb", "kind": "individual", "currency": "KHR" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/merchant/khqr/qr", fx.base),
        &fx.token,
        json!({
            "invoiceId": "inv-kh-khr-1", "merchantName": "Shop", "merchantCity": "Phnom Penh",
            "amountMinor": 410_000, "fxRateRef": rate_ref,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 410,000 whole riels (exponent 0) at the stored
    // USD/KHR 4100 rate is exactly USD 100: fee 2_000_000,
    // pulled from the OPERATOR wallet, naming the merchant.
    let (status, confirmed) = post_json(
        &http,
        format!(
            "{}/api/fiat/merchant/khqr/payments/inv-kh-khr-1/confirm",
            fx.base
        ),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirmed: {confirmed}");
    assert_eq!(confirmed["state"], "confirmed");
    assert_eq!(confirmed["feePull"]["amountMinor"], 2_000_000);
    assert_eq!(confirmed["feePull"]["merchantId"], fx.tenant_id.to_string());
    assert_eq!(confirmed["feePull"]["fx"]["provider"], "frankfurter");
    assert_eq!(confirmed["feePull"]["fx"]["rate"], "4100");
    fx.cleanup();
}

#[tokio::test]
async fn spei_mxn_fee_gate_amounts_and_park() {
    let fx = fixture("root").await;
    let http = client();
    let rate_ref = store_rate(&fx, "frankfurter", "USD", "MXN", "17.05");
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/spei/accounts", fx.base),
        &fx.token,
        json!({ "clabe": "002010077777777771", "beneficiaryName": "Tienda SA" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/spei/instructions", fx.base),
        &fx.token,
        json!({ "invoiceId": "inv-mx-fee-1", "amountText": "1000.00", "fxRateRef": rate_ref }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, parked) = post_json(
        &http,
        format!("{}/api/fiat/spei/payments/inv-mx-fee-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(parked["state"], "fee_owed");

    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/spei/payments/inv-mx-fee-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirmed: {confirmed}");
    // MXN 1,000.00 at USD/MXN 17.05 = 58_651_027 micros;
    // fee = 1_000_000 + ceiling 1% (586_511) = 1_586_511.
    assert_eq!(confirmed["feePull"]["amountMinor"], 1_586_511);
    fx.cleanup();
}

#[tokio::test]
async fn spei_without_stored_fx_rate_fails_closed_even_when_funded() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/spei/accounts", fx.base),
        &fx.token,
        json!({ "clabe": "002010077777777771", "beneficiaryName": "Tienda SA" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // No fxRateRef on the instruction: the MXN payment has
    // no stored rate, so there is no trustworthy USD
    // valuation and the gate must fail closed.
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/spei/instructions", fx.base),
        &fx.token,
        json!({ "invoiceId": "inv-mx-nofx", "amountText": "1000.00" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, parked) = post_json(
        &http,
        format!("{}/api/fiat/spei/payments/inv-mx-nofx/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "parked: {parked}");
    assert_eq!(parked["state"], "fee_owed");
    let error = parked["feePull"]["error"].as_str().expect("error text");
    assert!(error.contains("no stored fx rate"), "error: {error}");
    assert!(fee_pulls(&http, &fx.base, &fx.token).await.is_empty());
    fx.cleanup();
}

#[tokio::test]
async fn egypt_egp_fee_gate_amount() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let rate_ref = store_rate(&fx, "frankfurter", "USD", "EGP", "48.50");
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/egypt/accounts", fx.base),
        &fx.token,
        json!({
            "addressForm": "ipa", "addressValue": "Ahmed.Shop@instapay",
            "beneficiaryName": "Shop Cairo",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/egypt/instructions", fx.base),
        &fx.token,
        json!({ "invoiceId": "inv-eg-fee-1", "amountText": "485.00", "fxRateRef": rate_ref }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/egypt/payments/inv-eg-fee-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirmed: {confirmed}");
    // EGP 485.00 at USD/EGP 48.50 is exactly USD 10.
    assert_eq!(confirmed["feePull"]["amountMinor"], 1_100_000);
    fx.cleanup();
}

#[tokio::test]
async fn gulf_wamd_kwd_three_decimal_fee_gate_amount() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let rate_ref = store_rate(&fx, "frankfurter", "USD", "KWD", "0.3080");
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/gulf/accounts", fx.base),
        &fx.token,
        json!({
            "rail": "wamd", "addressForm": "mobile", "addressValue": "+96599112233",
            "beneficiaryName": "Shop Kuwait",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/gulf/accounts/bank-terms", fx.base),
        &fx.token,
        json!({ "rail": "wamd" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/gulf/instructions", fx.base),
        &fx.token,
        json!({
            "rail": "wamd", "invoiceId": "inv-g-fee-1", "amountText": "10.500",
            "purpose": "Invoice inv-g-fee-1", "fxRateRef": rate_ref,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/gulf/payments/inv-g-fee-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirmed: {confirmed}");
    // KWD 10.500 is 10_500 fils (exponent 3); at USD/KWD
    // 0.3080 it values to 34_090_910 micros, fee 1_340_910.
    assert_eq!(confirmed["feePull"]["amountMinor"], 1_340_910);
    fx.cleanup();
}

#[tokio::test]
async fn europe_spayd_czk_fee_gate_amount() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let rate_ref = store_rate(&fx, "frankfurter", "USD", "CZK", "23.10");
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/europe/spayd/accounts", fx.base),
        &fx.token,
        json!({
            "iban": "CZ9106000000000000000123", "recipientName": "Shop Praha",
            "currency": "CZK",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/europe/spayd/qr", fx.base),
        &fx.token,
        json!({
            "invoiceId": "inv-cz-fee-1", "amountText": "2310.00",
            "reference": "1234567890", "fxRateRef": rate_ref,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, confirmed) = post_json(
        &http,
        format!(
            "{}/api/fiat/europe/spayd/payments/inv-cz-fee-1/confirm",
            fx.base
        ),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirmed: {confirmed}");
    // CZK 2,310.00 at USD/CZK 23.10 is exactly USD 100.
    assert_eq!(confirmed["feePull"]["amountMinor"], 2_000_000);
    fx.cleanup();
}

#[tokio::test]
async fn emvco_vietqr_vnd_fee_gate_amount() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let rate_ref = store_rate(&fx, "frankfurter", "USD", "VND", "25000");
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/emvco/accounts", fx.base),
        &fx.token,
        json!({ "rail": "vietqr", "accountId": "1234567890" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/emvco/qr", fx.base),
        &fx.token,
        json!({
            "rail": "vietqr", "invoiceId": "inv-vn-fee-1", "merchantName": "SweepRoute Op",
            "merchantCity": "Hanoi", "amountMinor": 250_000, "bankBin": "970436",
            "fxRateRef": rate_ref,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/emvco/payments/inv-vn-fee-1/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirmed: {confirmed}");
    // VND 250,000 whole dong (exponent 0) at USD/VND 25000
    // is exactly USD 10.
    assert_eq!(confirmed["feePull"]["amountMinor"], 1_100_000);
    fx.cleanup();
}

#[tokio::test]
async fn khqr_payment_without_amount_fails_closed() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/khqr/accounts", fx.base),
        &fx.token,
        json!({
            "accountId": "shop@devb", "kind": "corporate", "merchantId": "123456",
            "acquiringBank": "Dev Bank", "currency": "USD",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // A static code carries no amount: there is nothing to
    // value, so even a funded fee wallet cannot gate it.
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/khqr/qr", fx.base),
        &fx.token,
        json!({
            "invoiceId": "inv-kh-static", "merchantName": "Shop",
            "merchantCity": "Phnom Penh",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, parked) = post_json(
        &http,
        format!("{}/api/fiat/khqr/payments/inv-kh-static/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "parked: {parked}");
    assert_eq!(parked["state"], "fee_owed");
    assert!(fee_pulls(&http, &fx.base, &fx.token).await.is_empty());
    fx.cleanup();
}

#[tokio::test]
async fn sepa_statement_match_parks_fee_owed_then_confirms_once() {
    let fx = fixture("root").await;
    let http = client();
    let rate_ref = store_rate(&fx, "ecb", "EUR", "USD", "1.0842");
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/sepa/accounts", fx.base),
        &fx.token,
        json!({ "iban": "DE89370400440532013000", "holderName": "Operator" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, qr) = post_json(
        &http,
        format!("{}/api/fiat/sepa/qr", fx.base),
        &fx.token,
        json!({
            "iban": "DE89370400440532013000", "amountMinor": 15542,
            "invoiceId": "INVSEPAFEE1",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "qr: {qr}");
    let reference = qr["structuredReference"].as_str().expect("reference");
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08">
  <BkToCstmrStmt><GrpHdr><MsgId>STMT-1</MsgId><CreDtTm>2026-07-14T23:59:00</CreDtTm></GrpHdr>
    <Stmt><Id>S1</Id><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>
      <Ntry><Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts>BOOK</Sts>
        <BookgDt><Dt>2026-07-14</Dt></BookgDt>
        <NtryDtls><TxDtls><Amt Ccy="EUR">155.42</Amt><CdtDbtInd>CRDT</CdtDbtInd>
          <RmtInf><Strd><CdtrRefInf><Ref>{reference}</Ref><Tp><CdOrPrtry><Cd>SCOR</Cd></CdOrPrtry><Issr>ISO</Issr></Tp></CdtrRefInf></Strd></RmtInf>
        </TxDtls></NtryDtls></Ntry>
    </Stmt></BkToCstmrStmt>
</Document>"#
    );
    let match_body = json!({
        "xml": xml, "kind": "camt053",
        "expectations": [{
            "invoiceId": "INVSEPAFEE1", "amountMinor": 15542, "fxRateRef": rate_ref,
        }],
    });

    // No fee wallet: the statement matches, but the match
    // must NOT confirm — it lands in feeOwed and the review
    // queue, audited once.
    let (status, matched) = post_json(
        &http,
        format!("{}/api/fiat/sepa/statements/match", fx.base),
        &fx.token,
        match_body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "match: {matched}");
    assert_eq!(matched["confirmed"].as_array().map(Vec::len), Some(0));
    assert_eq!(matched["feeOwed"].as_array().map(Vec::len), Some(1));
    assert_eq!(matched["feeOwed"][0]["invoiceId"], "INVSEPAFEE1");
    assert_eq!(fee_owed_audit_count(&fx).await, 1);

    // Fund and re-import the same statement: it confirms
    // now. EUR 155.42 at EUR/USD 1.0842 values to
    // 168_506_364 micros; fee = 1_000_000 + 1_685_064.
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let (status, matched) = post_json(
        &http,
        format!("{}/api/fiat/sepa/statements/match", fx.base),
        &fx.token,
        match_body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(matched["confirmed"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        matched["confirmed"][0]["confirmationSource"],
        "bank statement match"
    );
    assert_eq!(matched["confirmed"][0]["feePull"]["amountMinor"], 2_685_064);

    // Replay the same statement once more: the match still
    // reports its confirmation, but the ledger holds
    // exactly one pull for the invoice — never two.
    let (status, matched) = post_json(
        &http,
        format!("{}/api/fiat/sepa/statements/match", fx.base),
        &fx.token,
        match_body,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(matched["confirmed"].as_array().map(Vec::len), Some(1));
    let pulls = fee_pulls(&http, &fx.base, &fx.token).await;
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0]["invoiceId"], "INVSEPAFEE1");
    fx.cleanup();
}
