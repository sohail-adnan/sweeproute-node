//! Wallet-registry wiring tests (features `fiat` +
//! `wallet-registry`): the registry CRUD routes run through
//! the session + Casbin path, a confirmed fiat invoice records
//! its fee pull in the registry ledger, and the pause gate
//! blocks new invoices while in-flight ones complete.
//!
//! Fixtures are shared with the fiat handler tests
//! (`super::fiat_tests`), so this file carries no second copy
//! of the tenant/project setup.

use reqwest::StatusCode;
use serde_json::{json, Value};

use super::fiat_tests::{client, fixture, merchant_fixture};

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
/// activate it and approve an allowance of `cap_minor`.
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
    assert_eq!(wallet["statusName"], "unverified");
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

/// Create + attest an operator UPI rail account and return its id.
async fn verified_rail_account(http: &reqwest::Client, base: &str, token: &str) -> String {
    let (status, account) = post_json(
        http,
        format!("{base}/api/fiat/rail-accounts"),
        token,
        json!({ "rail": "upi", "vpa": "operator@okhdfcbank", "payeeName": "Operator" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "rail account: {account}");
    let id = account["id"].as_str().expect("account id").to_string();
    let (status, _) = post_json(
        http,
        format!("{base}/api/fiat/rail-accounts/{id}/attest"),
        token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "attest");
    id
}

async fn create_operator_invoice(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    account_id: &str,
    external_ref: &str,
) -> (StatusCode, Value) {
    post_json(
        http,
        format!("{base}/api/fiat/invoices"),
        token,
        json!({
            "railAccountId": account_id,
            "externalRef": external_ref,
            "amountFiatMinor": 10_050,
            "amountUsdMicros": 1_200_000,
        }),
    )
    .await
}

#[tokio::test]
async fn pull_on_confirm_records_pull_naming_invoice_at_stored_fx_rate() {
    let fx = fixture("root").await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let account_id = verified_rail_account(&http, &fx.base, &fx.token).await;
    let (status, invoice) =
        create_operator_invoice(&http, &fx.base, &fx.token, &account_id, "order-pull-1").await;
    assert_eq!(status, StatusCode::CREATED, "invoice: {invoice}");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();

    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{invoice_id}/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirm: {confirmed}");
    // THE defect this packet exists to prevent: a confirmation
    // with the feature enabled that records no pull.
    let pull = &confirmed["feePull"];
    assert_eq!(pull["recorded"], true, "pull must be recorded: {confirmed}");
    // USD 1.00 flat + 1% of USD 1.20 = 1_012_000 minor units.
    assert_eq!(pull["amountMinor"], 1_012_000);
    assert_eq!(pull["walletId"], MAIN_WALLET);
    assert_eq!(pull["invoiceId"], invoice_id);
    assert_eq!(pull["fx"]["provider"], "invoice-stored");
    assert_eq!(pull["fx"]["rate"], "83.750000");

    let (status, pulls) = get_json(
        &http,
        format!("{}/api/wallet-registry/fee-pulls", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pulls["feePulls"].as_array().expect("pulls").len(), 1);
    assert_eq!(pulls["feePulls"][0]["invoiceId"], invoice_id);

    let (_, wallet) = get_json(
        &http,
        format!("{}/api/wallet-registry/wallets/{MAIN_WALLET}", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(wallet["allowanceRemainingMinor"], 10_000_000 - 1_012_000);
    fx.cleanup();
}

#[tokio::test]
async fn pause_gate_blocks_new_invoices_while_inflight_invoice_still_completes() {
    let fx = fixture("root").await;
    let http = client();
    // Allowance exactly one invoice's fee: the first confirm
    // drains it to zero.
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 1_012_000).await;
    let account_id = verified_rail_account(&http, &fx.base, &fx.token).await;
    let mut invoice_ids = Vec::new();
    for reference in ["order-gate-1", "order-gate-2"] {
        let (status, invoice) =
            create_operator_invoice(&http, &fx.base, &fx.token, &account_id, reference).await;
        assert_eq!(status, StatusCode::CREATED, "create {reference}: {invoice}");
        invoice_ids.push(invoice["id"].as_str().expect("id").to_string());
    }
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{}/confirm", fx.base, invoice_ids[0]),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(confirmed["feePull"]["recorded"], true);

    // Allowance exhausted: NEW invoice creation is paused.
    let (status, refused) =
        create_operator_invoice(&http, &fx.base, &fx.token, &account_id, "order-gate-3").await;
    assert_eq!(status, StatusCode::CONFLICT, "gate: {refused}");

    // The in-flight invoice still completes; its pull cannot be
    // recorded (no allowance left) and says so in the response.
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{}/confirm", fx.base, invoice_ids[1]),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "in-flight completes: {confirmed}");
    assert_eq!(confirmed["status"], "operator_confirmed");
    assert_eq!(confirmed["feePull"]["recorded"], false);
    fx.cleanup();
}

#[tokio::test]
async fn merchant_scope_registry_and_pull_names_the_merchant() {
    let fx = merchant_fixture().await;
    let http = client();
    fund_operator_main_wallet(&http, &fx.base, &fx.operator_token, 10_000_000).await;

    // Merchant A registers his own fiat wallet in his project.
    let project_path = format!("{}/api/projects/{}/wallet-registry", fx.base, fx.project_a);
    let (status, wallet) = post_json(
        &http,
        format!("{project_path}/wallets"),
        &fx.merchant_token,
        json!({
            "id": "merchant-a-upi",
            "kind": { "kind": "fiat", "rail": "upi" },
            "identifier": "merchant-a@okaxis",
            "currency": "INR",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "merchant register: {wallet}");
    assert_eq!(wallet["scope"]["scope"], "merchant");
    assert_eq!(wallet["scope"]["merchant_id"], fx.project_a.to_string());

    // Merchant B cannot see merchant A's entry through his own
    // project path: it is indistinguishable from missing.
    let other_path = format!("{}/api/projects/{}/wallet-registry", fx.base, fx.project_b);
    let (status, _) = get_json(
        &http,
        format!("{other_path}/wallets/merchant-a-upi"),
        &fx.other_merchant_token,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Merchant A's UPI invoice, confirmed by merchant A: the
    // pull comes from the operator's wallet but names merchant A.
    let rail_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let (status, account) = post_json(
        &http,
        format!("{rail_path}/rail-accounts"),
        &fx.merchant_token,
        json!({ "rail": "upi", "vpa": "merchant-a@okaxis", "payeeName": "Merchant A" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "rail account: {account}");
    let account_id = account["id"].as_str().expect("account id").to_string();
    let (status, _) = post_json(
        &http,
        format!("{rail_path}/rail-accounts/{account_id}/attest"),
        &fx.merchant_token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "attest");
    let (status, invoice) = post_json(
        &http,
        format!("{rail_path}/invoices"),
        &fx.merchant_token,
        json!({
            "railAccountId": account_id,
            "externalRef": "merchant-order-1",
            "amountFiatMinor": 10_050,
            "amountUsdMicros": 1_200_000,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "invoice: {invoice}");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();
    let (status, confirmed) = post_json(
        &http,
        format!("{rail_path}/invoices/{invoice_id}/confirm"),
        &fx.merchant_token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "confirm: {confirmed}");
    assert_eq!(confirmed["feePull"]["recorded"], true);
    assert_eq!(confirmed["feePull"]["merchantId"], fx.project_a.to_string());
    assert_eq!(confirmed["feePull"]["invoiceId"], invoice_id);
    fx.cleanup();
}

#[tokio::test]
async fn registry_routes_refuse_unauthenticated_and_ungranted_roles() {
    let fx = fixture("viewer").await;
    let http = client();
    let response = http
        .get(format!("{}/api/wallet-registry/wallets", fx.base))
        .send()
        .await
        .expect("unauthenticated list");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let (status, _) = get_json(
        &http,
        format!("{}/api/wallet-registry/wallets", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    fx.cleanup();
}
