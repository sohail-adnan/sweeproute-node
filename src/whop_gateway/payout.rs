//! Payout-receipt recording for the Whop adapter (feature
//! `fiat-whop`, CONTRACTS C44): the watcher hook and the
//! watched-address resolution behind it.
//!
//! When Whop pays a merchant's balance out in crypto to the
//! platform wallet SweepRoute provisioned for his project,
//! the transfer lands in a wallet the node's Base watcher
//! can already watch. This module resolves whether one
//! observed transfer is such a payout — the chain's pinned
//! USDC token, paid into the main Base wallet of a merchant
//! scope in the wallet registry, for a project that holds a
//! Whop connection — and records it as a payout receipt.
//!
//! The hook OBSERVES only. It moves no money, confirms no
//! invoice, closes no checkout and alters no session state:
//! a payout is a batched balance withdrawal, not a sale, and
//! invoice truth stays with the verified `payment.succeeded`
//! webhook (C39.E6). Recording survives a disconnect on
//! purpose: the wallet is the merchant's, and money truth
//! keeps flowing to it whatever the connection status is.

use std::sync::Mutex;

use sweeproute_core::constants::{BASE_MAINNET_USDC, BASE_SEPOLIA_USDC};
use uuid::Uuid;

use crate::db::{NodeDb, WhopPayoutReceiptInsert};
use crate::wallet_registry::{
    ChainKind, WalletKind, WalletRegistry, WalletRegistryView, WalletScope,
};
use crate::watcher::ParsedTransferLog;

/// The shared-core USDC pin for a Base chain; `None` for
/// every other chain. Only Base chains can carry a Whop
/// payout receipt — the payout target is Base USDC only
/// (C44), and BSC transfers are never receipts.
fn base_usdc_pin(chain_id: i64) -> Option<&'static str> {
    match chain_id {
        8453 => Some(BASE_MAINNET_USDC),
        84532 => Some(BASE_SEPOLIA_USDC),
        _ => None,
    }
}

/// The project whose provisioned wallet `to_address` is:
/// the merchant-scope main Base wallet in the registry
/// whose identifier matches. Registry merchant ids are
/// project ids (the wallet-registry wiring's convention);
/// an identifier that resolves to no merchant wallet, or a
/// merchant id that is not a project id, is no target.
fn payout_project(registry: &WalletRegistry, to_address: &str) -> Option<Uuid> {
    let entry = registry.entries().find(|entry| {
        matches!(
            entry.kind,
            WalletKind::Stablecoin {
                chain: ChainKind::Base
            }
        ) && matches!(entry.scope, WalletScope::Merchant { .. })
            && entry.identifier.eq_ignore_ascii_case(to_address)
    })?;
    match &entry.scope {
        WalletScope::Merchant { merchant_id, .. } => Uuid::parse_str(merchant_id).ok(),
        WalletScope::Operator { .. } => None,
    }
}

/// The payout-target addresses the Base watcher must watch:
/// the provisioned wallet of every project holding a Whop
/// connection, any status. Empty on non-Base chains. A
/// poisoned registry lock yields an empty set for this
/// cycle only; the next cycle retries, and the watcher's
/// overlap window re-reports the transfers in between.
pub async fn watched_payout_addresses(
    db: &NodeDb,
    registry: &Mutex<WalletRegistry>,
    chain_id: i64,
) -> Result<Vec<String>, sqlx::Error> {
    if base_usdc_pin(chain_id).is_none() {
        return Ok(Vec::new());
    }
    let project_ids = db.list_whop_connection_project_ids().await?;
    if project_ids.is_empty() {
        return Ok(Vec::new());
    }
    let Ok(guard) = registry.lock() else {
        return Ok(Vec::new());
    };
    Ok(project_ids
        .iter()
        .filter_map(|project_id| guard.main_wallet(Some(&project_id.to_string()), ChainKind::Base))
        .map(|entry| entry.identifier.to_lowercase())
        .collect())
}

/// Record one watcher-observed transfer as a payout
/// receipt when it is one; a clean no-op when it is not
/// (the `record_onramp_arrival` contract). A transfer is a
/// payout receipt when it moves the chain's pinned USDC
/// into the provisioned wallet of a project with a Whop
/// connection. A `removed` (reorged-out) transfer deletes
/// the receipt it recorded: a receipt states what is
/// on-chain now. Insert is idempotent on the transfer's
/// (tx_hash, log_index) pair, so a rescan records once.
pub async fn record_payout_receipt(
    db: &NodeDb,
    registry: &Mutex<WalletRegistry>,
    chain_id: i64,
    transfer: &ParsedTransferLog,
) -> Result<(), sqlx::Error> {
    let Some(pin) = base_usdc_pin(chain_id) else {
        return Ok(());
    };
    if !transfer.token_address.eq_ignore_ascii_case(pin) {
        return Ok(());
    }
    let project_id = {
        let Ok(guard) = registry.lock() else {
            return Ok(());
        };
        payout_project(&guard, &transfer.to_address)
    };
    let Some(project_id) = project_id else {
        return Ok(());
    };
    // Any connection status: receipts keep recording after
    // a disconnect, because the money still lands in the
    // merchant's wallet.
    let Some(connection) = db.get_whop_connection_for_project(project_id).await? else {
        return Ok(());
    };
    if transfer.removed {
        db.delete_payout_receipt(&transfer.tx_hash, transfer.log_index)
            .await?;
        return Ok(());
    }
    // USDC minor units on-chain fit an i64 by construction
    // of the asset's supply; an amount that did not fit
    // could not be the pinned token's real transfer and is
    // never guessed at.
    let Some(amount_minor) = i64::try_from(transfer.amount).ok() else {
        return Ok(());
    };
    db.insert_payout_receipt(&WhopPayoutReceiptInsert {
        connection_id: connection.id,
        project_id,
        tenant_id: connection.tenant_id,
        tx_hash: transfer.tx_hash.clone(),
        log_index: transfer.log_index,
        amount_minor,
        from_address: transfer.from_address.clone(),
        to_address: transfer.to_address.clone(),
    })
    .await?;
    Ok(())
}
