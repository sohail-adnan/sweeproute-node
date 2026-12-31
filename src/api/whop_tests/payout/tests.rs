//! Whop payout-target and payout-receipt proofs (feature
//! `fiat-whop`, CONTRACTS C44), split from `tests.rs` for
//! the file-size gate. The fixture and the seeders live in
//! the parent module.
//!
//! The assertions pin the addendum's rules:
//! - the connection view carries the project's provisioned
//!   wallet as a Base USDC display target, and nothing else
//!   (no other asset or network is named; the operator list
//!   does not carry the target);
//! - with no provisioned wallet the target is null — never
//!   a placeholder or example address;
//! - the watcher hook records an inbound pinned-USDC
//!   transfer to that wallet as a payout receipt exactly
//!   once, and the receipt confirms nothing: the invoice,
//!   the session and the checkout are untouched by it;
//! - receipts keep recording after a disconnect, because
//!   the money still lands in the merchant's wallet.
//!
//! The hook is driven directly with a test-local registry
//! holding the same main wallet the HTTP tests register
//! through the wallet-registry API.

use std::sync::Mutex;

use reqwest::StatusCode;
use serde_json::{json, Value};
use sweeproute_core::constants::BASE_MAINNET_USDC;
use uuid::Uuid;

use super::{
    client, connect_body, create_session_via_http, fixture, post_connect, seed_checkout,
    seed_connection, Fixture,
};
use crate::wallet_registry::{
    ChainKind, Verification, WalletEntry, WalletKind, WalletRegistry, WalletScope, WalletStatus,
};
use crate::watcher::ParsedTransferLog;
use crate::whop_gateway::payout::record_payout_receipt;

const WALLET: &str = "0x2000000000000000000000000000000000000002";
const PAYOUT_AMOUNT: u128 = 25_500_000;
const PAYOUT_FROM: &str = "0x9999999999999999999999999999999999999999";

