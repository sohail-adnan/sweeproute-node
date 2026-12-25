//! EVM chain deposit watcher for Base USDC & BSC Binance-Peg USDT.
//! Verifies `eth_chainId`, handles reorg `removed: true` logs, stores immutable
//! `deposit_events` rows, and computes real block-based confirmations (never per-poll!).

use std::{collections::HashMap, time::Duration};

use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::{create2::parse_bytes32, db::NodeDb};

pub const ERC20_TRANSFER_TOPIC: &str =
    "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";

#[derive(Debug, Clone)]
pub struct ChainRpcConfig {
    pub chain_id: u64,
    pub rpc_url: String,
    pub confirmations: u64,
    pub max_block_span: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatcherChainStatus {
    pub chain_id: u64,
    pub rpc_configured: bool,
    pub confirmations_required: u64,
    pub last_processed_block: i64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTransferLog {
    pub token_address: String,
    pub to_address: String,
    pub amount: u128,
    pub tx_hash: String,
    pub log_index: i32,
    pub block_number: u64,
    pub removed: bool,
}

pub fn parse_hex_u64(s: &str) -> Result<u64, String> {
    let h = s.trim().strip_prefix("0x").or_else(|| s.trim().strip_prefix("0X")).unwrap_or(s.trim());
    if h.is_empty() { return Ok(0); }
    u64::from_str_radix(h, 16).map_err(|e| format!("invalid hex u64 '{s}': {e}"))
}

pub fn parse_hex_u128(s: &str) -> Result<u128, String> {
    let h = s.trim().strip_prefix("0x").or_else(|| s.trim().strip_prefix("0X")).unwrap_or(s.trim());
    let trimmed = h.trim_start_matches('0');
    if trimmed.is_empty() { return Ok(0); }
    if trimmed.len() > 32 { return Err(format!("uint256 overflows u128: {s}")); }
    u128::from_str_radix(trimmed, 16).map_err(|e| format!("invalid hex u128 '{s}': {e}"))
}

pub fn address_to_topic(addr_hex: &str) -> String {
    let clean = addr_hex
        .trim()
        .strip_prefix("0x")
        .or_else(|| addr_hex.trim().strip_prefix("0X"))
        .unwrap_or(addr_hex.trim())
        .to_lowercase();
    format!("0x{:0>64}", clean)
}

pub fn parse_transfer_log(log: &Value) -> Option<ParsedTransferLog> {
    let topics = log.get("topics")?.as_array()?;
    if topics.len() < 3 { return None; }
    if topics[0].as_str()?.to_lowercase() != ERC20_TRANSFER_TOPIC { return None; }

    let to_bytes = parse_bytes32(topics[2].as_str()?).ok()?;
    let to_address = format!("0x{}", hex::encode(&to_bytes[12..32]));
    let token_address = log.get("address")?.as_str()?.to_lowercase();
    let amount = parse_hex_u128(log.get("data")?.as_str()?).ok()?;
    let tx_hash = log.get("transactionHash")?.as_str()?.to_lowercase();
    let log_index = parse_hex_u64(log.get("logIndex")?.as_str()?).ok()? as i32;
    let block_number = parse_hex_u64(log.get("blockNumber")?.as_str()?).ok()?;
    let removed = log.get("removed").and_then(Value::as_bool).unwrap_or(false);

    Some(ParsedTransferLog {
        token_address,
        to_address,
        amount,
        tx_hash,
        log_index,
        block_number,
        removed,
    })
}

pub fn next_payment_status(
    received: u128,
    expected: u128,
    confirmations: u64,
    required_confirmations: u64,
) -> &'static str {
    if received == 0 {
        "pending"
    } else if received < expected {
        "scanning"
    } else if confirmations < required_confirmations {
        "confirming"
    } else {
        "complete"
    }
}

pub fn load_chain_rpcs() -> HashMap<u64, ChainRpcConfig> {
    let mut map = HashMap::new();
    for (chain_id, url_var, conf_var, default_conf) in [
        (8453u64, "BASE_RPC_URL", "BASE_CONFIRMATIONS", 6u64),
        (84532u64, "BASE_SEPOLIA_RPC_URL", "BASE_SEPOLIA_CONFIRMATIONS", 2u64),
        (56u64, "BSC_RPC_URL", "BSC_CONFIRMATIONS", 12u64),
        (97u64, "BSC_TESTNET_RPC_URL", "BSC_TESTNET_CONFIRMATIONS", 3u64),
    ] {
        if let Ok(url) = std::env::var(url_var) {
            let trimmed = url.trim().to_string();
            if !trimmed.is_empty() {
                let confirmations = std::env::var(conf_var)
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(default_conf)
                    .max(1);
                map.insert(
                    chain_id,
                    ChainRpcConfig {
                        chain_id,
                        rpc_url: trimmed,
                        confirmations,
                        max_block_span: 1000,
                    },
                );
            }
        }
    }
    map
}

async fn rpc_call(http: &reqwest::Client, url: &str, method: &str, params: Value) -> Result<Value, String> {
    let resp = http
        .post(url)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
        .send()
        .await
        .map_err(|e| format!("RPC transport error ({method}): {e}"))?;
    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("RPC JSON decode error ({method}): {e}"))?;
    if let Some(err) = val.get("error") {
        return Err(format!("RPC error ({method}): {err}"));
    }
    val.get("result").cloned().ok_or_else(|| format!("RPC missing result ({method})"))
}

