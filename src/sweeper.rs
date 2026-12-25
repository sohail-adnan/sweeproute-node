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

/// Queries an EVM JSON-RPC node for `eth_getTransactionReceipt` and verifies `status`.
pub async fn fetch_receipt_status(http: &reqwest::Client, rpc_url: &str, tx_hash: &str) -> Result<Option<String>, String> {
    let resp = http
        .post(rpc_url)
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "eth_getTransactionReceipt",
            "params": [tx_hash]
        }))
        .send()
        .await
        .map_err(|e| format!("receipt RPC error: {e}"))?;
    let val: serde_json::Value = resp.json().await.map_err(|e| format!("receipt JSON error: {e}"))?;
    if let Some(err) = val.get("error") {
        return Err(format!("receipt RPC error: {err}"));
    }
    Ok(val.get("result").and_then(|r| r.get("status")).and_then(|s| s.as_str()).map(ToString::to_string))
}

/// Submits unsigned `sweepMany()` calldata to an external gas-only relayer service (`RELAYER_URL`).
/// The relayer pays gas only; `SweepFactory.sol` enforces salt-committed recipients and fees on-chain.
pub async fn submit_batch_via_relayer(
    http: &reqwest::Client,
    relayer_url: &str,
    chain_id: u64,
    factory_address: &str,
    calldata: &str,
) -> Result<String, String> {
    let resp = http
        .post(relayer_url)
        .json(&serde_json::json!({
            "chainId": chain_id,
            "to": factory_address,
            "value": "0",
            "data": calldata,
        }))
        .send()
        .await
        .map_err(|e| format!("relayer HTTP error: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("relayer rejected batch: HTTP {}", resp.status()));
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| format!("relayer JSON error: {e}"))?;
    let tx_hash = val
        .get("txHash")
        .and_then(|v| v.as_str())
        .ok_or("relayer response missing txHash")?;
    parse_bytes32(tx_hash)?;
    Ok(tx_hash.to_lowercase())
}

pub async fn run_sweeper_loop(
    db: NodeDb,
    factories: HashMap<u64, [u8; 20]>,
    mut shutdown: watch::Receiver<bool>,
) {
    let interval_secs: u64 = std::env::var("SWEEPER_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60)
        .clamp(10, 3600);
    let relayer_url = std::env::var("RELAYER_URL").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let http = reqwest::Client::builder().timeout(Duration::from_secs(15)).build().expect("sweeper http client");

    info!(interval_secs, relayer = relayer_url.is_some(), "SmartSweep batcher worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                for (&chain_id, factory) in &factories {
                    let factory_hex = crate::create2::format_eip55(factory);
                    let tenants: Vec<Uuid> = db.list_tenant_ids().await.unwrap_or_default();
                    for tid in tenants {
                        match db.queue_due_sweep_batch(chain_id as i64, &factory_hex, tid, false).await {
                            Ok(Some(batch)) => {
                                info!(batch_id = %batch.id, tenant = %tid, chain_id, items = batch.item_count, "queued SmartSweep batch");
                                if let (Some(url), Some(calldata)) = (relayer_url.as_deref(), batch.calldata.as_deref()) {
                                    match submit_batch_via_relayer(&http, url, chain_id, &factory_hex, calldata).await {
                                        Ok(tx_hash) => {
                                            let _ = db.mark_batch_submitted(tid, batch.id, &tx_hash).await;
                                            info!(batch_id = %batch.id, %tx_hash, "relayer submitted sweepMany()");
                                        }
                                        Err(e) => {
                                            warn!(batch_id = %batch.id, error = %e, "relayer submission failed; requeuing");
                                            let _ = db.requeue_failed_batch(tid, batch.id, Some(&e)).await;
                                        }
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(e) => warn!(chain_id, tenant = %tid, error = %e, "SmartSweep cycle error"),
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
}
