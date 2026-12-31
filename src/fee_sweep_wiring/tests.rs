//! C46 wiring proofs: accrual from confirmed crypto sweeps,
//! the tick against the chain boundary's test doubles, the
//! collector resolution, and the OFF switch moving nothing.

use std::sync::{Arc, Mutex};

use uuid::Uuid;

use super::{
    accrue_fee_items, chain_kind_for, platform_fee_minor_for, production_fee_sweeper,
    resolve_collector, run_fee_sweep_loop, tick_fee_sweep, FeeSweepHandles,
};
use crate::db::SweepBatchFeeItem;
use crate::wallet_registry::{
    ChainKind, FeeSource, FeeSweepOutcome, PlatformFeeSweeper, SignedWalletPolicy, Verification,
    WalletEntry, WalletKind, WalletRegistry, WalletScope, WalletStatus,
};

const WALLET_ID: &str = "op-main-base";
const WALLET_ADDR: &str = "0x1000000000000000000000000000000000000001";
const COLLECTOR: &str = "0x2000000000000000000000000000000000000002";
const OPERATOR_COLLECTOR: &str = "0x3000000000000000000000000000000000000003";
const AT: u64 = 1_700_000_000;

/// The golden split terms of `tests/test_infra_smoke.rs`:
/// gross 100_000_000 at 6 decimals, USD 1.00 flat, 1%
/// platform, 2% operator → platform fee exactly 2_000_000.
fn golden_item() -> SweepBatchFeeItem {
    SweepBatchFeeItem {
        payment_id: Uuid::from_u128(11),
        project_id: Uuid::from_u128(22),
        chain_id: 84532,
        gross_amount: "100000000".to_string(),
        expected_decimals: 6,
        flat_fee_usd_micros: 1_000_000,
        platform_fee_bps: 100,
        operator_fee_bps: 200,
        operator_collector: OPERATOR_COLLECTOR.to_string(),
    }
}

fn main_wallet(chain: ChainKind) -> WalletEntry {
    WalletEntry {
        id: WALLET_ID.to_string(),
        scope: WalletScope::node_operator(),
        kind: WalletKind::Stablecoin { chain },
        identifier: WALLET_ADDR.to_string(),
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
    }
}

fn active_registry(chain: ChainKind) -> WalletRegistry {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", main_wallet(chain), 1)
        .expect("register");
    reg.set_verification(
        "operator-1",
        WALLET_ID,
        Verification::Attestation {
            by: "operator-1".to_string(),
            at: 2,
        },
        2,
    )
    .expect("verify");
    reg.set_status("operator-1", WALLET_ID, WalletStatus::Verified, 3)
        .expect("verified");
    reg.set_status("operator-1", WALLET_ID, WalletStatus::Active, 4)
        .expect("active");
    reg
}

fn apply_caps(reg: &mut WalletRegistry, threshold: u64, hard_cap: u64) {
    reg.apply_signed_policy(
        &SignedWalletPolicy {
            wallet_id: WALLET_ID.to_string(),
            merchant_id: None,
            limit_minor: None,
            paused: false,
            epoch: 1,
            fee_sweep_threshold_minor: Some(threshold),
            fee_sweep_hard_cap_minor: Some(hard_cap),
        },
        5,
    )
    .expect("caps policy");
}

fn handles(reg: WalletRegistry) -> FeeSweepHandles {
    FeeSweepHandles::new(Arc::new(Mutex::new(reg)), None)
}

/// Chain-boundary double: records every call, then succeeds
/// with a fixed transaction reference or fails with a fixed
/// reason, as the test sets it.
struct RecordingSweeper {
    calls: Mutex<Vec<(String, String, u64)>>,
    outcome: Result<String, String>,
}

impl RecordingSweeper {
    fn ok() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            outcome: Ok("0xfee5weep".to_string()),
        }
    }
    fn failing() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            outcome: Err("chain unavailable (test double)".to_string()),
        }
    }
    fn call_count(&self) -> usize {
        self.calls.lock().expect("calls lock").len()
    }
}

