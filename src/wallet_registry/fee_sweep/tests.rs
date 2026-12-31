//! Tests for the platform fee auto-sweep trigger layer.

use super::{FeeSweepEvaluation, FeeSweepOutcome, PlatformFeeSweeper};
use crate::wallet_registry::allowance::FeeSource;
use crate::wallet_registry::{
    ChainKind, RegistryError, SignedWalletPolicy, Verification, WalletEntry, WalletKind,
    WalletRegistry, WalletScope, WalletStatus,
};
const COLLECTOR: &str = "0x1111111111111111111111111111111111111111";

fn main_wallet() -> WalletEntry {
    WalletEntry {
        id: "main-base".into(),
        scope: WalletScope::node_operator(),
        kind: WalletKind::Stablecoin {
            chain: ChainKind::Base,
        },
        identifier: COLLECTOR.into(),
        currency: "USDC".into(),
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

fn active_registry() -> WalletRegistry {
    let mut reg = WalletRegistry::new();
    reg.register("operator-1", main_wallet(), 1)
        .expect("register");
    reg.set_verification(
        "operator-1",
        "main-base",
        Verification::Attestation {
            by: "operator-1".into(),
            at: 2,
        },
        2,
    )
    .expect("verify");
    reg.set_status("operator-1", "main-base", WalletStatus::Verified, 3)
        .expect("verified");
    reg.set_status("operator-1", "main-base", WalletStatus::Active, 4)
        .expect("active");
    reg
}

fn caps_policy(epoch: u64, threshold: Option<u64>, hard: Option<u64>) -> SignedWalletPolicy {
    SignedWalletPolicy {
        wallet_id: "main-base".into(),
        merchant_id: None,
        limit_minor: None,
        paused: false,
        epoch,
        fee_sweep_threshold_minor: threshold,
        fee_sweep_hard_cap_minor: hard,
    }
}

struct OkSweeper;
impl PlatformFeeSweeper for OkSweeper {
    fn sweep_platform_fees(
        &self,
        _wallet_id: &str,
        _collector: &str,
        _amount_minor: u64,
    ) -> Result<String, String> {
        Ok("0xconfirmedsweep".to_string())
    }
}

struct FailSweeper;
impl PlatformFeeSweeper for FailSweeper {
    fn sweep_platform_fees(
        &self,
        _wallet_id: &str,
        _collector: &str,
        _amount_minor: u64,
    ) -> Result<String, String> {
        Err("node rejected the sweep transaction".to_string())
    }
}

#[test]
fn absent_policy_disables_autosweep_and_pause() {
    let mut reg = active_registry();
    reg.accrue_crypto_fee("system", "main-base", 9_999_999, None, None, 10)
        .expect("accrue");
    assert_eq!(
        reg.evaluate_fee_sweep("main-base"),
        FeeSweepEvaluation::Disabled
    );
    assert!(reg.may_create_new_invoice("main-base"));
    // The timer tick is a no-op while disabled.
    let seen = reg
        .run_fee_sweep_tick("main-base", COLLECTOR, &OkSweeper, 11)
        .expect("tick");
    assert_eq!(seen, FeeSweepEvaluation::Disabled);
    assert!(reg.fee_sweep_attempts().is_empty());
    assert_eq!(reg.accrued_uncollected_minor("main-base"), 9_999_999);
}

#[test]
fn unified_ledger_counts_both_sources_with_source_named() {
    let mut reg = active_registry();
    reg.approve_allowance("operator-1", "main-base", 100_000, 5)
        .expect("allowance");
    reg.pull_fee(
        "system",
        "main-base",
        2_000,
        "operator",
        None,
        Some("inv-1".into()),
        None,
        6,
    )
    .expect("fiat pull");
    reg.accrue_crypto_fee(
        "system",
        "main-base",
        3_000,
        Some("merchant-1".into()),
        Some("inv-2".into()),
        7,
    )
    .expect("crypto accrual");
    assert_eq!(reg.accrued_uncollected_minor("main-base"), 5_000);
    let pulls = reg.fee_pulls();
    assert_eq!(pulls[0].source, FeeSource::FiatAllowancePull);
    assert_eq!(pulls[1].source, FeeSource::CryptoSweepAccrual);
}

#[test]
fn threshold_sweep_settles_with_tx_ref_and_resets_accrual() {
    let mut reg = active_registry();
    reg.apply_signed_policy(&caps_policy(1, Some(1_000), Some(5_000)), 5)
        .expect("caps");
    reg.accrue_crypto_fee("system", "main-base", 900, None, None, 6)
        .expect("accrue");
    assert!(matches!(
        reg.evaluate_fee_sweep("main-base"),
        FeeSweepEvaluation::Collecting { .. }
    ));
    reg.accrue_crypto_fee("system", "main-base", 200, None, None, 7)
        .expect("accrue");
    assert_eq!(
        reg.evaluate_fee_sweep("main-base"),
        FeeSweepEvaluation::SweepDue {
            accrued_uncollected_minor: 1_100
        }
    );
    reg.run_fee_sweep_tick("main-base", COLLECTOR, &OkSweeper, 8)
        .expect("tick");
    assert_eq!(reg.accrued_uncollected_minor("main-base"), 0);
    assert!(reg.fee_pulls().iter().all(
        |r| r.settlement.as_ref().map(|s| s.sweep_tx_ref.as_str()) == Some("0xconfirmedsweep")
    ));
    assert_eq!(reg.fee_sweep_attempts().len(), 1);
    assert!(matches!(
        reg.fee_sweep_attempts()[0].outcome,
        FeeSweepOutcome::Succeeded { .. }
    ));
}

#[test]
fn hard_cap_pauses_new_invoices_until_sweep_lands() {
    let mut reg = active_registry();
    reg.apply_signed_policy(&caps_policy(1, Some(1_000), Some(5_000)), 5)
        .expect("caps");
    reg.accrue_crypto_fee("system", "main-base", 5_000, None, None, 6)
        .expect("accrue");
    assert!(!reg.may_create_new_invoice("main-base"));
    assert!(!reg.may_create_fiat_invoice("main-base"));
    // A failed sweep settles nothing and the pause holds.
    reg.run_fee_sweep_tick("main-base", COLLECTOR, &FailSweeper, 7)
        .expect("tick");
    assert!(!reg.may_create_new_invoice("main-base"));
    assert_eq!(reg.accrued_uncollected_minor("main-base"), 5_000);
    assert!(matches!(
        reg.fee_sweep_attempts()[0].outcome,
        FeeSweepOutcome::Failed { .. }
    ));
    assert!(reg.fee_pulls().iter().all(|r| r.settlement.is_none()));
    // The timer retries; when the sweep lands the gate reopens.
    reg.run_fee_sweep_tick("main-base", COLLECTOR, &OkSweeper, 8)
        .expect("tick");
    assert!(reg.may_create_new_invoice("main-base"));
    assert_eq!(reg.fee_sweep_attempts().len(), 2);
}

#[test]
fn invalid_caps_are_refused() {
    let mut reg = active_registry();
    // Hard cap below the threshold can never be satisfied.
    assert!(matches!(
        reg.apply_signed_policy(&caps_policy(1, Some(5_000), Some(1_000)), 5),
        Err(RegistryError::Invalid(_))
    ));
    // Only one cap set is not a policy: both or neither.
    assert!(matches!(
        reg.apply_signed_policy(&caps_policy(1, Some(5_000), None), 5),
        Err(RegistryError::Invalid(_))
    ));
}

#[test]
fn empty_collector_and_empty_tx_ref_never_settle() {
    let mut reg = active_registry();
    reg.apply_signed_policy(&caps_policy(1, Some(100), Some(500)), 5)
        .expect("caps");
    reg.accrue_crypto_fee("system", "main-base", 150, None, None, 6)
        .expect("accrue");
    assert!(matches!(
        reg.run_fee_sweep_tick("main-base", " ", &OkSweeper, 7),
        Err(RegistryError::Invalid(_))
    ));
    struct EmptyRefSweeper;
    impl PlatformFeeSweeper for EmptyRefSweeper {
        fn sweep_platform_fees(
            &self,
            _wallet_id: &str,
            _collector: &str,
            _amount_minor: u64,
        ) -> Result<String, String> {
            Ok(String::new())
        }
    }
    reg.run_fee_sweep_tick("main-base", COLLECTOR, &EmptyRefSweeper, 8)
        .expect("tick");
    assert_eq!(reg.accrued_uncollected_minor("main-base"), 150);
    assert!(matches!(
        reg.fee_sweep_attempts()[0].outcome,
        FeeSweepOutcome::Failed { .. }
    ));
}
