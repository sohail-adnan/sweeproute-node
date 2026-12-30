//! Wallet-registry wiring tests (features `fiat` +
//! `wallet-registry`): the registry CRUD routes run through
//! the session + Casbin path, a confirmed fiat invoice records
//! its fee pull in the registry ledger, the pause gate blocks
//! new invoices, and the fee gate (C39.E12 as extended
//! 2026-12-30) parks an invoice in `fee_owed` — never
//! confirmed — until its pull can be recorded.
//!
//! Fixtures are shared with the fiat handler tests
//! (`super::fiat_tests`), so this file carries no second copy
//! of the tenant/project setup.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use super::fiat_tests::{client, fixture, merchant_fixture, test_db_url};
use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;
use crate::wallet_registry::{
    ChainKind, PlatformFeeSweeper, SignedWalletPolicy, Verification, WalletEntry, WalletKind,
    WalletScope, WalletStatus,
};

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

/// Approve a fresh allowance on the already-registered main
/// wallet: a top-up is a fresh approval, so the remaining
/// amount becomes exactly the new cap.
async fn top_up_main_wallet_allowance(http: &reqwest::Client, base: &str, token: &str, cap: u64) {
    let (status, wallet) = post_json(
        http,
        format!("{base}/api/wallet-registry/wallets/{MAIN_WALLET}/allowance"),
        token,
        json!({ "capMinor": cap }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "top-up: {wallet}");
    assert_eq!(wallet["allowanceRemainingMinor"], cap);
}

#[tokio::test]
async fn c45_fee_gate_parks_inflight_invoice_until_wallet_funded() {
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

    // THE REVERSAL (Sohail's decision, 2026-12-30): the
    // in-flight invoice no longer completes with its pull
    // merely reported as unrecorded. Its pull cannot be
    // recorded (no allowance left), so the hard fee rule
    // parks it in `fee_owed` and the attempt answers 503;
    // the invoice is NOT confirmed.
    let (status, parked) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{}/confirm", fx.base, invoice_ids[1]),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "parked: {parked}");
    assert_eq!(parked["status"], "fee_owed");
    assert_eq!(parked["feePull"]["recorded"], false);
    assert!(
        parked["feePull"]["error"]
            .as_str()
            .is_some_and(|error| !error.is_empty()),
        "the reason travels in the response: {parked}"
    );

    // The parked invoice stays fully visible, and no second
    // pull exists.
    let (status, view) = get_json(
        &http,
        format!("{}/api/fiat/invoices/{}", fx.base, invoice_ids[1]),
        &fx.token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["status"], "fee_owed");
    let (status, pulls) = get_json(
        &http,
        format!("{}/api/wallet-registry/fee-pulls", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pulls["feePulls"].as_array().expect("pulls").len(), 1);

    // Fund the wallet again and confirm the parked invoice:
    // it completes now, with exactly one pull of the exact
    // fee naming this invoice.
    top_up_main_wallet_allowance(&http, &fx.base, &fx.token, 1_012_000).await;
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{}/confirm", fx.base, invoice_ids[1]),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "retry confirms: {confirmed}");
    assert_eq!(confirmed["status"], "operator_confirmed");
    assert_eq!(confirmed["feePull"]["recorded"], true);
    assert_eq!(confirmed["feePull"]["amountMinor"], 1_012_000);
    assert_eq!(confirmed["feePull"]["invoiceId"], invoice_ids[1]);
    let (status, pulls) = get_json(
        &http,
        format!("{}/api/wallet-registry/fee-pulls", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let pulls = pulls["feePulls"].as_array().expect("pulls");
    assert_eq!(pulls.len(), 2, "exactly one pull per invoice");
    assert_eq!(pulls[1]["invoiceId"], invoice_ids[1]);

    // A third confirm attempt is a terminal-state refusal and
    // pulls nothing more.
    let (status, _) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{}/confirm", fx.base, invoice_ids[1]),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, pulls) = get_json(
        &http,
        format!("{}/api/wallet-registry/fee-pulls", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(pulls["feePulls"].as_array().expect("pulls").len(), 2);
    fx.cleanup();
}

#[tokio::test]
async fn c45_confirm_without_funded_wallet_parks_fee_owed() {
    let fx = fixture("root").await;
    let http = client();
    // No main wallet is registered at all: creation is not
    // paused (the pause gate needs a registered wallet), but
    // no fee pull can be recorded either.
    let account_id = verified_rail_account(&http, &fx.base, &fx.token).await;
    let (status, invoice) =
        create_operator_invoice(&http, &fx.base, &fx.token, &account_id, "order-nofund-1").await;
    assert_eq!(status, StatusCode::CREATED, "invoice: {invoice}");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();

    let (status, parked) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{invoice_id}/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "parked: {parked}");
    assert_eq!(parked["status"], "fee_owed");
    assert_eq!(parked["feePull"]["recorded"], false);
    assert_eq!(
        parked["feePull"]["error"],
        "no operator main wallet registered"
    );
    let (status, pulls) = get_json(
        &http,
        format!("{}/api/wallet-registry/fee-pulls", fx.base),
        &fx.token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pulls["feePulls"].as_array().expect("pulls").len(), 0);

    // Register and fund the main wallet, then confirm again:
    // the parked invoice completes with its one exact pull.
    fund_operator_main_wallet(&http, &fx.base, &fx.token, 10_000_000).await;
    let (status, confirmed) = post_json(
        &http,
        format!("{}/api/fiat/invoices/{invoice_id}/confirm", fx.base),
        &fx.token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "retry confirms: {confirmed}");
    assert_eq!(confirmed["status"], "operator_confirmed");
    assert_eq!(confirmed["feePull"]["recorded"], true);
    assert_eq!(confirmed["feePull"]["amountMinor"], 1_012_000);
    fx.cleanup();
}

#[tokio::test]
async fn c45_merchant_confirm_fee_gate_parks_then_completes() {
    let fx = merchant_fixture().await;
    let http = client();
    // Merchant A registers his rail account and raises an
    // invoice in his own project (the setup of the merchant
    // pull test, but with the operator wallet unfunded).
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
            "externalRef": "merchant-gate-1",
            "amountFiatMinor": 10_050,
            "amountUsdMicros": 1_200_000,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "invoice: {invoice}");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();

    // The merchant confirms his own paid invoice while the
    // operator's fee wallet does not exist: the gate parks
    // it in `fee_owed`, audited once, and confirms nothing.
    let (status, parked) = post_json(
        &http,
        format!("{rail_path}/invoices/{invoice_id}/confirm"),
        &fx.merchant_token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "parked: {parked}");
    assert_eq!(parked["status"], "fee_owed");
    assert_eq!(parked["feePull"]["recorded"], false);
    let audits: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM audit_logs WHERE action = 'fiat.fee_pull_failed'")
            .fetch_one(fx.db.test_pool())
            .await
            .expect("count fee-owed audit rows");
    assert_eq!(audits, 1, "the parking is audited exactly once");

    // Fund the operator wallet; the merchant confirms again
    // and the invoice completes: one pull, exact fee, naming
    // the merchant.
    fund_operator_main_wallet(&http, &fx.base, &fx.operator_token, 10_000_000).await;
    let (status, confirmed) = post_json(
        &http,
        format!("{rail_path}/invoices/{invoice_id}/confirm"),
        &fx.merchant_token,
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "retry confirms: {confirmed}");
    assert_eq!(confirmed["status"], "operator_confirmed");
    assert_eq!(confirmed["feePull"]["recorded"], true);
    assert_eq!(confirmed["feePull"]["amountMinor"], 1_012_000);
    assert_eq!(confirmed["feePull"]["merchantId"], fx.project_a.to_string());
    assert_eq!(confirmed["feePull"]["invoiceId"], invoice_id);
    let (status, pulls) = get_json(
        &http,
        format!("{}/api/wallet-registry/fee-pulls", fx.base),
        &fx.operator_token,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pulls["feePulls"].as_array().expect("pulls").len(), 1);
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

struct SweepOk;

impl PlatformFeeSweeper for SweepOk {
    fn sweep_platform_fees(
        &self,
        _wallet_id: &str,
        _collector: &str,
        _amount_minor: u64,
    ) -> Result<String, String> {
        Ok("0xconfirmedsweep".to_string())
    }
}

#[path = "hard_cap/tests.rs"]
mod hard_cap_tests;

#[path = "persistence/tests.rs"]
mod persistence_tests;