impl PlatformFeeSweeper for RecordingSweeper {
    fn sweep_platform_fees(
        &self,
        wallet_id: &str,
        collector: &str,
        amount_minor: u64,
    ) -> Result<String, String> {
        self.calls.lock().expect("calls lock").push((
            wallet_id.to_string(),
            collector.to_string(),
            amount_minor,
        ));
        self.outcome.clone()
    }
}

#[test]
fn c46_platform_fee_matches_the_core_golden_split() {
    // The accrual recomputes the split the factory executed:
    // same terms, same core quote, same platform fee as the
    // golden snapshot pins.
    assert_eq!(platform_fee_minor_for(&golden_item()), Some(2_000_000));
    // Zero platform terms accrue nothing.
    let mut zero = golden_item();
    zero.flat_fee_usd_micros = 0;
    zero.platform_fee_bps = 0;
    zero.operator_fee_bps = 0;
    assert_eq!(platform_fee_minor_for(&zero), None);
    // Unparseable amounts and addresses compute nothing.
    let mut garbage = golden_item();
    garbage.gross_amount = "not-a-number".to_string();
    assert_eq!(platform_fee_minor_for(&garbage), None);
    let mut bad_addr = golden_item();
    bad_addr.operator_collector = "0x123".to_string();
    assert_eq!(platform_fee_minor_for(&bad_addr), None);
}

#[test]
fn c46_chain_families_map_to_registry_chain_kinds() {
    assert_eq!(chain_kind_for(8453), Some(ChainKind::Base));
    assert_eq!(chain_kind_for(84532), Some(ChainKind::Base));
    assert_eq!(chain_kind_for(56), Some(ChainKind::Bsc));
    assert_eq!(chain_kind_for(97), Some(ChainKind::Bsc));
    assert_eq!(chain_kind_for(1), None);
}

#[test]
fn c46_accrual_lands_in_the_unified_ledger() {
    let mut reg = active_registry(ChainKind::Base);
    let summary = accrue_fee_items(&mut reg, &[golden_item()], AT);
    assert_eq!(summary.accrued, 1);
    assert_eq!(summary.total_minor, 2_000_000);
    assert_eq!(summary.duplicates, 0);
    assert_eq!(summary.skipped, 0);
    let pulls = reg.fee_pulls();
    assert_eq!(pulls.len(), 1);
    let record = &pulls[0];
    assert_eq!(record.source, FeeSource::CryptoSweepAccrual);
    assert_eq!(record.wallet_id, WALLET_ID);
    assert_eq!(record.amount_minor, 2_000_000);
    assert_eq!(
        record.merchant_id.as_deref(),
        Some(Uuid::from_u128(22).to_string().as_str())
    );
    assert_eq!(
        record.invoice_id.as_deref(),
        Some(Uuid::from_u128(11).to_string().as_str())
    );
    assert!(record.settlement.is_none());
    // The accrued total is what the caps evaluate against.
    assert_eq!(reg.accrued_uncollected_minor(WALLET_ID), 2_000_000);
}

#[test]
fn c46_accrual_is_idempotent_per_payment() {
    let mut reg = active_registry(ChainKind::Base);
    let first = accrue_fee_items(&mut reg, &[golden_item()], AT);
    assert_eq!(first.accrued, 1);
    // A second confirmation path reporting the same batch
    // (or a reconcile replay) must never accrue twice.
    let second = accrue_fee_items(&mut reg, &[golden_item()], AT + 60);
    assert_eq!(second.accrued, 0);
    assert_eq!(second.duplicates, 1);
    assert_eq!(reg.fee_pulls().len(), 1);
    assert_eq!(reg.accrued_uncollected_minor(WALLET_ID), 2_000_000);
}

