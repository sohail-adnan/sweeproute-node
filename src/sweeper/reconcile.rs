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
//!
//! Anything else (pending tx, partial balance, zero without event,
//! unreadable RPC) keeps payments locked exactly as before.

use serde_json::{json, Value};
use sweeproute_core::evm::{keccak256, parse_address};
use tracing::{info, warn};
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
            if let Some(hash) = &d.swept_tx_hash
                && !tx_hashes.contains(hash)
            {
                tx_hashes.push(hash.clone());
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
    // Core's strict bytes32 parser owns the shape check (0x prefix,
    // exactly 64 hex chars); an address topic must additionally have
    // zero high bytes - a non-zero high byte means the topic is not
    // an address and must not be silently truncated into one.
    let bytes = sweeproute_core::evm::parse_bytes32(topic.trim()).ok()?;
    if bytes[..12].iter().any(|b| *b != 0) {
        return None;
    }
    Some(format!("0x{}", hex::encode(&bytes[12..])))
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
    let swept_gross = crate::rpc::parse_hex_u128(&format!("0x{}", &data[128..192])).ok()?;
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

/// Smallest `eth_getLogs` chunk the swept-tx search shrinks to when
/// the endpoint refuses wide windows as too large (HTTP 413).
const MIN_SWEEP_CHUNK_SPAN: u64 = 100;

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
    // The first chunk spans up to 9,000 blocks. An endpoint that
    // refuses the window as too large (HTTP 413) halves the chunk
    // and retries the same ground, so one oversized chunk can never
    // lock the batch forever; any other error still aborts the
    // search and leaves the batch untouched.
    let mut chunk_span: u64 = 8_999;
    let mut chunk_to = to_block;
    loop {
        let chunk_from = chunk_to.saturating_sub(chunk_span).max(floor);
        let logs = match rpc::call(
            http,
            rpc_urls,
            Some(chain_id),
            "eth_getLogs",
            json!([{
                "address": factory,
                "topics": [swept_topic(), crate::rpc::address_to_topic(deposit)],
                "fromBlock": format!("0x{chunk_from:x}"),
                "toBlock": format!("0x{chunk_to:x}"),
            }]),
        )
        .await
        {
            Ok(logs) => logs,
            Err(e) if e.is_too_large() && chunk_span > MIN_SWEEP_CHUNK_SPAN => {
                chunk_span = (chunk_span / 2).max(MIN_SWEEP_CHUNK_SPAN);
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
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
    rpc_cfg: &crate::rpc::ChainRpcConfig,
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
    let latest_block = crate::rpc::parse_hex_u64(latest.as_str().unwrap_or("0x0"))?;
    let lookback: u64 = crate::config::settings().sweep_reconcile_lookback_blocks();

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
        let balance = crate::rpc::parse_hex_u128(result.as_str().unwrap_or("0x0"))?;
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

/// One C8.E4 reconciliation attempt for a stuck batch; logs the outcome.
pub async fn try_reconcile(
    db: &NodeDb,
    http: &reqwest::Client,
    chain_rpcs: &std::collections::HashMap<u64, crate::rpc::ChainRpcConfig>,
    tenant_id: Uuid,
    batch: &crate::db::SweepBatchRecord,
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))] fee_handles: Option<
        &crate::fee_sweep_wiring::FeeSweepHandles,
    >,
) {
    let Some(rpc_cfg) = chain_rpcs.get(&(batch.chain_id as u64)) else {
        return;
    };
    match reconcile_batch(db, http, rpc_cfg, tenant_id, batch).await {
        Ok(ReconcileAction::Requeue) => {
            warn!(batch_id = %batch.id, "reconciled stuck sweep batch: tx unknown on chain, deposits full; payments unlocked for a fresh batch");
        }
        Ok(ReconcileAction::ConfirmExternal { tx_hashes }) => {
            info!(batch_id = %batch.id, ?tx_hashes, "reconciled externally swept batch: zero deposits + factory Swept event; marked confirmed, swept_at set");
            // C46: an externally confirmed sweep accrues its
            // platform fees like any other confirmation path.
            #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
            if let Some(handles) = fee_handles {
                handles
                    .accrue_confirmed_batch(db, batch.id, crate::signed_config::unix_now())
                    .await;
            }
        }
        Ok(ReconcileAction::KeepLocked) => {
            // A mismatch is reported, never silently absorbed: the
            // batch stays locked exactly as it was, and this line is
            // how an operator tells "proof ran and did not match"
            // apart from "proof never ran".
            warn!(batch_id = %batch.id, "sweep reconciliation kept batch locked: on-chain proof did not prove requeue or external sweep; payments stay locked");
        }
        Err(e) => {
            warn!(batch_id = %batch.id, error = %e, "sweep reconciliation proof unavailable; batch stays locked");
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn c8_reconcile_requeues_only_unlanded_tx_and_full_deposits() {
        use super::*;
        let full = [DepositProof {
            gross: 10_000_000,
            balance: 10_000_000,
            swept_tx_hash: None,
        }];
        assert_eq!(
            decide_reconcile(TxPresence::NotFound, &full),
            ReconcileAction::Requeue
        );
        assert_eq!(
            decide_reconcile(TxPresence::NoTxRecorded, &full),
            ReconcileAction::Requeue
        );
        // A tx the chain can see, or an unreadable chain, never unlocks payments.
        assert_eq!(
            decide_reconcile(TxPresence::Pending, &full),
            ReconcileAction::KeepLocked
        );
        assert_eq!(
            decide_reconcile(TxPresence::Landed, &full),
            ReconcileAction::KeepLocked
        );
        assert_eq!(
            decide_reconcile(TxPresence::Unknown, &full),
            ReconcileAction::KeepLocked
        );
        // Partially drained deposit: not full, not proven swept.
        let partial = [DepositProof {
            gross: 10_000_000,
            balance: 9_999_999,
            swept_tx_hash: None,
        }];
        assert_eq!(
            decide_reconcile(TxPresence::NotFound, &partial),
            ReconcileAction::KeepLocked
        );
        assert_eq!(
            decide_reconcile(TxPresence::NotFound, &[]),
            ReconcileAction::KeepLocked
        );
    }

    #[test]
    fn c8_reconcile_confirms_external_sweep_only_with_zero_and_swept_event() {
        use super::*;
        let ext = format!("0x{}", "ef".repeat(32));
        let swept = [DepositProof {
            gross: 10_000_000,
            balance: 0,
            swept_tx_hash: Some(ext.clone()),
        }];
        assert_eq!(
            decide_reconcile(TxPresence::NotFound, &swept),
            ReconcileAction::ConfirmExternal {
                tx_hashes: vec![ext]
            }
        );
        // Zero balance alone proves nothing (never funded / wrong token read).
        let zero_no_event = [DepositProof {
            gross: 10_000_000,
            balance: 0,
            swept_tx_hash: None,
        }];
        assert_eq!(
            decide_reconcile(TxPresence::NotFound, &zero_no_event),
            ReconcileAction::KeepLocked
        );
        // Event alone with funds still present is not a completed sweep.
        let event_but_full = [DepositProof {
            gross: 10_000_000,
            balance: 10_000_000,
            swept_tx_hash: Some(format!("0x{}", "ef".repeat(32))),
        }];
        assert_eq!(
            decide_reconcile(TxPresence::Pending, &event_but_full),
            ReconcileAction::KeepLocked
        );
    }

    #[test]
    fn c8_swept_event_log_parse_binds_factory_deposit_token_and_gross() {
        use super::*;
        let factory = "0x1000000000000000000000000000000000000001";
        let deposit = "0x2000000000000000000000000000000000000002";
        let token = "0x3000000000000000000000000000000000000003";
        let tx = format!("0x{}", "ab".repeat(32));
        let word = |v: u128| format!("{v:064x}");
        let addr_word = |a: &str| format!("{:0>64}", &a[2..]);
        let log = json!({
            "address": factory,
            "topics": [swept_topic(), format!("0x{}", addr_word(deposit)),
                       format!("0x{}", addr_word("0x4000000000000000000000000000000000000004")),
                       format!("0x{}", addr_word("0x5000000000000000000000000000000000000005"))],
            "data": format!("0x{}{}{}{}{}{}", word(7), addr_word(token), word(10_000_000), word(1_100_000), word(200_000), word(8_700_000)),
            "transactionHash": tx,
            "removed": false,
        });
        assert_eq!(
            parse_swept_log(&log, factory, deposit, token, 10_000_000),
            Some(tx.clone())
        );
        // Wrong factory, wrong deposit, wrong token, short gross, reorged log: no proof.
        assert_eq!(
            parse_swept_log(&log, token, deposit, token, 10_000_000),
            None
        );
        assert_eq!(
            parse_swept_log(&log, factory, token, token, 10_000_000),
            None
        );
        assert_eq!(
            parse_swept_log(&log, factory, deposit, factory, 10_000_000),
            None
        );
        assert_eq!(
            parse_swept_log(&log, factory, deposit, token, 10_000_001),
            None
        );
        let mut removed = log.clone();
        removed["removed"] = json!(true);
        assert_eq!(
            parse_swept_log(&removed, factory, deposit, token, 10_000_000),
            None
        );
    }

    /// Mock RPC for the swept-tx search: refuses windows wider than
    /// `max_width` blocks with HTTP 413 (or every window, when
    /// `always_413`), and answers narrower windows with empty logs.
    async fn spawn_swept_mock(max_width: u64, always_413: bool) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind swept mock");
        let addr = listener.local_addr().expect("swept mock addr");
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let block_arg = |key: &str| -> u64 {
                        let needle = format!("\"{key}\":\"0x");
                        let start = req.find(&needle).expect("block arg present") + needle.len();
                        let end = req[start..].find('"').expect("block arg terminated") + start;
                        u64::from_str_radix(&req[start..end], 16).expect("hex block arg")
                    };
                    let width = block_arg("toBlock").saturating_sub(block_arg("fromBlock"));
                    let (status_line, body) = if always_413 || width > max_width {
                        ("413 Payload Too Large", String::new())
                    } else {
                        (
                            "200 OK",
                            json!({ "jsonrpc": "2.0", "id": 1, "result": [] }).to_string(),
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn find_swept_tx_shrinks_chunk_past_413() {
        use super::*;
        let factory = format!("0x{}", "fa".repeat(20));
        let deposit = format!("0x{}", "de".repeat(20));
        let token = format!("0x{}", "70".repeat(20));
        let http = reqwest::Client::new();

        // Wide chunks are refused; the search halves its chunk and
        // completes over narrow windows instead of erroring forever.
        let url = spawn_swept_mock(500, false).await;
        let found = find_swept_tx(
            &http,
            &[url],
            84532,
            &factory,
            &deposit,
            &token,
            10_000_000,
            20_000,
            1,
            20_000,
        )
        .await
        .expect("search must shrink past the 413 refusals");
        assert_eq!(found, None, "empty logs mean no swept tx, not an error");

        // An endpoint that refuses even the smallest chunk still
        // errors, so the batch stays locked rather than guessed at.
        let url = spawn_swept_mock(0, true).await;
        let err = find_swept_tx(
            &http,
            &[url],
            84532,
            &factory,
            &deposit,
            &token,
            10_000_000,
            20_000,
            1,
            20_000,
        )
        .await
        .expect_err("a permanently refusing endpoint must still error");
        assert!(err.contains("413"), "unexpected error: {err}");
    }

    #[tokio::test]
    async fn c8_db_backed_reconcile_transitions_are_once_only() {
        use crate::db::NodeDb;
        use sqlx::Row as _;
        let url = std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
            "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
             C8.E4 reconcile proof must not silently skip",
        );
        let db_name = url
            .split('?')
            .next()
            .and_then(|u| u.rsplit('/').next())
            .unwrap_or_default();
        assert!(
            db_name.contains("test"),
            "refusing to truncate a non-test database"
        );
        let db = NodeDb::connect_isolated_test_db(&url, "c8").await;
        db.migrate().await.expect("migrate scratch db");
        let pool = db.test_pool();
        sqlx::query(
            "TRUNCATE webhook_deliveries, sweep_items, sweep_batches, payments, \
                      deposit_addresses, projects, tenants, audit_logs CASCADE",
        )
        .execute(pool)
        .await
        .expect("truncate scratch db");
        let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
        sqlx::query("INSERT INTO tenants (id, name, mode) VALUES ($1,'c8e4','hybrid')")
            .bind(tenant)
            .execute(pool)
            .await
            .expect("tenant");
        sqlx::query(
            "INSERT INTO projects (id, tenant_id, name, recipient_address, api_key_hash) \
             VALUES ($1,$2,'c8e4','0x4444444444444444444444444444444444444444','test-hash')",
        )
        .bind(project)
        .bind(tenant)
        .execute(pool)
        .await
        .expect("project");

        // Two stuck batches, each with one complete payment locked to it.
        let mut batches = Vec::new();
        for (status, tx) in [
            ("submitted", Some(format!("0x{}", "aa".repeat(32)))),
            ("submission_unknown", None),
        ] {
            let (deposit_id, payment, batch) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
            sqlx::query(
                "INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt, \
                                                recipient_address, operator_collector, deposit_address, token_address) \
                 VALUES ($1,$2,84532,$3,'0x00','0x00','0x4444444444444444444444444444444444444444', \
                         '0x3333333333333333333333333333333333333333', \
                         '0x2000000000000000000000000000000000000002', \
                         '0x3000000000000000000000000000000000000003')",
            )
            .bind(deposit_id).bind(project).bind(batch.to_string())
            .execute(pool).await.expect("deposit");
            sqlx::query(
                "INSERT INTO sweep_batches (id, tenant_id, chain_id, status, tx_hash, item_count, total_gross) \
                 VALUES ($1,$2,84532,$3,$4,1,'10000000')",
            )
            .bind(batch).bind(tenant).bind(status).bind(tx)
            .execute(pool).await.expect("batch");
            sqlx::query(
                "INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol, \
                                       token_decimals, base_amount, expected_amount, received_amount, fee_payer_mode, \
                                       status, sweep_batch_id, expires_at) \
                 VALUES ($1,$2,$3,84532,'0x3000000000000000000000000000000000000003','USDC',6,'10000000','10000000', \
                         '10000000','merchant_absorbs','complete',$4, now() + interval '1 hour')",
            )
            .bind(payment).bind(project).bind(deposit_id).bind(batch)
            .execute(pool).await.expect("payment");
            sqlx::query(
                "INSERT INTO sweep_items (id, batch_id, payment_id, deposit_address_id, chain_id, token_address, gross_amount) \
                 VALUES ($1,$2,$3,$4,84532,'0x3000000000000000000000000000000000000003','10000000')",
            )
            .bind(Uuid::new_v4()).bind(batch).bind(payment).bind(deposit_id)
            .execute(pool).await.expect("item");
            batches.push((batch, payment));
        }

        // External sweep confirm: once only, swept_at set, one webhook.
        let ext = vec![format!("0x{}", "ef".repeat(32))];
        assert!(db
            .confirm_external_sweep(tenant, batches[0].0, &ext)
            .await
            .expect("confirm external"));
        assert!(!db
            .confirm_external_sweep(tenant, batches[0].0, &ext)
            .await
            .expect("confirm again"));
        let row = sqlx::query(
            "SELECT b.status, b.external_tx_hash, p.swept_at IS NOT NULL AS swept \
             FROM sweep_batches b JOIN payments p ON p.sweep_batch_id = b.id WHERE b.id = $1",
        )
        .bind(batches[0].0)
        .fetch_one(pool)
        .await
        .expect("confirmed row");
        assert_eq!(row.get::<String, _>("status"), "confirmed");
        assert_eq!(
            row.get::<Option<String>, _>("external_tx_hash"),
            Some(ext[0].clone())
        );
        assert!(row.get::<bool, _>("swept"));
        let hooks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM webhook_deliveries WHERE event_type = 'sweep.confirmed'",
        )
        .fetch_one(pool)
        .await
        .expect("webhook count");
        assert_eq!(hooks, 1, "exactly one sweep.confirmed webhook");

        // Unlanded requeue: once only, payment unlocked.
        assert!(db
            .requeue_unlanded_batch(tenant, batches[1].0, "proof")
            .await
            .expect("requeue"));
        assert!(!db
            .requeue_unlanded_batch(tenant, batches[1].0, "proof")
            .await
            .expect("requeue again"));
        let unlocked: bool =
            sqlx::query_scalar("SELECT sweep_batch_id IS NULL FROM payments WHERE id = $1")
                .bind(batches[1].1)
                .fetch_one(pool)
                .await
                .expect("payment row");
        assert!(unlocked);
    }
}
