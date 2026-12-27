//! EVM chain deposit watcher for Base USDC & BSC Binance-Peg USDT.
//! Verifies `eth_chainId`, handles reorg `removed: true` logs, stores immutable
//! `deposit_events` rows, and computes real block-based confirmations (never per-poll!).

use std::{collections::HashMap, time::Duration};

use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tracing::{info, warn};

use sweeproute_core::evm::parse_bytes32;

use crate::db::NodeDb;
use crate::rpc::{self, RpcError};

pub use crate::rpc::{parse_hex_u128, parse_hex_u64};

pub const ERC20_TRANSFER_TOPIC: &str =
    "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";

#[derive(Debug, Clone)]
pub struct ChainRpcConfig {
    pub chain_id: u64,
    pub rpc_urls: Vec<String>,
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
    pub integrity_verified: bool,
    pub integrity_error: Option<String>,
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

pub fn address_to_topic(addr_hex: &str) -> String {
    let clean = addr_hex
        .trim()
        .strip_prefix("0x")
        .or_else(|| addr_hex.trim().strip_prefix("0X"))
        .unwrap_or(addr_hex.trim())
        .to_lowercase();
    format!("0x{clean:0>64}")
}

pub fn parse_transfer_log(log: &Value) -> Option<ParsedTransferLog> {
    let topics = log.get("topics")?.as_array()?;
    if topics.len() < 3 {
        return None;
    }
    if topics[0].as_str()?.to_lowercase() != ERC20_TRANSFER_TOPIC {
        return None;
    }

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
        (
            84532u64,
            "BASE_SEPOLIA_RPC_URL",
            "BASE_SEPOLIA_CONFIRMATIONS",
            2u64,
        ),
        (56u64, "BSC_RPC_URL", "BSC_CONFIRMATIONS", 12u64),
        (
            97u64,
            "BSC_TESTNET_RPC_URL",
            "BSC_TESTNET_CONFIRMATIONS",
            3u64,
        ),
    ] {
        // RPC URLs may embed API keys: `<VAR>_REF=secret://file/...`
        // (or a reference value) resolves through the encrypted secret
        // provider. A reference that cannot be resolved fails closed
        // for that chain: no RPC, integrity unproven, invoices blocked.
        let raw_urls = match crate::secrets::env_secret_or_plain(url_var) {
            Ok(value) => value,
            Err(error) => {
                warn!(chain_id, error = %error, "RPC secret reference unresolved; chain disabled (fail-closed)");
                None
            }
        };
        if let Some(raw_urls) = raw_urls {
            let rpc_urls = rpc::parse_rpc_urls(&raw_urls);
            if !rpc_urls.is_empty() {
                let confirmations = crate::env_number_or(conf_var, default_conf).max(1);
                map.insert(
                    chain_id,
                    ChainRpcConfig {
                        chain_id,
                        rpc_urls,
                        confirmations,
                        max_block_span: 1000,
                    },
                );
            }
        }
    }
    map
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

    let poll_secs: u64 = crate::env_number_or("WATCHER_POLL_SECS", 10).clamp(3, 300);

    info!(
        chains = rpcs.len(),
        poll_secs, "deposit watcher worker started"
    );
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

const MAX_CATCHUP_SPANS: usize = 20;
const WATCH_PAGE_SIZE: i64 = 500;
const LOG_ADDR_CHUNK_SIZE: usize = 100;

/// Computes the next `[from_block, to_block]` scan window, honoring initial lookback or start-block override.
pub fn compute_sync_window(
    last_block: u64,
    latest_block: u64,
    overlap: u64,
    initial_lookback: u64,
    max_span: u64,
    start_block_override: Option<u64>,
) -> Option<(u64, u64)> {
    let span = max_span.max(1);
    let effective_overlap = overlap.min(span.saturating_sub(1));
    let from_block = if last_block == 0 {
        start_block_override
            .unwrap_or_else(|| latest_block.saturating_sub(initial_lookback.max(overlap.max(5))))
    } else {
        last_block.saturating_sub(effective_overlap)
    };
    if from_block > latest_block {
        return None;
    }
    let to_block = latest_block.min(from_block.saturating_add(span));
    Some((from_block, to_block))
}

/// One failed `eth_getLogs` chunk. The availability flag lets a whole
/// watcher cycle fail over to the next endpoint only on outages (C27).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogChunkError {
    pub message: String,
    pub availability: bool,
}

