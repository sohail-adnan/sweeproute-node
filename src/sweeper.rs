//! Automated SmartSweep batcher & unsigned `SweepFactory.sweepMany()` calldata builder.
//! Never requires custody keys — produces auditable, permissionless batch calldata.

use std::{collections::HashMap, time::Duration};

use chrono::{DateTime, Utc};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::{
    create2::{keccak256, parse_address, parse_bytes32, ZERO_ADDRESS},
    db::{NodeDb, SweepCandidate},
};

const SWEEP_ITEM_SIG: &str = "(address,address,bytes32,address,uint256,(address,uint32,uint16,uint16,uint64,uint256,bytes))";

#[derive(Debug, Clone)]
pub struct SweepBatchItem {
    pub recipient: [u8; 20],
    pub operator_collector: [u8; 20],
    pub order_id: [u8; 32],
    pub token: [u8; 20],
    pub min_net_amount: u128,
}

fn push_addr(buf: &mut Vec<u8>, addr: &[u8; 20]) {
    buf.extend_from_slice(&[0u8; 12]);
    buf.extend_from_slice(addr);
}

fn push_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&[0u8; 24]);
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u128(buf: &mut Vec<u8>, v: u128) {
    buf.extend_from_slice(&[0u8; 16]);
    buf.extend_from_slice(&v.to_be_bytes());
}

fn encode_sweep_item(item: &SweepBatchItem) -> Vec<u8> {
    let mut buf = Vec::with_capacity(448);
    // SweepItem head (6 words = 192 bytes)
    push_addr(&mut buf, &item.recipient);
    push_addr(&mut buf, &item.operator_collector);
    buf.extend_from_slice(&item.order_id);
    push_addr(&mut buf, &item.token);
    push_u128(&mut buf, item.min_net_amount);
    push_u64(&mut buf, 192);
    // Empty FeePolicy (fallback permissionlessly to on-chain default $1 + 1%)
    push_addr(&mut buf, &ZERO_ADDRESS);
    push_u64(&mut buf, 0);
    push_u64(&mut buf, 0);
    push_u64(&mut buf, 0);
    push_u64(&mut buf, 0);
    push_u64(&mut buf, 0);
    push_u64(&mut buf, 224);
    push_u64(&mut buf, 0); // empty signature bytes
    buf
}

/// Encodes `SweepFactory.sweepMany(SweepItem[])` byte-for-byte matching `SweepFactory.sol`.
pub fn encode_sweep_many_calldata(items: &[SweepBatchItem]) -> String {
    let sig = format!("sweepMany({SWEEP_ITEM_SIG}[])");
    let hash = keccak256(sig.as_bytes());
    let mut out = Vec::new();
    out.extend_from_slice(&hash[0..4]);
    push_u64(&mut out, 32);
    push_u64(&mut out, items.len() as u64);

    let encoded: Vec<Vec<u8>> = items.iter().map(encode_sweep_item).collect();
    let mut next_offset = (items.len() * 32) as u64;
    for e in &encoded {
        push_u64(&mut out, next_offset);
        next_offset += e.len() as u64;
    }
    for e in encoded {
        out.extend_from_slice(&e);
    }
    format!("0x{}", hex::encode(out))
}

/// Decides whether a group of ready deposits for a `(project, chain, token)` meets SmartSweep rules.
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
        let recipient = parse_address(&c.recipient_address)?;
        let operator_collector = parse_address(&c.operator_collector)?;
        let order_id = parse_bytes32(&c.order_id_bytes32)?;
        let token = parse_address(&c.token_address)?;
        let amt: u128 = c
            .received_amount
            .parse()
            .map_err(|_| format!("invalid received_amount: {}", c.received_amount))?;
        total = total.saturating_add(amt);
        items.push(SweepBatchItem {
            recipient,
            operator_collector,
            order_id,
            token,
            min_net_amount: 0,
        });
    }
    Ok((encode_sweep_many_calldata(&items), total))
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

    info!(interval_secs, "SmartSweep batcher worker started");
    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                for (&chain_id, factory) in &factories {
                    let factory_hex = format!("0x{}", hex::encode(factory));
                    match db.queue_due_sweep_batch(chain_id as i64, &factory_hex, None, false).await {
                        Ok(Some(batch)) => {
                            info!(
                                batch_id = %batch.id,
                                chain_id,
                                items = batch.item_count,
                                "queued automated SmartSweep batch"
                            );
                        }
                        Ok(None) => {}
                        Err(e) => warn!(chain_id, error = %e, "SmartSweep cycle error"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_respects_min_amount_and_max_wait() {
        let now = Utc::now();
        let recent = Some(now - chrono::Duration::seconds(60));
        let old = Some(now - chrono::Duration::seconds(7200));

        assert!(!should_trigger_sweep(0, 100, 3600, None, now, true));
        assert!(should_trigger_sweep(50, 100, 3600, recent, now, true));
        assert!(!should_trigger_sweep(50, 100, 3600, recent, now, false));
        assert!(should_trigger_sweep(100, 100, 3600, recent, now, false));
        assert!(should_trigger_sweep(50, 100, 3600, old, now, false));
    }

    #[test]
    fn encodes_valid_word_aligned_sweep_many_calldata() {
        let item = SweepBatchItem {
            recipient: [1u8; 20],
            operator_collector: ZERO_ADDRESS,
            order_id: [9u8; 32],
            token: [2u8; 20],
            min_net_amount: 48_500_000,
        };
        let calldata = encode_sweep_many_calldata(&[item.clone(), item]);
        assert!(calldata.starts_with("0x"));
        assert_eq!((calldata.len() - 2) % 64, 8);
    }
}