#[test]
fn c46_accrual_skips_items_it_cannot_book() {
    let mut reg = active_registry(ChainKind::Base);
    // A BSC item has no operator main wallet in this registry.
    let mut bsc = golden_item();
    bsc.chain_id = 97;
    bsc.payment_id = Uuid::from_u128(31);
    // An unknown chain family is not an EVM factory chain.
    let mut unknown = golden_item();
    unknown.chain_id = 1;
    unknown.payment_id = Uuid::from_u128(32);
    let summary = accrue_fee_items(&mut reg, &[bsc, unknown], AT);
    assert_eq!(summary.accrued, 0);
    assert_eq!(summary.skipped, 2);
    assert_eq!(reg.fee_pulls().len(), 0);
    // And with no wallet at all, even a good item skips.
    let mut empty = WalletRegistry::new();
    let summary = accrue_fee_items(&mut empty, &[golden_item()], AT);
    assert_eq!(summary.accrued, 0);
    assert_eq!(summary.skipped, 1);
}

#[test]
fn c46_tick_sweeps_at_threshold_and_records_the_attempt() {
    let mut reg = active_registry(ChainKind::Base);
    apply_caps(&mut reg, 1_000_000, 10_000_000);
    let accrual = accrue_fee_items(&mut reg, &[golden_item()], AT);
    assert_eq!(accrual.accrued, 1);
    let handles = handles(reg);
    let sweeper = RecordingSweeper::ok();
    let summary = tick_fee_sweep(
        &handles,
        &sweeper,
        &|_| Some(COLLECTOR.to_string()),
        AT + 60,
    );
    assert_eq!(summary.evaluated, 1);
    assert_eq!(summary.attempts, 1);
    assert_eq!(sweeper.call_count(), 1);
    let guard = handles.registry.lock().expect("registry lock");
    let attempts = guard.fee_sweep_attempts();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].wallet_id, WALLET_ID);
    assert_eq!(attempts[0].collector, COLLECTOR);
    assert_eq!(attempts[0].amount_minor, 2_000_000);
    assert_eq!(
        attempts[0].outcome,
        FeeSweepOutcome::Succeeded {
            sweep_tx_ref: "0xfee5weep".to_string()
        }
    );
    // Settled by the confirmed reference: nothing uncollected.
    assert_eq!(guard.accrued_uncollected_minor(WALLET_ID), 0);
    assert!(guard.fee_pulls()[0].settlement.is_some());
}

#[test]
fn c46_tick_records_a_failed_attempt_and_settles_nothing() {
    let mut reg = active_registry(ChainKind::Base);
    apply_caps(&mut reg, 1_000_000, 10_000_000);
    accrue_fee_items(&mut reg, &[golden_item()], AT);
    let handles = handles(reg);
    let sweeper = RecordingSweeper::failing();
    let summary = tick_fee_sweep(
        &handles,
        &sweeper,
        &|_| Some(COLLECTOR.to_string()),
        AT + 60,
    );
    assert_eq!(summary.attempts, 1);
    let guard = handles.registry.lock().expect("registry lock");
    let attempts = guard.fee_sweep_attempts();
    assert_eq!(attempts.len(), 1);
    assert_eq!(
        attempts[0].outcome,
        FeeSweepOutcome::Failed {
            reason: "chain unavailable (test double)".to_string()
        }
    );
    // A failure settles nothing and the next tick retries.
    assert_eq!(guard.accrued_uncollected_minor(WALLET_ID), 2_000_000);
    assert!(guard.fee_pulls()[0].settlement.is_none());
}

#[test]
fn c46_tick_below_threshold_and_without_collector_moves_nothing() {
    let mut reg = active_registry(ChainKind::Base);
    apply_caps(&mut reg, 3_000_000, 10_000_000);
    accrue_fee_items(&mut reg, &[golden_item()], AT);
    let handles = handles(reg);
    let sweeper = RecordingSweeper::ok();
    // Below the signed threshold: evaluated, no attempt.
    let summary = tick_fee_sweep(
        &handles,
        &sweeper,
        &|_| Some(COLLECTOR.to_string()),
        AT + 60,
    );
    assert_eq!(summary.evaluated, 1);
    assert_eq!(summary.attempts, 0);
    assert_eq!(sweeper.call_count(), 0);
    // No collector resolved for the wallet's chain: skipped.
    let summary = tick_fee_sweep(&handles, &sweeper, &|_| None, AT + 120);
    assert_eq!(summary.evaluated, 0);
    assert_eq!(summary.attempts, 0);
    assert_eq!(sweeper.call_count(), 0);
}

