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
            min_net_amount: 0,
        });
    }
    Ok((encode_sweep_many_calldata(&items)?, total))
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
                    let factory_hex = crate::create2::format_eip55(factory);
                    let tenants: Vec<Uuid> = db.list_tenant_ids().await.unwrap_or_default();
                    for tid in tenants {
                        match db.queue_due_sweep_batch(chain_id as i64, &factory_hex, tid, false).await {
                            Ok(Some(batch)) => {
                                info!(batch_id = %batch.id, tenant = %tid, chain_id, items = batch.item_count, "queued SmartSweep batch");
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
                min_gross_amount: 0,
            },
            min_net_amount: 0,
        };
        let too_many = vec![item; MAX_BATCH_SIZE + 1];
        assert!(encode_sweep_many_calldata(&too_many).is_err());
    }
}