/// Register the merchant's main Base wallet through the
/// wallet-registry API — the provisioning the payout
/// target reads.
async fn register_merchant_wallet(fx: &Fixture) {
    let resp = client()
        .post(format!(
            "{}/api/projects/{}/wallet-registry/wallets",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .json(&json!({
            "id": "merchant-main-base",
            "kind": { "kind": "stablecoin", "chain": "base" },
            "identifier": WALLET,
            "currency": "USDC",
        }))
        .send()
        .await
        .expect("register merchant wallet");
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "register merchant wallet"
    );
}

async fn get_connection_view(fx: &Fixture) -> Value {
    let resp = client()
        .get(format!(
            "{}/api/projects/{}/whop/connection",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("connection read");
    assert_eq!(resp.status(), StatusCode::OK);
    resp.json().await.expect("connection view")
}

/// A registry holding the merchant's main Base wallet at
/// the fixture address — the in-process twin of the wallet
/// `register_merchant_wallet` provisions through the API.
fn registry_with_wallet(project_id: Uuid) -> Mutex<WalletRegistry> {
    let mut registry = WalletRegistry::new();
    registry
        .register(
            "payout-test",
            WalletEntry {
                id: "merchant-main-base".to_string(),
                scope: WalletScope::Merchant {
                    merchant_id: project_id.to_string(),
                    tenant_id: None,
                },
                kind: WalletKind::Stablecoin {
                    chain: ChainKind::Base,
                },
                identifier: WALLET.to_string(),
                currency: "USDC".to_string(),
                status: WalletStatus::Unverified,
                verification: Verification::None,
                limit_minor: None,
                allowance_cap_minor: None,
                allowance_remaining_minor: None,
                allowance_reporting_enabled: false,
                fee_sweep_threshold_minor: None,
                fee_sweep_hard_cap_minor: None,
                policy_epoch: 0,
            },
            1,
        )
        .expect("register fixture wallet");
    Mutex::new(registry)
}

fn transfer(
    to_address: &str,
    token_address: &str,
    tx_hash: &str,
    removed: bool,
) -> ParsedTransferLog {
    ParsedTransferLog {
        token_address: token_address.to_string(),
        from_address: PAYOUT_FROM.to_string(),
        to_address: to_address.to_string(),
        amount: PAYOUT_AMOUNT,
        tx_hash: tx_hash.to_string(),
        log_index: 0,
        block_number: 100,
        removed,
    }
}

/// One inbound transfer of the pinned Base USDC (named in
/// lowercase, as the watcher's parser produces it) into
/// the merchant's platform wallet.
fn payout_usdc(tx_hash: &str) -> ParsedTransferLog {
    transfer(WALLET, &BASE_MAINNET_USDC.to_lowercase(), tx_hash, false)
}

#[tokio::test]
async fn c44_payout_target_is_base_usdc_only() {
    let fx = fixture().await;
    seed_connection(&fx).await;
    register_merchant_wallet(&fx).await;
    // The connect response carries the target as well.
    let (status, body) = post_connect(
        &fx,
        &fx.merchant_token.clone(),
        fx.project_id,
        connect_body(&fx, "software"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["payoutTarget"]["address"], json!(WALLET));
    // The connection view: the provisioned address, USDC
    // on Base, the verbatim steps and warnings — and no
    // other asset or network named anywhere in the copy.
    let view = get_connection_view(&fx).await;
    let target = &view["payoutTarget"];
    assert_eq!(target["address"], json!(WALLET));
    assert_eq!(target["asset"], json!("USDC"));
    assert_eq!(target["network"], json!("Base"));
    let steps = target["steps"].as_array().expect("steps array");
    assert_eq!(steps.len(), 7);
    let warnings = target["warnings"].as_array().expect("warnings array");
    assert_eq!(warnings.len(), 5);
    let copy = steps
        .iter()
        .chain(warnings.iter())
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    for banned in ["USDT", "BSC", "BEP20", "BNB"] {
        assert!(
            !copy.contains(banned),
            "payout-target copy must not name {banned}"
        );
    }
    // The operator tenant list does not gain the target:
    // the operator's read is the receipts, not the
    // merchant's payout addresses.
    let resp = client()
        .get(format!("{}/api/whop/connections", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator list");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("operator list body");
    assert!(body["connections"][0].get("payoutTarget").is_none());
}

#[tokio::test]
async fn c44_payout_target_absent_until_wallet_provisioned() {
    let fx = fixture().await;
    seed_connection(&fx).await;
    // No provisioned wallet yet: the target is null, and no
    // placeholder or example address stands in for one.
    let view = get_connection_view(&fx).await;
    assert_eq!(view["payoutTarget"], Value::Null);
    register_merchant_wallet(&fx).await;
    let view = get_connection_view(&fx).await;
    assert_eq!(view["payoutTarget"]["address"], json!(WALLET));
    assert_eq!(view["payoutTarget"]["asset"], json!("USDC"));
    assert_eq!(view["payoutTarget"]["network"], json!("Base"));
}

#[tokio::test]
async fn c44_payout_receipt_is_recorded_once_and_confirms_nothing() {
    let fx = fixture().await;
    let connection_id = seed_connection(&fx).await;
    let (checkout_id, invoice_id) = seed_checkout(&fx).await;
    let (status, body) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    let session_id = body["session"]["id"]
        .as_str()
        .expect("session id")
        .to_string();
    let registry = registry_with_wallet(fx.project_id);
    // A Whop payout lands in the platform wallet.
    let payout = payout_usdc("0xpayout0001");
    record_payout_receipt(&fx.db, &registry, 8453, &payout)
        .await
        .expect("record payout");
    let receipts = fx
        .db
        .list_payout_receipts(connection_id, 10)
        .await
        .expect("list receipts");
    assert_eq!(receipts.len(), 1);
    let receipt = &receipts[0];
    assert_eq!(receipt.amount_minor, PAYOUT_AMOUNT as i64);
    assert_eq!(receipt.asset, "USDC");
    assert_eq!(receipt.network, "Base");
    assert_eq!(receipt.from_address, PAYOUT_FROM);
    assert_eq!(receipt.to_address, WALLET);
    assert_eq!(receipt.connection_id, connection_id);
    // A watcher rescan re-reporting the same transfer
    // records nothing new.
    record_payout_receipt(&fx.db, &registry, 8453, &payout)
        .await
        .expect("record payout again");
    // Not receipts: another token into the same wallet, the
    // same transfer on another chain, the pinned token into
    // another wallet.
    let other_token = transfer(
        WALLET,
        "0x55d398326f99059ff775485246999027b3197955",
        "0xpayout0002",
        false,
    );
    record_payout_receipt(&fx.db, &registry, 8453, &other_token)
        .await
        .expect("other token");
    record_payout_receipt(&fx.db, &registry, 56, &payout)
        .await
        .expect("other chain");
    let other_wallet = transfer(
        "0x4000000000000000000000000000000000000004",
        &BASE_MAINNET_USDC.to_lowercase(),
        "0xpayout0003",
        false,
    );
    record_payout_receipt(&fx.db, &registry, 8453, &other_wallet)
        .await
        .expect("other wallet");
    let receipts = fx
        .db
        .list_payout_receipts(connection_id, 10)
        .await
        .expect("list receipts");
    assert_eq!(receipts.len(), 1, "only the real payout is a receipt");
    // The receipt confirmed nothing: the invoice still
    // awaits payment, the session is still merely created,
    // and the checkout is still open. Invoice truth stays
    // with the verified webhook alone.
    let invoice = fx
        .db
        .get_fiat_invoice(invoice_id)
        .await
        .expect("invoice read")
        .expect("invoice exists");
    assert_eq!(invoice.status, "awaiting_payment");
    let session = fx
        .db
        .get_whop_session(Uuid::parse_str(&session_id).expect("session uuid"))
        .await
        .expect("session read")
        .expect("session exists");
    assert_eq!(session.status, "created");
    let checkout = fx
        .db
        .get_unified_checkout(checkout_id)
        .await
        .expect("checkout read")
        .expect("checkout exists");
    assert_ne!(checkout.status, "closed");
    // The merchant reads the receipt in his project scope.
    let resp = client()
        .get(format!(
            "{}/api/projects/{}/whop/payout-receipts",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant receipts");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("merchant receipts body");
    assert_eq!(body["receipts"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["receipts"][0]["amountMinor"], json!(25_500_000_i64));
    assert_eq!(body["receipts"][0]["asset"], json!("USDC"));
    assert_eq!(body["receipts"][0]["network"], json!("Base"));
    // Another project's merchant is refused the same read.
    let resp = client()
        .get(format!(
            "{}/api/projects/{}/whop/payout-receipts",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("foreign merchant receipts");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    // The operator reads the receipts per connection; a
    // merchant cannot use the operator route.
    let resp = client()
        .get(format!(
            "{}/api/whop/connections/{connection_id}/payout-receipts",
            fx.base
        ))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator receipts");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("operator receipts body");
    assert_eq!(body["receipts"].as_array().map(Vec::len), Some(1));
    let resp = client()
        .get(format!(
            "{}/api/whop/connections/{connection_id}/payout-receipts",
            fx.base
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant on operator route");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    // A reorg unwinding the transfer removes the receipt:
    // a receipt states what is on-chain now.
    let removed = transfer(
        WALLET,
        &BASE_MAINNET_USDC.to_lowercase(),
        "0xpayout0001",
        true,
    );
    record_payout_receipt(&fx.db, &registry, 8453, &removed)
        .await
        .expect("record removal");
    let receipts = fx
        .db
        .list_payout_receipts(connection_id, 10)
        .await
        .expect("list receipts");
    assert_eq!(receipts.len(), 0);
}

#[tokio::test]
async fn c44_payout_receipts_survive_a_disconnect() {
    let fx = fixture().await;
    let connection_id = seed_connection(&fx).await;
    let registry = registry_with_wallet(fx.project_id);
    record_payout_receipt(&fx.db, &registry, 8453, &payout_usdc("0xpayout1001"))
        .await
        .expect("record first payout");
    // The merchant disconnects Whop.
    let resp = client()
        .post(format!(
            "{}/api/projects/{}/whop/disconnect",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .json(&json!({}))
        .send()
        .await
        .expect("disconnect");
    assert_eq!(resp.status(), StatusCode::OK);
    // The wallet is still his: a payout landing after the
    // disconnect still records against the connection.
    record_payout_receipt(&fx.db, &registry, 8453, &payout_usdc("0xpayout1002"))
        .await
        .expect("record second payout");
    let receipts = fx
        .db
        .list_payout_receipts(connection_id, 10)
        .await
        .expect("list receipts");
    assert_eq!(receipts.len(), 2);
    // And the merchant can still read both receipts.
    let resp = client()
        .get(format!(
            "{}/api/projects/{}/whop/payout-receipts",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant receipts");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("receipts body");
    assert_eq!(body["receipts"].as_array().map(Vec::len), Some(2));
}