#[test]
fn c46_resolve_collector_uses_the_configured_chain_pin() {
    let entry = main_wallet(ChainKind::Base);
    // The node serves Base Sepolia only, with a pin.
    let configured = vec![(84532_u64, Some(COLLECTOR.to_string()))];
    assert_eq!(
        resolve_collector(&entry, &configured).as_deref(),
        Some(COLLECTOR)
    );
    // A configured chain without a pin resolves nothing.
    let configured = vec![(84532_u64, None)];
    assert_eq!(resolve_collector(&entry, &configured), None);
    // A blank pin is no pin.
    let configured = vec![(84532_u64, Some("  ".to_string()))];
    assert_eq!(resolve_collector(&entry, &configured), None);
    // A BSC pin does not serve a Base wallet.
    let configured = vec![(97_u64, Some(COLLECTOR.to_string()))];
    assert_eq!(resolve_collector(&entry, &configured), None);
    // Non-EVM wallets have no signed collector channel.
    let btc = main_wallet(ChainKind::Bitcoin);
    let configured = vec![(84532_u64, Some(COLLECTOR.to_string()))];
    assert_eq!(resolve_collector(&btc, &configured), None);
}

#[tokio::test]
async fn c46_loop_with_the_switch_off_moves_nothing() {
    let mut reg = active_registry(ChainKind::Base);
    apply_caps(&mut reg, 1_000_000, 10_000_000);
    accrue_fee_items(&mut reg, &[golden_item()], AT);
    let handles = handles(reg);
    let sweeper = Arc::new(RecordingSweeper::ok());
    let (_tx, rx) = tokio::sync::watch::channel(false);
    // The production seam is empty today, and the switch is
    // off: either way the loop returns at once, calls no
    // sweeper, records no attempt and settles nothing.
    assert!(production_fee_sweeper().is_none());
    run_fee_sweep_loop(
        handles.clone(),
        Some(sweeper.clone() as Arc<dyn PlatformFeeSweeper + Send + Sync>),
        false,
        60,
        vec![(84532, Some(COLLECTOR.to_string()))],
        rx,
    )
    .await;
    assert_eq!(sweeper.call_count(), 0);
    let guard = handles.registry.lock().expect("registry lock");
    assert_eq!(guard.fee_sweep_attempts().len(), 0);
    assert_eq!(guard.accrued_uncollected_minor(WALLET_ID), 2_000_000);
}

#[tokio::test]
async fn c46_loop_ticks_when_enabled_with_a_sweeper() {
    let mut reg = active_registry(ChainKind::Base);
    apply_caps(&mut reg, 1_000_000, 10_000_000);
    accrue_fee_items(&mut reg, &[golden_item()], AT);
    let handles = handles(reg);
    let sweeper = Arc::new(RecordingSweeper::ok());
    let (tx, rx) = tokio::sync::watch::channel(false);
    let loop_handles = handles.clone();
    let loop_sweeper = sweeper.clone() as Arc<dyn PlatformFeeSweeper + Send + Sync>;
    let task = tokio::spawn(async move {
        run_fee_sweep_loop(
            loop_handles,
            Some(loop_sweeper),
            true,
            1,
            vec![(84532, Some(COLLECTOR.to_string()))],
            rx,
        )
        .await;
    });
    // The interval's first tick is immediate; wait until the
    // attempt lands, then shut the loop down.
    let mut attempts = 0;
    for _ in 0..100 {
        attempts = handles
            .registry
            .lock()
            .expect("registry lock")
            .fee_sweep_attempts()
            .len();
        if attempts > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(attempts, 1);
    assert_eq!(sweeper.call_count(), 1);
    tx.send(true).expect("shutdown send");
    task.await.expect("loop task");
    let guard = handles.registry.lock().expect("registry lock");
    assert_eq!(guard.accrued_uncollected_minor(WALLET_ID), 0);
}
