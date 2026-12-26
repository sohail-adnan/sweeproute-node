//! Automated SmartSweep batcher & unsigned `SweepFactory.sweepMany()` calldata builder.
//! Matches upgraded immutable `SweepFactory.sol` byte-for-byte.

use std::{collections::HashMap, time::Duration};

use chrono::{DateTime, Utc};
use tokio::sync::watch;
use tracing::{info, warn};
use uuid::Uuid;

use crate::{
    create2::{keccak256, parse_address, parse_bytes32, push_addr, push_u128, push_u64, DepositTermsRaw, MAX_BATCH_SIZE},
    db::{NodeDb, SweepCandidate},
};

const SWEEP_TERMS_SIG: &str =
    "(address,address,bytes32,address,uint8,uint32,uint16,uint16,uint256)";

#[derive(Debug, Clone)]
pub struct SweepBatchItem {
    pub terms: DepositTermsRaw,
    pub min_net_amount: u128,
}

fn push_item(buf: &mut Vec<u8>, item: &SweepBatchItem) {
    let t = &item.terms;
    push_addr(buf, &t.recipient);
    push_addr(buf, &t.operator_collector);
    buf.extend_from_slice(&t.order_id);
    push_addr(buf, &t.token);
    push_u64(buf, u64::from(t.expected_decimals));
    push_u64(buf, u64::from(t.flat_fee_usd_micros));
    push_u64(buf, u64::from(t.platform_fee_bps));
    push_u64(buf, u64::from(t.operator_fee_bps));
    push_u128(buf, t.min_gross_amount);
    push_u128(buf, item.min_net_amount);
}

/// Encodes `SweepFactory.sweepMany((DepositTerms,uint256)[])`.
pub fn encode_sweep_many_calldata(items: &[SweepBatchItem]) -> Result<String, String> {
    if items.is_empty() {
        return Err("empty batch".to_string());
    }
    if items.len() > MAX_BATCH_SIZE {
        return Err(format!("batch exceeds MAX_BATCH_SIZE={MAX_BATCH_SIZE}"));
    }
    let sig = format!("sweepMany(({SWEEP_TERMS_SIG},uint256)[])");
    let hash = keccak256(sig.as_bytes());
    let mut out = Vec::with_capacity(4 + 64 + items.len() * 10 * 32);
    out.extend_from_slice(&hash[0..4]);
    push_u64(&mut out, 32);
    push_u64(&mut out, items.len() as u64);
    for item in items {
        push_item(&mut out, item);
    }
    Ok(format!("0x{}", hex::encode(out)))
}

pub fn should_trigger_sweep(
    waiting_total: u128,
    min_sweep_amount: u128,
    max_sweep_wait_secs: i64,
    last_swept_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    manual: bool,
) -> bool {
    if waiting_total == 0 {
        return false;
    }
    if manual {
        return true;
    }
    if min_sweep_amount > 0 && waiting_total >= min_sweep_amount {
        return true;
    }
    match last_swept_at {
        None => true,
        Some(ts) => (now - ts).num_seconds() >= max_sweep_wait_secs,
    }
}

pub fn build_calldata_from_candidates(candidates: &[SweepCandidate]) -> Result<(String, u128), String> {
    let mut items = Vec::with_capacity(candidates.len());
    let mut total: u128 = 0;
    for c in candidates {
        let amt: u128 = c
            .received_amount
            .parse()
            .map_err(|_| format!("invalid received_amount: {}", c.received_amount))?;
        let min_gross: u128 = c
            .min_gross_amount
            .parse()
            .map_err(|_| format!("invalid min_gross_amount: {}", c.min_gross_amount))?;
        let split = crate::create2::compute_stablecoin_split(
            amt,
            c.expected_decimals as u8,
            c.flat_fee_usd_micros as u32,
            c.platform_fee_bps as u16,
            c.operator_fee_bps as u16,
            false,
        )?;
        if !split.sweepable || split.net_amount == 0 {
            return Err(format!("refusing dust/zero-net candidate {}", c.payment_id));
        }
        total = total.saturating_add(amt);
        items.push(SweepBatchItem {
            terms: DepositTermsRaw {
                recipient: parse_address(&c.recipient_address)?,
                operator_collector: parse_address(&c.operator_collector)?,
                order_id: parse_bytes32(&c.order_id_bytes32)?,
                token: parse_address(&c.token_address)?,
                expected_decimals: c.expected_decimals as u8,
                flat_fee_usd_micros: c.flat_fee_usd_micros as u32,
                platform_fee_bps: c.platform_fee_bps as u16,
                operator_fee_bps: c.operator_fee_bps as u16,
                min_gross_amount: min_gross,
            },
            min_net_amount: split.net_amount,
        });
    }
    Ok((encode_sweep_many_calldata(&items)?, total))
}

/// Validates a confirm-sweep request strictly requires a 32-byte txHash AND verified on-chain receipt success.
pub fn validate_chain_confirmation(tx_hash: Option<&str>, receipt_status_hex: Option<&str>) -> Result<String, String> {
    let raw = tx_hash.map(str::trim).filter(|s| !s.is_empty()).ok_or("txHash is required (cannot confirm without on-chain tx)")?;
    parse_bytes32(raw)?;
    match receipt_status_hex.map(str::trim) {
        Some("0x1") | Some("0x01") => Ok(raw.to_lowercase()),
        Some("0x0") | Some("0x00") => Err("on-chain transaction reverted (status 0x0)".to_string()),
        _ => Err("on-chain receipt missing or unconfirmed (expected status 0x1)".to_string()),
    }
}

