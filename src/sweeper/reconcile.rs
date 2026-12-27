//! Safe reconciliation for stuck `submitted` / `submission_unknown`
//! sweep batches (C8.E4, 2026-12-27 faucet-cycle defects).
//!
//! Two transitions, both proof-gated, neither manual:
//! - Requeue: the recorded tx is unknown on chain (or none was recorded)
//!   AND every deposit still holds at least its gross amount. Payments
//!   unlock for a fresh batch. Even if the unseen tx later lands, the
//!   factory only ever splits the actual deposit balance once, so a
//!   second sweep of a drained deposit sweeps nothing and this batch
//!   then reconciles as externally swept instead of double-paying.
//! - Confirm external: every deposit balance is zero AND a factory
//!   `Swept(forwarder, ...)` log proves each deposit was swept for at
//!   least its gross amount in the batch token. Anyone may call
//!   `sweepMany()`; destinations and splits cannot change, so an
//!   external sweep is a completed sweep, not an error.
//! Anything else (pending tx, partial balance, zero without event,
//! unreadable RPC) keeps payments locked exactly as before.

use serde_json::{json, Value};
use sweeproute_core::evm::{keccak256, parse_address};
use uuid::Uuid;

use crate::db::{NodeDb, SweepBatchRecord};
use crate::rpc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxPresence {
    NoTxRecorded,
    NotFound,
    Pending,
    Landed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositProof {
    pub gross: u128,
    pub balance: u128,
    pub swept_tx_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileAction {
    KeepLocked,
    Requeue,
    ConfirmExternal { tx_hashes: Vec<String> },
}

pub fn decide_reconcile(presence: TxPresence, deposits: &[DepositProof]) -> ReconcileAction {
    if deposits.is_empty() || deposits.iter().any(|d| d.gross == 0) {
        return ReconcileAction::KeepLocked;
    }
    if deposits
        .iter()
        .all(|d| d.balance == 0 && d.swept_tx_hash.is_some())
    {
        let mut tx_hashes: Vec<String> = Vec::new();
        for d in deposits {
            if let Some(hash) = &d.swept_tx_hash {
                if !tx_hashes.contains(hash) {
                    tx_hashes.push(hash.clone());
                }
            }
        }
        return ReconcileAction::ConfirmExternal { tx_hashes };
    }
    if matches!(presence, TxPresence::NoTxRecorded | TxPresence::NotFound)
        && deposits.iter().all(|d| d.balance >= d.gross)
    {
        return ReconcileAction::Requeue;
    }
    ReconcileAction::KeepLocked
}

pub fn swept_topic() -> String {
    format!(
        "0x{}",
        hex::encode(keccak256(
            b"Swept(address,address,address,bytes32,address,uint256,uint256,uint256,uint256)"
        ))
    )
}

fn topic_address(topic: &str) -> Option<String> {
    let clean = topic.trim().strip_prefix("0x")?;
    if clean.len() != 64 || !clean[..24].chars().all(|c| c == '0') {
        return None;
    }
    Some(format!("0x{}", clean[24..].to_lowercase()))
}

/// A `Swept` log proves this deposit only when factory, forwarder topic,
/// token word and gross word all bind to the batch item. Returns the
/// sweeping tx hash.
pub fn parse_swept_log(
    log: &Value,
    factory: &str,
    deposit: &str,
    token: &str,
    gross: u128,
) -> Option<String> {
    if log.get("removed").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    if !log
        .get("address")
        .and_then(Value::as_str)
        .is_some_and(|a| a.eq_ignore_ascii_case(factory))
    {
        return None;
    }
    let topics = log.get("topics")?.as_array()?;
    if topics.len() < 4
        || !topics[0]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case(&swept_topic()))
    {
        return None;
    }
    if topic_address(topics[1].as_str()?)?.as_str() != deposit.to_lowercase() {
        return None;
    }
    let data = log.get("data")?.as_str()?.strip_prefix("0x")?;
    if data.len() != 6 * 64 {
        return None;
    }
    // Data words: orderId, token, grossAmount, platformFee, operatorFee, net.
    if topic_address(&format!("0x{}", &data[64..128]))?.as_str() != token.to_lowercase() {
        return None;
    }
    let swept_gross = crate::watcher::parse_hex_u128(&format!("0x{}", &data[128..192])).ok()?;
    if swept_gross < gross {
        return None;
    }
    let tx_hash = log.get("transactionHash")?.as_str()?.to_lowercase();
    sweeproute_core::evm::parse_bytes32(&tx_hash).ok()?;
    Some(tx_hash)
}

fn balance_of_calldata(deposit: &str) -> Result<String, String> {
    let addr = parse_address(deposit).map_err(|e| e.to_string())?;
    let selector = keccak256(b"balanceOf(address)");
    let mut buf = Vec::with_capacity(36);
    buf.extend_from_slice(&selector[..4]);
    buf.extend_from_slice(&[0u8; 12]);
    buf.extend_from_slice(addr.as_slice());
    Ok(format!("0x{}", hex::encode(buf)))
}

async fn tx_presence(
    http: &reqwest::Client,
    rpc_urls: &[String],
    chain_id: u64,
    tx_hash: Option<&str>,
) -> TxPresence {
    let Some(tx_hash) = tx_hash.map(str::trim).filter(|s| !s.is_empty()) else {
        return TxPresence::NoTxRecorded;
    };
    match rpc::call(
        http,
        rpc_urls,
        Some(chain_id),
        "eth_getTransactionByHash",
        json!([tx_hash]),
    )
    .await
    {
        Ok(Value::Null) => TxPresence::NotFound,
        Ok(tx) if tx.get("blockNumber").is_some_and(Value::is_null) => TxPresence::Pending,
        Ok(_) => TxPresence::Landed,
        Err(_) => TxPresence::Unknown,
    }
}

/// Search factory `Swept` logs for one deposit, newest chunk first,
/// bounded by `lookback_blocks` and confirmation depth.
#[allow(clippy::too_many_arguments)]
async fn find_swept_tx(
    http: &reqwest::Client,
    rpc_urls: &[String],
    chain_id: u64,
    factory: &str,
    deposit: &str,
    token: &str,
    gross: u128,
    latest_block: u64,
    confirmations: u64,
    lookback_blocks: u64,
) -> Result<Option<String>, String> {
    let Some(to_block) = latest_block.checked_sub(confirmations.saturating_sub(1)) else {
        return Ok(None);
    };
    let floor = to_block.saturating_sub(lookback_blocks);
    let mut chunk_to = to_block;
    loop {
        let chunk_from = chunk_to.saturating_sub(8_999).max(floor);
        let logs = rpc::call(
            http,
            rpc_urls,
            Some(chain_id),
            "eth_getLogs",
            json!([{
                "address": factory,
                "topics": [swept_topic(), crate::watcher::address_to_topic(deposit)],
                "fromBlock": format!("0x{chunk_from:x}"),
                "toBlock": format!("0x{chunk_to:x}"),
            }]),
        )
        .await
        .map_err(|e| e.to_string())?;
        if let Some(logs) = logs.as_array() {
            for log in logs {
                if let Some(hash) = parse_swept_log(log, factory, deposit, token, gross) {
                    return Ok(Some(hash));
                }
            }
        }
        if chunk_from <= floor {
            return Ok(None);
        }
        chunk_to = chunk_from - 1;
    }
}

/// Gather on-chain proof for one stuck batch and apply the transition.
/// Errors and `KeepLocked` leave the batch untouched.
pub async fn reconcile_batch(
    db: &NodeDb,
    http: &reqwest::Client,
    rpc_cfg: &crate::watcher::ChainRpcConfig,
    tenant_id: Uuid,
    batch: &SweepBatchRecord,
) -> Result<ReconcileAction, String> {
    let factory = batch
        .factory_address
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or("batch missing factory_address")?;
    let chain_id = batch.chain_id as u64;
    let items = db
        .list_sweep_deposit_rows(batch.id)
        .await
        .map_err(|e| e.to_string())?;
    if items.is_empty() {
        return Ok(ReconcileAction::KeepLocked);
    }
    let presence = tx_presence(http, &rpc_cfg.rpc_urls, chain_id, batch.tx_hash.as_deref()).await;
    if matches!(presence, TxPresence::Unknown) {
        return Ok(ReconcileAction::KeepLocked);
    }
    let latest = rpc::call(
        http,
        &rpc_cfg.rpc_urls,
        Some(chain_id),
        "eth_blockNumber",
        json!([]),
    )
    .await
    .map_err(|e| e.to_string())?;
    let latest_block = crate::watcher::parse_hex_u64(latest.as_str().unwrap_or("0x0"))?;
    let lookback: u64 = crate::env_number_or("SWEEP_RECONCILE_LOOKBACK_BLOCKS", 50_000)
        .clamp(1_000, 500_000);

    let mut proofs = Vec::with_capacity(items.len());
    for item in &items {
        let gross: u128 = item
            .gross_amount
            .parse()
            .map_err(|_| format!("invalid gross_amount {}", item.gross_amount))?;
        let result = rpc::call(
            http,
            &rpc_cfg.rpc_urls,
            Some(chain_id),
            "eth_call",
            json!([{
                "to": item.token_address,
                "data": balance_of_calldata(&item.deposit_address)?,
            }, "latest"]),
        )
        .await
        .map_err(|e| e.to_string())?;
        let balance = crate::watcher::parse_hex_u128(result.as_str().unwrap_or("0x0"))?;
        let swept_tx_hash = if balance == 0 {
            find_swept_tx(
                http,
                &rpc_cfg.rpc_urls,
                chain_id,
                factory,
                &item.deposit_address,
                &item.token_address,
                gross,
                latest_block,
                rpc_cfg.confirmations,
                lookback,
            )
            .await?
        } else {
            None
        };
        proofs.push(DepositProof {
            gross,
            balance,
            swept_tx_hash,
        });
    }

    let action = decide_reconcile(presence, &proofs);
    match &action {
        ReconcileAction::Requeue => {
            let reason = "reconciled: recorded sweep tx unknown on chain and every deposit still holds its gross amount; payments unlocked for a fresh batch";
            db.requeue_unlanded_batch(tenant_id, batch.id, reason)
                .await
                .map_err(|e| e.to_string())?;
        }
        ReconcileAction::ConfirmExternal { tx_hashes } => {
            db.confirm_external_sweep(tenant_id, batch.id, tx_hashes)
                .await
                .map_err(|e| e.to_string())?;
        }
        ReconcileAction::KeepLocked => {}
    }
    Ok(action)
}