/// Scans `eth_getLogs` across address chunks while isolating any failing chunk so healthy chunks still execute.
pub async fn fetch_logs_chunks_isolated(
    http: &reqwest::Client,
    rpc_url: &str,
    from_block: u64,
    to_block: u64,
    ordered_addrs: &[String],
    chunk_size: usize,
) -> (
    Vec<(Vec<String>, Vec<ParsedTransferLog>)>,
    Vec<LogChunkError>,
) {
    let mut ok_chunks = Vec::new();
    let mut errors = Vec::new();
    for selected in ordered_addrs.chunks(chunk_size.max(1)) {
        let selected_owned: Vec<String> = selected.to_vec();
        let addr_topics: Vec<String> = selected_owned.iter().map(|a| address_to_topic(a)).collect();
        let filter = json!([{
            "fromBlock": format!("0x{from_block:x}"),
            "toBlock": format!("0x{to_block:x}"),
            "topics": [ERC20_TRANSFER_TOPIC, Value::Null, addr_topics]
        }]);
        match rpc::call_single(http, rpc_url, "eth_getLogs", filter).await {
            Ok(logs) => {
                let Some(arr) = logs.as_array() else {
                    errors.push(LogChunkError {
                        message: format!(
                            "eth_getLogs chunk [{from_block}..{to_block}] ({} addrs): result is not an array",
                            selected_owned.len()
                        ),
                        availability: false,
                    });
                    continue;
                };
                let mut parsed = Vec::with_capacity(arr.len());
                let mut malformed = false;
                for raw in arr {
                    let is_transfer = raw
                        .get("topics")
                        .and_then(Value::as_array)
                        .and_then(|topics| topics.first())
                        .and_then(Value::as_str)
                        .is_none_or(|topic| topic.eq_ignore_ascii_case(ERC20_TRANSFER_TOPIC));
                    if !is_transfer {
                        continue;
                    }
                    if let Some(tx) = parse_transfer_log(raw) {
                        parsed.push(tx);
                    } else {
                        malformed = true;
                        break;
                    }
                }
                if malformed {
                    errors.push(LogChunkError {
                        message: format!(
                            "eth_getLogs chunk [{from_block}..{to_block}] ({} addrs): malformed transfer log",
                            selected_owned.len()
                        ),
                        availability: false,
                    });
                } else {
                    ok_chunks.push((selected_owned, parsed));
                }
            }
            Err(e) => {
                errors.push(LogChunkError {
                    message: format!(
                        "eth_getLogs chunk [{from_block}..{to_block}] ({} addrs): {e}",
                        selected_owned.len()
                    ),
                    availability: e.is_availability(),
                });
            }
        }
    }
    (ok_chunks, errors)
}

async fn load_all_watched_addresses(db: &NodeDb, chain_id: i64) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let page = db
            .list_watched_addresses_page(chain_id, after.as_deref(), WATCH_PAGE_SIZE)
            .await
            .map_err(|e| format!("list_watched_addresses_page failed: {e}"))?;
        if page.is_empty() {
            break;
        }
        let fetched = page.len();
        after = page.last().map(|w| w.deposit_address.clone());
        out.extend(page.into_iter().map(|w| w.deposit_address));
        if (fetched as i64) < WATCH_PAGE_SIZE {
            break;
        }
    }
    Ok(out)
}

/// Watcher cycle failure split for outage-only failover (C27.E3).
enum SyncError {
    Availability(String),
    Other(String),
}

impl From<String> for SyncError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<RpcError> for SyncError {
    fn from(error: RpcError) -> Self {
        if error.is_availability() {
            Self::Availability(error.to_string())
        } else {
            Self::Other(error.to_string())
        }
    }
}