pub const BATCH_SWEEP_COMPLETED_TOPIC: &str =
    "0xe9fc6e4660911c2a56deab460c886890db086d7396941a7cf9c01d218c8d82d4";

async fn sweeper_rpc_call(
    http: &reqwest::Client,
    rpc_url: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let resp = http
        .post(rpc_url)
        .json(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
        .send()
        .await
        .map_err(|e| format!("RPC transport error ({method}): {e}"))?;
    let val: serde_json::Value = resp.json().await.map_err(|e| format!("RPC JSON error ({method}): {e}"))?;
    if let Some(err) = val.get("error") {
        return Err(format!("RPC error ({method}): {err}"));
    }
    Ok(val.get("result").cloned().unwrap_or(serde_json::Value::Null))
}

/// Pure validator verifying a sweep transaction & receipt exactly match the batch's submitted terms.
#[allow(clippy::too_many_arguments)]
pub fn validate_sweep_tx_match(
    expected_tx_hash: &str,
    expected_chain_id: u64,
    got_chain_id: u64,
    expected_factory: &str,
    expected_calldata: &str,
    latest_block: u64,
    required_confirmations: u64,
    tx_obj: &serde_json::Value,
    receipt_obj: &serde_json::Value,
) -> Result<String, String> {
    if got_chain_id != expected_chain_id {
        return Err(format!("RPC chainId mismatch: expected {expected_chain_id}, got {got_chain_id}"));
    }
    let clean_tx = expected_tx_hash.trim().to_lowercase();
    parse_bytes32(&clean_tx)?;

    if tx_obj.is_null() {
        return Err("on-chain transaction not found".to_string());
    }
    if receipt_obj.is_null() {
        return Err("on-chain receipt missing or unconfirmed".to_string());
    }

    // The RPC answers must be about the exact stored tx, not some other
    // successful sweep: bind both hash fields (a buggy/malicious RPC
    // returning a different tx/receipt must not confirm this batch).
    let tx_hash_field = tx_obj.get("hash").and_then(|v| v.as_str()).unwrap_or("");
    let rc_hash_field = receipt_obj
        .get("transactionHash")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !tx_hash_field.eq_ignore_ascii_case(&clean_tx)
        || !rc_hash_field.eq_ignore_ascii_case(&clean_tx)
    {
        return Err("tx/receipt hash does not match batch's submitted txHash".to_string());
    }
    // sweepMany is non-payable; a value-bearing tx is not our submission.
    if let Some(value) = tx_obj.get("value").and_then(|v| v.as_str()) {
        if crate::watcher::parse_hex_u64(value).unwrap_or(u64::MAX) != 0 {
            return Err("sweep tx carries native value; refusing to confirm".to_string());
        }
    }

    let tx_to = tx_obj.get("to").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
    let rc_to = receipt_obj.get("to").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
    let exp_fac = expected_factory.trim().to_lowercase();
    if tx_to != exp_fac || rc_to != exp_fac {
        return Err(format!("tx target factory mismatch: expected {exp_fac}, got tx.to={tx_to} receipt.to={rc_to}"));
    }

    let tx_input = tx_obj.get("input").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
    let exp_data = expected_calldata.trim().to_lowercase();
    if exp_data.is_empty() || tx_input != exp_data {
        return Err("tx calldata does not match batch sweepMany() calldata".to_string());
    }

    let blk_hex = receipt_obj
        .get("blockNumber")
        .and_then(|v| v.as_str())
        .ok_or("receipt missing blockNumber")?;
    let tx_block = crate::watcher::parse_hex_u64(blk_hex)?;
    let confs = if latest_block >= tx_block { latest_block - tx_block + 1 } else { 0 };
    if confs < required_confirmations.max(1) {
        return Err(format!(
            "insufficient confirmations: got {confs}, required {}",
            required_confirmations.max(1)
        ));
    }

    let status_hex = receipt_obj.get("status").and_then(|v| v.as_str());
    validate_chain_confirmation(Some(&clean_tx), status_hex)?;

    let logs = receipt_obj.get("logs").and_then(|v| v.as_array()).ok_or("receipt missing logs")?;
    let batch_event = logs.iter().find(|l| {
        let addr_ok = l
            .get("address")
            .and_then(|v| v.as_str())
            .map(|a| a.eq_ignore_ascii_case(&exp_fac))
            .unwrap_or(false);
        let topic_ok = l
            .get("topics")
            .and_then(|v| v.as_array())
            .and_then(|ts| ts.first())
            .and_then(|v| v.as_str())
            .map(|t| t.eq_ignore_ascii_case(BATCH_SWEEP_COMPLETED_TOPIC))
            .unwrap_or(false);
        addr_ok && topic_ok
    });
    let Some(batch_event) = batch_event else {
        return Err("receipt missing BatchSweepCompleted event from pinned factory".to_string());
    };
    // SweepFactory emits BatchSweepCompleted(totalItems, sweptCount,
    // emptyCount, skippedCount, failedCount) even when every item was
    // skipped/failed and the tx still succeeds (status 0x1). Presence of
    // the event therefore proves nothing: require all items swept.
    // Batch item count is the second ABI word of the exact calldata
    // (selector 4 + offset 32 + length 32, then 320 bytes per item).
    let calldata_bytes = hex::decode(exp_data.strip_prefix("0x").unwrap_or(&exp_data))
        .map_err(|e| format!("stored calldata is not hex: {e}"))?;
    if calldata_bytes.len() < 68 || (calldata_bytes.len() - 68) % 320 != 0 {
        return Err("stored calldata is not a well-formed sweepMany() batch".to_string());
    }
    let item_count = u64::from_be_bytes(
        calldata_bytes[60..68]
            .try_into()
            .map_err(|_| "stored calldata missing item count".to_string())?,
    );
    if item_count == 0 || item_count as usize != (calldata_bytes.len() - 68) / 320 {
        return Err("stored calldata item count does not match its length".to_string());
    }
    let data_hex = batch_event
        .get("data")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .strip_prefix("0x")
        .unwrap_or("");
    let data = hex::decode(data_hex).map_err(|e| format!("BatchSweepCompleted data not hex: {e}"))?;
    if data.len() != 160 {
        return Err("BatchSweepCompleted data must be 5 uint256 counts".to_string());
    }
    let count = |i: usize| -> u64 {
        // Counts are small; any non-zero high byte means a bogus log.
        if data[i * 32..i * 32 + 24].iter().any(|b| *b != 0) {
            return u64::MAX;
        }
        u64::from_be_bytes(data[i * 32 + 24..(i + 1) * 32].try_into().unwrap_or([0xff; 8]))
    };
    let (total, swept, empty, skipped, failed) = (count(0), count(1), count(2), count(3), count(4));
    if total != item_count || swept != total || empty != 0 || skipped != 0 || failed != 0 {
        return Err(format!(
            "BatchSweepCompleted counts total={total} swept={swept} empty={empty} skipped={skipped} failed={failed} do not prove all {item_count} items swept"
        ));
    }

    Ok(clean_tx)
}

/// Fetches chainId, blockNumber, tx, and receipt from RPC and verifies exact sweep batch match.
pub async fn verify_sweep_tx_on_chain(
    http: &reqwest::Client,
    rpc_url: &str,
    expected_chain_id: u64,
    expected_factory: &str,
    expected_calldata: &str,
    expected_tx_hash: &str,
    required_confirmations: u64,
) -> Result<String, String> {
    let cid_val = sweeper_rpc_call(http, rpc_url, "eth_chainId", serde_json::json!([])).await?;
    let got_chain = crate::watcher::parse_hex_u64(cid_val.as_str().unwrap_or("0x0"))?;
    let blk_val = sweeper_rpc_call(http, rpc_url, "eth_blockNumber", serde_json::json!([])).await?;
    let latest_block = crate::watcher::parse_hex_u64(blk_val.as_str().unwrap_or("0x0"))?;
    let tx_obj = sweeper_rpc_call(http, rpc_url, "eth_getTransactionByHash", serde_json::json!([expected_tx_hash])).await?;
    let receipt_obj = sweeper_rpc_call(http, rpc_url, "eth_getTransactionReceipt", serde_json::json!([expected_tx_hash])).await?;
    validate_sweep_tx_match(
        expected_tx_hash,
        expected_chain_id,
        got_chain,
        expected_factory,
        expected_calldata,
        latest_block,
        required_confirmations,
        &tx_obj,
        &receipt_obj,
    )
}

/// Distinguishes definite pre-broadcast rejections (safe to requeue) from ambiguous outcomes
/// (timeout/drop/5xx/bad JSON) which MUST transition to `submission_unknown` without requeuing.
#[derive(Debug, PartialEq, Eq)]
pub enum RelayerSubmitError {
    DefiniteReject(String),
    Ambiguous(String),
}

impl std::fmt::Display for RelayerSubmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DefiniteReject(m) => write!(f, "definite reject: {m}"),
            Self::Ambiguous(m) => write!(f, "ambiguous outcome: {m}"),
        }
    }
}