pub async fn run_watcher_loop(
    db: NodeDb,
    rpcs: HashMap<u64, ChainRpcConfig>,
    mut shutdown: watch::Receiver<bool>,
) {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(4)
        .build()
        .expect("watcher http client");

    let poll_secs: u64 = std::env::var("WATCHER_POLL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10)
        .clamp(3, 300);

    info!(chains = rpcs.len(), poll_secs, "deposit watcher worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(poll_secs));
    let mut cursors: HashMap<u64, usize> = HashMap::new();

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if let Err(e) = db.expire_stale_payments().await {
                    warn!("failed expiring stale payments: {e}");
                }
                for cfg in rpcs.values() {
                    let cursor = cursors.entry(cfg.chain_id).or_insert(0);
                    if let Err(e) = sync_chain_once(&db, &http, cfg, cursor).await {
                        warn!(chain_id = cfg.chain_id, error = %e, "watcher cycle error");
                        let _ = db.record_chain_error(cfg.chain_id as i64, &e).await;
                    }
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("deposit watcher worker stopped");
                    break;
                }
            }
        }
    }
}

async fn sync_chain_once(
    db: &NodeDb,
    http: &reqwest::Client,
    cfg: &ChainRpcConfig,
    cursor: &mut usize,
) -> Result<(), String> {
    // Verify RPC actually serves the expected chainId before trusting any log.
    let chain_hex = rpc_call(http, &cfg.rpc_url, "eth_chainId", json!([])).await?;
    let got_chain = parse_hex_u64(chain_hex.as_str().unwrap_or("0x0"))?;
    if got_chain != cfg.chain_id {
        return Err(format!("RPC chainId mismatch: expected {}, got {}", cfg.chain_id, got_chain));
    }

    let latest_hex = rpc_call(http, &cfg.rpc_url, "eth_blockNumber", json!([])).await?;
    let latest_block = parse_hex_u64(latest_hex.as_str().unwrap_or("0x0"))?;

    let last_block = db.get_last_processed_block(cfg.chain_id as i64).await.map_err(|e| e.to_string())? as u64;
    // Re-scan a small overlap window on each poll to catch reorg `removed: true` and vanished logs.
    let overlap = cfg.confirmations.min(20);
    let from_block = if last_block == 0 {
        latest_block.saturating_sub(overlap.max(5))
    } else {
        last_block.saturating_sub(overlap)
    };

    if from_block <= latest_block {
        let to_block = latest_block.min(from_block.saturating_add(cfg.max_block_span));
        let watched = db.list_watched_addresses(cfg.chain_id as i64).await.map_err(|e| e.to_string())?;
        let addrs: Vec<&str> = watched.iter().map(|w| w.deposit_address.as_str()).collect();
        // Rotate starting offset fairly per tick, and scan every chunk before advancing last_processed_block.
        let batch_size = 100usize;
        let ordered = rotate_watched_fair(&addrs, *cursor, addrs.len());
        if !addrs.is_empty() {
            *cursor = (*cursor + batch_size.min(addrs.len())) % addrs.len();
        }

        for selected in ordered.chunks(batch_size) {
            let selected_owned: Vec<String> = selected.iter().map(|s| (*s).to_string()).collect();
            let addr_topics: Vec<String> = selected.iter().map(|a| address_to_topic(a)).collect();
            let filter = json!([{
                "fromBlock": format!("0x{from_block:x}"),
                "toBlock": format!("0x{to_block:x}"),
                "topics": [ERC20_TRANSFER_TOPIC, Value::Null, addr_topics]
            }]);
            let logs = rpc_call(http, &cfg.rpc_url, "eth_getLogs", filter).await?;
            let mut seen_active: Vec<(String, i32)> = Vec::new();
            if let Some(arr) = logs.as_array() {
                for raw in arr {
                    if let Some(tx) = parse_transfer_log(raw) {
                        if !tx.removed {
                            seen_active.push((tx.tx_hash.clone(), tx.log_index));
                        }
                        let _ = db
                            .apply_deposit_event(
                                cfg.chain_id as i64,
                                &tx.to_address,
                                &tx.token_address,
                                tx.amount,
                                &tx.tx_hash,
                                tx.log_index,
                                tx.block_number as i64,
                                tx.removed,
                                latest_block as i64,
                                cfg.confirmations,
                            )
                            .await;
                    }
                }
            }

            // Reorg-absence reconciliation: any active event recorded in [from_block, to_block]
            // for this queried batch that vanished from canonical eth_getLogs is marked removed.
            if let Ok(recorded_full) = db
                .list_active_events_in_window(
                    cfg.chain_id as i64,
                    from_block as i64,
                    to_block as i64,
                    &selected_owned,
                )
                .await
            {
                let recorded_keys: Vec<(String, i32, u64)> = recorded_full
                    .iter()
                    .map(|(tx, idx, blk, _, _, _)| (tx.clone(), *idx, *blk))
                    .collect();
                for (abs_tx, abs_idx) in find_absent_events_in_window(&recorded_keys, &seen_active, from_block, to_block) {
                    if let Some((_, _, blk, to_addr, tok_addr, amt)) = recorded_full
                        .iter()
                        .find(|(tx, idx, _, _, _, _)| tx == &abs_tx && *idx == abs_idx)
                    {
                        let _ = db
                            .apply_deposit_event(
                                cfg.chain_id as i64,
                                to_addr,
                                tok_addr,
                                *amt,
                                &abs_tx,
                                abs_idx,
                                *blk as i64,
                                true,
                                latest_block as i64,
                                cfg.confirmations,
                            )
                            .await;
                    }
                }
            }
        }

        // Compute real block-based confirmations against `latest_block` (never per-poll!).
        let _ = db
            .reconcile_confirmations_by_block(cfg.chain_id as i64, latest_block as i64, cfg.confirmations as i64)
            .await;

        db.set_last_processed_block(cfg.chain_id as i64, to_block as i64)
            .await
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_erc20_transfer_and_reorg_flag() {
        let log = json!({
            "address": "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913",
            "topics": [
                ERC20_TRANSFER_TOPIC,
                "0x0000000000000000000000001111111111111111111111111111111111111111",
                "0x0000000000000000000000002222222222222222222222222222222222222222"
            ],
            "data": "0x0000000000000000000000000000000000000000000000000000000002faf080",
            "transactionHash": "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "logIndex": "0x3",
            "blockNumber": "0x100",
            "removed": true
        });
        let parsed = parse_transfer_log(&log).unwrap();
        assert_eq!(parsed.amount, 50_000_000);
        assert!(parsed.removed);
        assert_eq!(parsed.block_number, 256);
    }

    #[test]
    fn computes_status_transitions() {
        assert_eq!(next_payment_status(0, 100, 10, 6), "pending");
        assert_eq!(next_payment_status(50, 100, 10, 6), "scanning");
        assert_eq!(next_payment_status(100, 100, 5, 6), "confirming");
        assert_eq!(next_payment_status(100, 100, 6, 6), "complete");
    }

    #[test]
    fn test_reorg_absence_reconciles() {
        let recorded = vec![
            ("0xaaa".to_string(), 0i32, 100u64),
            ("0xbbb".to_string(), 1i32, 102u64),
        ];
        let seen = vec![("0xaaa".to_string(), 0i32)];
        let dropped = find_absent_events_in_window(&recorded, &seen, 95, 105);
        assert_eq!(dropped, vec![("0xbbb".to_string(), 1i32)]);
    }

    #[test]
    fn test_watcher_no_starvation() {
        let addrs = vec!["a", "b", "c", "d", "e"];
        let c1 = rotate_watched_fair(&addrs, 0, 2);
        let c2 = rotate_watched_fair(&addrs, 2, 2);
        let c3 = rotate_watched_fair(&addrs, 4, 2);
        assert_eq!(c1, vec!["a", "b"]);
        assert_eq!(c2, vec!["c", "d"]);
        assert_eq!(c3, vec!["e", "a"]);
    }
}

/// Identifies deposit events previously recorded inside `[from_block, to_block]` that disappeared
/// from the canonical `eth_getLogs` response (reorg absence), so they can be marked `removed = true`.
pub fn find_absent_events_in_window(
    recorded: &[(String, i32, u64)],
    seen: &[(String, i32)],
    from_block: u64,
    to_block: u64,
) -> Vec<(String, i32)> {
    recorded
        .iter()
        .filter(|(tx, idx, blk)| {
            *blk >= from_block
                && *blk <= to_block
                && !seen.iter().any(|(stx, sidx)| stx.eq_ignore_ascii_case(tx) && sidx == idx)
        })
        .map(|(tx, idx, _)| (tx.clone(), *idx))
        .collect()
}

/// Round-robin slice helper ensuring due watched addresses never starve behind not-due ones.
pub fn rotate_watched_fair<T: Copy>(items: &[T], cursor: usize, batch_size: usize) -> Vec<T> {
    if items.is_empty() || batch_size == 0 {
        return Vec::new();
    }
    let len = items.len();
    let take = batch_size.min(len);
    (0..take).map(|i| items[(cursor + i) % len]).collect()
}