/// One watcher cycle pinned to a single endpoint. The whole cycle is
/// retried on the next configured endpoint only when it failed on
/// availability, so answers from two endpoints never mix in one cycle
/// and a semantic answer is never shopped for a different one (C27.E3).
/// Replaying a cycle is safe: deposit events are unique in the database
/// and confirmation reconciliation is idempotent.
async fn sync_chain_once(
    db: &NodeDb,
    http: &reqwest::Client,
    cfg: &ChainRpcConfig,
    cursor: &mut usize,
) -> Result<(), String> {
    let mut last_error = "RPC not configured for watcher".to_string();
    for (index, rpc_url) in cfg.rpc_urls.iter().enumerate() {
        let mut cycle_cursor = *cursor;
        match sync_chain_once_on_endpoint(db, http, cfg, rpc_url, &mut cycle_cursor).await {
            Ok(()) => {
                *cursor = cycle_cursor;
                return Ok(());
            }
            Err(SyncError::Availability(message)) if index + 1 < cfg.rpc_urls.len() => {
                warn!(
                    chain_id = cfg.chain_id,
                    error = %message,
                    "watcher RPC unavailable; failing over to next endpoint"
                );
                last_error = message;
            }
            Err(SyncError::Availability(message) | SyncError::Other(message)) => {
                return Err(message);
            }
        }
    }
    Err(last_error)
}