/// Submits unsigned `sweepMany()` calldata to an external gas-only relayer service (`RELAYER_URL`)
/// with a deterministic batch `idempotency_key` and optional Bearer `RELAYER_AUTH_TOKEN`.
pub async fn submit_batch_via_relayer_idempotent(
    http: &reqwest::Client,
    relayer_url: &str,
    relayer_auth_token: Option<&str>,
    idempotency_key: &str,
    chain_id: u64,
    factory_address: &str,
    calldata: &str,
) -> Result<String, RelayerSubmitError> {
    let mut req = http
        .post(relayer_url)
        .header("Idempotency-Key", idempotency_key)
        .json(&serde_json::json!({
            "idempotencyKey": idempotency_key,
            "chainId": chain_id,
            "to": factory_address,
            "value": "0",
            "data": calldata,
        }));
    if let Some(tok) = relayer_auth_token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("relayer HTTP error: {e}")))?;
    let status = resp.status();
    if status.is_client_error() && status != reqwest::StatusCode::REQUEST_TIMEOUT && status != reqwest::StatusCode::CONFLICT && status != reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(RelayerSubmitError::DefiniteReject(format!("relayer rejected batch: HTTP {status}")));
    }
    if !status.is_success() {
        return Err(RelayerSubmitError::Ambiguous(format!("relayer ambiguous HTTP {status}")));
    }
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| RelayerSubmitError::Ambiguous(format!("relayer JSON decode error: {e}")))?;
    let tx_hash = val
        .get("txHash")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RelayerSubmitError::Ambiguous("relayer response missing txHash".to_string()))?;
    parse_bytes32(tx_hash).map_err(|e| RelayerSubmitError::Ambiguous(format!("invalid relayer txHash: {e}")))?;
    Ok(tx_hash.to_lowercase())
}