async fn sync_chain_once_on_endpoint(
    db: &NodeDb,
    http: &reqwest::Client,
    cfg: &ChainRpcConfig,
    rpc_url: &str,
    cursor: &mut usize,
) -> Result<(), SyncError> {
    // Verify RPC actually serves the expected chainId before trusting any log.
    rpc::verify_chain_id_single(http, rpc_url, cfg.chain_id).await?;

    let latest_hex = rpc::call_single(http, rpc_url, "eth_blockNumber", json!([])).await?;
    let latest_block = parse_hex_u64(latest_hex.as_str().unwrap_or("0x0"))?;

    let initial_lookback: u64 = crate::env_number_or("WATCHER_INITIAL_LOOKBACK_BLOCKS", 2000);
    let start_block_override: Option<u64> =
        std::env::var(format!("WATCHER_START_BLOCK_{}", cfg.chain_id))
            .ok()
            .and_then(|v| v.parse().ok());
    let overlap = cfg.confirmations.max(20);

    let addrs = load_all_watched_addresses(db, cfg.chain_id as i64).await?;
    let (addr_refs, next_cursor) = rotate_watched_addresses(&addrs, *cursor, LOG_ADDR_CHUNK_SIZE);
    *cursor = next_cursor;

    let mut next_from_override: Option<u64> = None;
    for _ in 0..MAX_CATCHUP_SPANS {
        let Some((from_block, to_block)) = (if let Some(nf) = next_from_override {
            if nf > latest_block {
                None
            } else {
                Some((
                    nf,
                    latest_block.min(nf.saturating_add(cfg.max_block_span.max(1))),
                ))
            }
        } else {
            let last_block = db
                .get_last_processed_block(cfg.chain_id as i64)
                .await
                .map_err(|e| format!("get_last_processed_block failed: {e}"))?
                as u64;
            compute_sync_window(
                last_block,
                latest_block,
                overlap,
                initial_lookback,
                cfg.max_block_span,
                start_block_override,
            )
        }) else {
            break;
        };

        let mut span_errors: Vec<LogChunkError> = Vec::new();
        // C11.E6: stream chunk by chunk. Each 100-address chunk is
        // fetched, applied and absence-reconciled before the next chunk
        // is fetched, so a paid invoice in an early chunk is never
        // trapped behind a full large-backlog scan.
        for addr_chunk in addr_refs.chunks(LOG_ADDR_CHUNK_SIZE) {
            let (ok_chunks, chunk_errs) = fetch_logs_chunks_isolated(
                http,
                rpc_url,
                from_block,
                to_block,
                addr_chunk,
                LOG_ADDR_CHUNK_SIZE,
            )
            .await;
            span_errors.extend(chunk_errs);

            for (selected_owned, parsed_logs) in ok_chunks {
                let mut seen_active: Vec<(String, i32)> = Vec::new();
                for tx in parsed_logs {
                    if !tx.removed {
                        seen_active.push((tx.tx_hash.clone(), tx.log_index));
                    }
                    // Never swallow DB errors — propagate so last_processed_block does NOT advance.
                    db.apply_deposit_event(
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
                    .await
                    .map_err(|e| format!("apply_deposit_event failed: {e}"))?;
                }

                // Reorg-absence reconciliation: active events recorded in [from_block, to_block]
                // that vanished from canonical eth_getLogs are marked removed (including complete payments).
                let recorded_full = db
                    .list_active_events_in_window(
                        cfg.chain_id as i64,
                        from_block as i64,
                        to_block as i64,
                        &selected_owned,
                    )
                    .await
                    .map_err(|e| format!("list_active_events_in_window failed: {e}"))?;
                let recorded_keys: Vec<(String, i32, u64)> = recorded_full
                    .iter()
                    .map(|(tx, idx, blk, _, _, _)| (tx.clone(), *idx, *blk))
                    .collect();
                for (abs_tx, abs_idx) in
                    find_absent_events_in_window(&recorded_keys, &seen_active, from_block, to_block)
                {
                    if let Some((_, _, blk, to_addr, tok_addr, amt)) = recorded_full
                        .iter()
                        .find(|(tx, idx, _, _, _, _)| tx == &abs_tx && *idx == abs_idx)
                    {
                        db.apply_deposit_event(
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
                        .await
                        .map_err(|e| format!("reorg apply_deposit_event failed: {e}"))?;
                    }
                }
            }
        }

        // Compute real block-based confirmations against `latest_block` (never swallow DB error!).
        db.reconcile_confirmations_by_block(
            cfg.chain_id as i64,
            latest_block as i64,
            cfg.confirmations as i64,
        )
        .await
        .map_err(|e| format!("reconcile_confirmations_by_block failed: {e}"))?;

        if !span_errors.is_empty() {
            // Do NOT advance cursor when any chunk failed. A cycle that
            // failed only on RPC availability may fail over as a whole;
            // any semantic chunk failure is terminal for this cycle.
            let availability = span_errors.iter().all(|e| e.availability);
            let message = span_errors
                .iter()
                .map(|e| e.message.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            return Err(if availability {
                SyncError::Availability(message)
            } else {
                SyncError::Other(message)
            });
        }

        db.set_last_processed_block(cfg.chain_id as i64, to_block as i64)
            .await
            .map_err(|e| format!("set_last_processed_block failed: {e}"))?;

        if to_block >= latest_block {
            break;
        }
        next_from_override = Some(to_block.saturating_add(1));
    }

    Ok(())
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
                && !seen
                    .iter()
                    .any(|(stx, sidx)| stx.eq_ignore_ascii_case(tx) && sidx == idx)
        })
        .map(|(tx, idx, _)| (tx.clone(), *idx))
        .collect()
}

/// Rotates the full watch list while advancing the next cycle's starting chunk.
fn rotate_watched_addresses<T: Clone>(
    items: &[T],
    cursor: usize,
    chunk_size: usize,
) -> (Vec<T>, usize) {
    if items.is_empty() {
        return (Vec::new(), 0);
    }
    let len = items.len();
    let rotated = (0..len)
        .map(|i| items[(cursor % len + i) % len].clone())
        .collect();
    (rotated, (cursor % len + chunk_size.min(len)) % len)
}

#[cfg(test)]
/// First `chunk_size` addresses of the fair rotation starting at `cursor`
/// (wraps around; never starves later chunks across cycles).
fn rotate_watched_fair<T: Clone>(items: &[T], cursor: usize, chunk_size: usize) -> Vec<T> {
    rotate_watched_addresses(items, cursor, chunk_size)
        .0
        .into_iter()
        .take(chunk_size.min(items.len()))
        .collect()
}

#[cfg(test)]
mod tests;