/// Backward-compatible wrapper calling `submit_batch_via_relayer_idempotent`.
pub async fn submit_batch_via_relayer(
    http: &reqwest::Client,
    relayer_url: &str,
    chain_id: u64,
    factory_address: &str,
    calldata: &str,
) -> Result<String, String> {
    submit_batch_via_relayer_idempotent(http, relayer_url, None, "legacy-call", chain_id, factory_address, calldata)
        .await
        .map_err(|e| e.to_string())
}

pub async fn run_sweeper_loop(
    db: NodeDb,
    factories: HashMap<u64, [u8; 20]>,
    chain_rpcs: HashMap<u64, crate::watcher::ChainRpcConfig>,
    mut shutdown: watch::Receiver<bool>,
) {
    let interval_secs: u64 = std::env::var("SWEEPER_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60)
        .clamp(10, 3600);
    let stuck_alert_secs: i64 = std::env::var("SWEEP_STUCK_ALERT_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(900)
        .max(60);
    let relayer_url = std::env::var("RELAYER_URL").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let relayer_token = std::env::var("RELAYER_AUTH_TOKEN").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let http = reqwest::Client::builder().timeout(Duration::from_secs(15)).build().expect("sweeper http client");

    info!(interval_secs, relayer = relayer_url.is_some(), relayer_auth = relayer_token.is_some(), "SmartSweep batcher worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let tenants: Vec<Uuid> = db.list_tenant_ids().await.unwrap_or_default();

                // 1. Poll already-submitted batches for auto-confirmation / verified revert requeue, and alert on stuck ones.
                for &tid in &tenants {
                    for b in db.list_batches_for_polling(tid).await.unwrap_or_default() {
                        let age_secs = (Utc::now() - b.created_at).num_seconds();
                        if b.status == "submission_unknown" {
                            if age_secs >= stuck_alert_secs {
                                warn!(batch_id = %b.id, tenant = %tid, age_secs, "ALERT: sweep batch stuck in submission_unknown (manual reconciliation required; payments stay locked)");
                            }
                            continue;
                        }
                        if let (Some(tx_hash), Some(fac), Some(calldata), Some(rpc_cfg)) = (
                            b.tx_hash.as_deref(),
                            b.factory_address.as_deref(),
                            b.calldata.as_deref(),
                            chain_rpcs.get(&(b.chain_id as u64)),
                        ) {
                            match verify_sweep_tx_on_chain(
                                &http,
                                &rpc_cfg.rpc_url,
                                b.chain_id as u64,
                                fac,
                                calldata,
                                tx_hash,
                                rpc_cfg.confirmations,
                            )
                            .await
                            {
                                Ok(verified) => {
                                    let _ = db.mark_batch_confirmed(tid, b.id, Some(&verified)).await;
                                    info!(batch_id = %b.id, %verified, "auto-confirmed sweep batch from verified on-chain receipt");
                                }
                                Err(e) if e.contains("reverted") => {
                                    warn!(batch_id = %b.id, error = %e, "sweep tx verified reverted (0x0); unlocking payments for retry");
                                    let _ = db.requeue_reverted_batch(tid, b.id, &e).await;
                                }
                                Err(e) => {
                                    if age_secs >= stuck_alert_secs {
                                        warn!(batch_id = %b.id, age_secs, error = %e, "ALERT: submitted sweep batch not yet confirmed");
                                    }
                                }
                            }
                        }
                    }
                }

                // 2. Claim newly confirmed payments into durable queued batches (idempotency_key = batch.id).
                for (&chain_id, factory) in &factories {
                    let factory_hex = crate::create2::format_eip55(factory);
                    for &tid in &tenants {
                        match db.queue_due_sweep_batch(chain_id as i64, &factory_hex, tid, false).await {
                            Ok(Some(batch)) => {
                                info!(batch_id = %batch.id, tenant = %tid, chain_id, items = batch.item_count, "queued SmartSweep batch");
                            }
                            Ok(None) => {}
                            Err(e) => warn!(chain_id, tenant = %tid, error = %e, "SmartSweep cycle error"),
                        }
                    }
                }

                // 3. Submit queued batches (including those surviving restarts) with durable idempotency key.
                if let Some(url) = relayer_url.as_deref() {
                    for &tid in &tenants {
                        for batch in db.list_queued_batches_for_submission(tid).await.unwrap_or_default() {
                            if let (Some(factory_hex), Some(calldata)) = (
                                batch.factory_address.as_deref(),
                                batch.calldata.as_deref(),
                            ) {
                                let idem_key = batch.id.to_string();
                                let first_attempt = match db.record_batch_submission_attempt(tid, batch.id, &idem_key).await {
                                    Ok(first) => first,
                                    Err(e) => {
                                        warn!(batch_id = %batch.id, error = %e, "failed to record submission attempt; skipping broadcast");
                                        continue;
                                    }
                                };
                                match submit_batch_via_relayer_idempotent(
                                    &http,
                                    url,
                                    relayer_token.as_deref(),
                                    &idem_key,
                                    batch.chain_id as u64,
                                    factory_hex,
                                    calldata,
                                )
                                .await
                                {
                                    Ok(tx_hash) => {
                                        match db.mark_batch_submitted(tid, batch.id, &tx_hash).await {
                                            Ok(true) => info!(batch_id = %batch.id, %tx_hash, "relayer submitted sweepMany()"),
                                            // Broadcast happened but we could not record it:
                                            // lock the batch for reconciliation, never resubmit blind.
                                            Ok(false) => {
                                                warn!(batch_id = %batch.id, %tx_hash, "ALERT: relayer broadcast but mark_batch_submitted matched no queued batch; marking submission_unknown");
                                                let _ = db.mark_batch_submission_unknown(tid, batch.id, "broadcast tx not recorded (state changed)").await;
                                            }
                                            Err(e) => {
                                                warn!(batch_id = %batch.id, %tx_hash, error = %e, "ALERT: relayer broadcast but recording tx failed; marking submission_unknown");
                                                let _ = db.mark_batch_submission_unknown(tid, batch.id, &format!("broadcast tx recording failed: {e}")).await;
                                            }
                                        }
                                    }
                                    Err(RelayerSubmitError::DefiniteReject(e)) if first_attempt => {
                                        warn!(batch_id = %batch.id, error = %e, "relayer definitely rejected first attempt before broadcast; requeuing");
                                        let _ = db.requeue_failed_batch(tid, batch.id, Some(&e)).await;
                                    }
                                    Err(RelayerSubmitError::DefiniteReject(e)) => {
                                        // A prior attempt may have broadcast before a
                                        // crash; this rejection proves nothing about it.
                                        warn!(batch_id = %batch.id, error = %e, "ALERT: relayer rejected replay after prior attempt; marking submission_unknown (payments stay locked)");
                                        let _ = db.mark_batch_submission_unknown(tid, batch.id, &e).await;
                                    }
                                    Err(RelayerSubmitError::Ambiguous(e)) => {
                                        warn!(batch_id = %batch.id, error = %e, "ALERT: ambiguous relayer outcome; marking submission_unknown (payments stay locked)");
                                        let _ = db.mark_batch_submission_unknown(tid, batch.id, &e).await;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("SmartSweep batcher worker stopped");
                    break;
                }
            }
        }
    }
}

/// Pure exact-once sweep batch guard enforcing locking, receipt-gated confirmation, and safe requeue.
#[derive(Debug, Default)]
pub struct SweepBatchGuard {
    locked_payments: std::collections::HashSet<Uuid>,
    batches: std::collections::HashMap<Uuid, (String, Vec<Uuid>, Option<String>)>, // id -> (status, payment_ids, last_error)
}

impl SweepBatchGuard {
    pub fn queue(&mut self, batch_id: Uuid, payment_ids: Vec<Uuid>) -> Result<(), &'static str> {
        if payment_ids.is_empty() {
            return Err("empty batch");
        }
        if payment_ids.iter().any(|p| self.locked_payments.contains(p)) {
            return Err("payment already locked in another batch");
        }
        for p in &payment_ids {
            self.locked_payments.insert(*p);
        }
        self.batches.insert(batch_id, ("queued".to_string(), payment_ids, None));
        Ok(())
    }

    pub fn mark_submitted(&mut self, batch_id: Uuid) -> Result<(), &'static str> {
        let entry = self.batches.get_mut(&batch_id).ok_or("batch not found")?;
        if entry.0 != "queued" {
            return Err("only queued batches can be marked submitted");
        }
        entry.0 = "submitted".to_string();
        Ok(())
    }

    pub fn confirm(&mut self, batch_id: Uuid, tx_hash: Option<&str>, receipt_status: Option<&str>) -> Result<String, String> {
        let verified = validate_chain_confirmation(tx_hash, receipt_status)?;
        let entry = self.batches.get_mut(&batch_id).ok_or("batch not found")?;
        if entry.0 != "submitted" {
            return Err("only submitted batches can be confirmed".to_string());
        }
        entry.0 = "confirmed".to_string();
        Ok(verified)
    }

    pub fn requeue_on_failure(&mut self, batch_id: Uuid, reason: &str) -> Result<Vec<Uuid>, &'static str> {
        let entry = self.batches.get_mut(&batch_id).ok_or("batch not found")?;
        if entry.0 != "queued" && entry.0 != "submitted" {
            return Err("confirmed or failed batches cannot be requeued");
        }
        entry.0 = "failed".to_string();
        entry.2 = Some(reason.to_string());
        let unlocked = std::mem::take(&mut entry.1);
        for p in &unlocked {
            self.locked_payments.remove(p);
        }
        Ok(unlocked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::create2::normalize_order_id;

    #[test]
    fn golden_calldata_matches_solidity_byte_for_byte() {
        let item = SweepBatchItem {
            terms: DepositTermsRaw {
                recipient: parse_address("0x000000000000000000000000000000000000A001").unwrap(),
                operator_collector: parse_address("0x00000000000000000000000000000000000009E2").unwrap(),
                order_id: normalize_order_id("golden-order-1").unwrap(),
                token: parse_address("0xa0Cb889707d426A7A386870A03bc70d1b0697598").unwrap(),
                expected_decimals: 6,
                flat_fee_usd_micros: 1_000_000,
                platform_fee_bps: 100,
                operator_fee_bps: 200,
                min_gross_amount: 50_000_000,
            },
            min_net_amount: 0,
        };
        let calldata = encode_sweep_many_calldata(&[item]).unwrap();
        assert_eq!(
            calldata,
            "0xde7b466200000000000000000000000000000000000000000000000000000000000000200000000000000000000000000000000000000000000000000000000000000001000000000000000000000000000000000000000000000000000000000000a00100000000000000000000000000000000000000000000000000000000000009e2f6abcee61f40318133e4923c1b9779e013fcc05f3b827ed187b2989b744ec146000000000000000000000000a0cb889707d426a7a386870a03bc70d1b0697598000000000000000000000000000000000000000000000000000000000000000600000000000000000000000000000000000000000000000000000000000f4240000000000000000000000000000000000000000000000000000000000000006400000000000000000000000000000000000000000000000000000000000000c80000000000000000000000000000000000000000000000000000000002faf0800000000000000000000000000000000000000000000000000000000000000000"
        );
    }

    #[test]
    fn enforces_max_batch_size() {
        let item = SweepBatchItem {
            terms: DepositTermsRaw {
                recipient: [1u8; 20],
                operator_collector: [0u8; 20],
                order_id: [2u8; 32],
                token: [3u8; 20],
                expected_decimals: 6,
                flat_fee_usd_micros: 1_000_000,
                platform_fee_bps: 100,
                operator_fee_bps: 0,
                min_gross_amount: 50_000_000,
            },
            min_net_amount: 48_500_000,
        };
        let too_many = vec![item; MAX_BATCH_SIZE + 1];
        assert!(encode_sweep_many_calldata(&too_many).is_err());
    }

    #[test]
    fn test_min_net_amount_positive() {
        let good = SweepCandidate {
            payment_id: Uuid::new_v4(),
            deposit_address_id: Uuid::new_v4(),
            chain_id: 8453,
            token_address: "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913".to_string(),
            expected_decimals: 6,
            flat_fee_usd_micros: 1_000_000,
            platform_fee_bps: 100,
            operator_fee_bps: 200,
            min_gross_amount: "50000000".to_string(),
            recipient_address: "0x000000000000000000000000000000000000A001".to_string(),
            operator_collector: "0x00000000000000000000000000000000000009E2".to_string(),
            order_id_bytes32: format!("0x{}", "11".repeat(32)),
            received_amount: "50000000".to_string(),
        };
        let (calldata, total) = build_calldata_from_candidates(&[good.clone()]).unwrap();
        assert_eq!(total, 50_000_000);
        // Last 32-byte word is min_net_amount = 47_500_000 (0x02d4c860) — strictly > 0!
        assert!(!calldata.ends_with(&"0".repeat(64)));

        let mut dust = good;
        dust.received_amount = "500000".to_string();
        assert!(build_calldata_from_candidates(&[dust]).is_err());
    }

    #[test]
    fn test_confirm_without_tx_rejected() {
        let tx = format!("0x{}", "ab".repeat(32));
        assert!(validate_chain_confirmation(None, Some("0x1")).is_err());
        assert!(validate_chain_confirmation(Some(""), Some("0x1")).is_err());
        assert!(validate_chain_confirmation(Some(&tx), None).is_err());
        assert!(validate_chain_confirmation(Some(&tx), Some("0x0")).is_err());
        assert_eq!(validate_chain_confirmation(Some(&tx), Some("0x1")).unwrap(), tx);
    }

    #[tokio::test]
    async fn test_sweep_submitted_by_relayer() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let tx = format!("0x{}", "cd".repeat(32));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let tx_clone = tx.clone();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let body = format!(r#"{{"txHash":"{tx_clone}"}}"#);
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
            let _ = sock.write_all(resp.as_bytes()).await;
        });
        let http = reqwest::Client::new();
        let got = submit_batch_via_relayer(&http, &format!("http://{addr}/submit"), 84532, "0x1000000000000000000000000000000000000001", "0xde7b4662").await.unwrap();
        assert_eq!(got, tx);
    }

    #[test]
    fn test_sweep_exactly_once() {
        let mut guard = SweepBatchGuard::default();
        let p1 = Uuid::new_v4();
        let b1 = Uuid::new_v4();
        let b2 = Uuid::new_v4();
        let tx = format!("0x{}", "12".repeat(32));

        guard.queue(b1, vec![p1]).unwrap();
        assert!(guard.queue(b2, vec![p1]).is_err(), "double-queue of locked payment must fail");
        assert!(guard.confirm(b1, Some(&tx), Some("0x1")).is_err(), "cannot confirm before submit");
        guard.mark_submitted(b1).unwrap();
        assert!(guard.mark_submitted(b1).is_err(), "cannot submit twice");
        assert_eq!(guard.confirm(b1, Some(&tx), Some("0x1")).unwrap(), tx);
        assert!(guard.requeue_on_failure(b1, "late-requeue").is_err(), "confirmed batch cannot be requeued");
        assert!(guard.queue(b2, vec![p1]).is_err(), "confirmed payment stays locked");
    }

    #[test]
    fn test_failed_sweep_requeues_safely() {
        let mut guard = SweepBatchGuard::default();
        let p1 = Uuid::new_v4();
        let b1 = Uuid::new_v4();
        let b2 = Uuid::new_v4();
        let tx_fail = format!("0x{}", "ef".repeat(32));
        let tx_ok = format!("0x{}", "34".repeat(32));

        guard.queue(b1, vec![p1]).unwrap();
        guard.mark_submitted(b1).unwrap();
        let err = guard.confirm(b1, Some(&tx_fail), Some("0x0")).unwrap_err();
        assert!(err.contains("reverted"), "got: {err}");

        let unlocked = guard.requeue_on_failure(b1, &err).unwrap();
        assert_eq!(unlocked, vec![p1]);
        assert!(guard.requeue_on_failure(b1, "duplicate").is_err());

        // Payment can now be safely re-queued and confirmed in a fresh batch.
        guard.queue(b2, vec![p1]).unwrap();
        guard.mark_submitted(b2).unwrap();
        assert_eq!(guard.confirm(b2, Some(&tx_ok), Some("0x1")).unwrap(), tx_ok);
    }

    #[tokio::test]
    async fn test_p0_1_confirm_verifies_exact_submitted_tx() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let factory = "0x1000000000000000000000000000000000000001";
        let wrong_factory = "0x2000000000000000000000000000000000000002";
        // Well-formed 1-item sweepMany calldata: selector + offset + len=1 + 320-byte item.
        let calldata_owned = format!(
            "0xde7b4662{:064x}{:064x}{}",
            32u64,
            1u64,
            "00".repeat(320)
        );
        let calldata = calldata_owned.as_str();
        let tx = format!("0x{}", "aa".repeat(32));
        // Topic must be keccak256 of the exact factory event signature.
        assert_eq!(
            BATCH_SWEEP_COMPLETED_TOPIC,
            format!(
                "0x{}",
                hex::encode(keccak256(
                    b"BatchSweepCompleted(uint256,uint256,uint256,uint256,uint256)"
                ))
            )
        );
        let counts = |total: u64, swept: u64, empty: u64, skipped: u64, failed: u64| {
            format!("0x{total:064x}{swept:064x}{empty:064x}{skipped:064x}{failed:064x}")
        };
        let good_tx = serde_json::json!({ "hash": tx, "to": factory, "input": calldata, "value": "0x0" });
        let good_rc = serde_json::json!({
            "status": "0x1",
            "to": factory,
            "transactionHash": tx,
            "blockNumber": "0x64",
            "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 1, 0, 0, 0) }]
        });
        // Factory emits BatchSweepCompleted even when items fail/skip:
        // a status-0x1 tx with swept=0 must NOT confirm the batch.
        let failed_items_rc = serde_json::json!({
            "status": "0x1", "to": factory, "transactionHash": tx, "blockNumber": "0x64",
            "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 0, 0, 0, 1) }]
        });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &failed_items_rc).is_err());
        let skipped_items_rc = serde_json::json!({
            "status": "0x1", "to": factory, "transactionHash": tx, "blockNumber": "0x64",
            "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 0, 1, 0, 0) }]
        });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &skipped_items_rc).is_err());
        // RPC returning a different tx/receipt must not confirm this batch.
        let other_tx = serde_json::json!({ "hash": format!("0x{}", "bb".repeat(32)), "to": factory, "input": calldata });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &other_tx, &good_rc).is_err());
        let other_rc = serde_json::json!({
            "status": "0x1", "to": factory, "transactionHash": format!("0x{}", "bb".repeat(32)), "blockNumber": "0x64",
            "logs": [{ "address": factory, "topics": [BATCH_SWEEP_COMPLETED_TOPIC], "data": counts(1, 1, 0, 0, 0) }]
        });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &other_rc).is_err());

        // Negative cases on exact production validator
        assert!(validate_sweep_tx_match(&tx, 84532, 1, factory, calldata, 105, 2, &good_tx, &good_rc).is_err());
        let bad_to_tx = serde_json::json!({ "hash": tx, "to": wrong_factory, "input": calldata });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &bad_to_tx, &good_rc).is_err());
        let bad_data_tx = serde_json::json!({ "hash": tx, "to": factory, "input": "0xdeadbeef" });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &bad_data_tx, &good_rc).is_err());
        let no_log_rc = serde_json::json!({ "status": "0x1", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &no_log_rc).is_err());
        // Insufficient confirmations: latest=100, tx_block=100 -> 1 conf < required 2
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 100, 2, &good_tx, &good_rc).is_err());
        // Reverted receipt
        let rev_rc = serde_json::json!({ "status": "0x0", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] });
        assert!(validate_sweep_tx_match(&tx, 84532, 84532, factory, calldata, 105, 2, &good_tx, &rev_rc).is_err());

        // Full async RPC path over local TCP mock JSON-RPC server
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let gtx = good_tx.clone();
        let grc = good_rc.clone();
        tokio::spawn(async move {
            for _ in 0..4 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let result = if req_str.contains("eth_chainId") {
                    serde_json::json!("0x14a34") // 84532
                } else if req_str.contains("eth_blockNumber") {
                    serde_json::json!("0x69") // 105 -> 6 confs
                } else if req_str.contains("eth_getTransactionByHash") {
                    gtx.clone()
                } else {
                    grc.clone()
                };
                let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let http = reqwest::Client::new();
        let got = verify_sweep_tx_on_chain(
            &http,
            &format!("http://{addr}"),
            84532,
            factory,
            calldata,
            &tx,
            2,
        )
        .await
        .unwrap();
        assert_eq!(got, tx);
    }

    #[tokio::test]
    async fn test_p0_2_idempotent_relayer_and_submission_unknown() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let tx = format!("0x{}", "55".repeat(32));
        let idem = "batch-idem-001";
        let secret = "relayer-bearer-secret";
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let tx_clone = tx.clone();

        // 1. 200 OK, 2. retry same tx, 3. 400 DefiniteReject, 4. 503 Ambiguous, 5. dropped socket Ambiguous, 6. 429 Ambiguous (never unlock)
        tokio::spawn(async move {
            for step in 0..6 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let raw = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                if step == 4 {
                    drop(sock); // simulate lost reply / network drop after possible broadcast
                    continue;
                }
                let resp = match step {
                    0 | 1 => {
                        assert!(raw.contains("idempotency-key: batch-idem-001"), "missing Idempotency-Key: {raw}");
                        assert!(raw.contains("authorization: bearer relayer-bearer-secret"), "missing Bearer auth: {raw}");
                        let body = format!(r#"{{"txHash":"{tx_clone}"}}"#);
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                    }
                    2 => {
                        let body = r#"{"error":"invalid calldata"}"#;
                        format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                    }
                    5 => {
                        let body = r#"{"error":"rate limited"}"#;
                        format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                    }
                    _ => {
                        let body = r#"{"error":"upstream rpc timeout"}"#;
                        format!("HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                    }
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let http = reqwest::Client::new();
        let url = format!("http://{addr}/submit");
        let r0 = submit_batch_via_relayer_idempotent(&http, &url, Some(secret), idem, 84532, "0x1000000000000000000000000000000000000001", "0xde7b4662").await.unwrap();
        let r1 = submit_batch_via_relayer_idempotent(&http, &url, Some(secret), idem, 84532, "0x1000000000000000000000000000000000000001", "0xde7b4662").await.unwrap();
        assert_eq!(r0, tx);
        assert_eq!(r1, tx);

        let r2 = submit_batch_via_relayer_idempotent(&http, &url, Some(secret), idem, 84532, "0x1000000000000000000000000000000000000001", "0xde7b4662").await.unwrap_err();
        assert!(matches!(r2, RelayerSubmitError::DefiniteReject(_)), "expected DefiniteReject, got {r2:?}");

        let r3 = submit_batch_via_relayer_idempotent(&http, &url, Some(secret), idem, 84532, "0x1000000000000000000000000000000000000001", "0xde7b4662").await.unwrap_err();
        assert!(matches!(r3, RelayerSubmitError::Ambiguous(_)), "expected Ambiguous on 503, got {r3:?}");

        let r4 = submit_batch_via_relayer_idempotent(&http, &url, Some(secret), idem, 84532, "0x1000000000000000000000000000000000000001", "0xde7b4662").await.unwrap_err();
        assert!(matches!(r4, RelayerSubmitError::Ambiguous(_)), "expected Ambiguous on dropped socket, got {r4:?}");

        let r5 = submit_batch_via_relayer_idempotent(&http, &url, Some(secret), idem, 84532, "0x1000000000000000000000000000000000000001", "0xde7b4662").await.unwrap_err();
        assert!(matches!(r5, RelayerSubmitError::Ambiguous(_)), "expected Ambiguous on 429, got {r5:?}");

        // Unconfirmed 0x0 receipt MUST fail with insufficient confirmations, NOT "reverted"
        let factory = "0x1000000000000000000000000000000000000001";
        let calldata = "0xde7b4662";
        let unconf_err = validate_sweep_tx_match(
            &tx,
            84532,
            84532,
            factory,
            calldata,
            100,
            2,
            &serde_json::json!({ "hash": tx, "to": factory, "input": calldata }),
            &serde_json::json!({ "status": "0x0", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] }),
        )
        .unwrap_err();
        assert!(unconf_err.contains("confirmations"), "expected confirmations error before revert, got: {unconf_err}");
        let conf_rev_err = validate_sweep_tx_match(
            &tx,
            84532,
            84532,
            factory,
            calldata,
            102,
            2,
            &serde_json::json!({ "hash": tx, "to": factory, "input": calldata }),
            &serde_json::json!({ "status": "0x0", "to": factory, "transactionHash": tx, "blockNumber": "0x64", "logs": [] }),
        )
        .unwrap_err();
        assert!(conf_rev_err.contains("reverted"), "expected reverted error once confirmed, got: {conf_rev_err}");
    }
}
