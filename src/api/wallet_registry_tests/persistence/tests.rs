//! Restart-survival proof for wallet-registry persistence
//! (migration 0032).
//!
//! The defect this guards: the registry used to live only
//! in node memory, so a restart lost the fee-pull ledger
//! the C45 gate dedupes on — a pull recorded just before a
//! restart, for an invoice not yet confirmed, would be
//! pulled a second time after the restart. This test builds
//! a registry through the production wiring (registration,
//! verification, activation, allowance approval, a signed
//! policy with fee-sweep caps, a crypto accrual, a failed
//! sweep attempt, and a fee pull through the shared gate's
//! recording entry point), drops the whole node state, and
//! rebuilds the registry from the database exactly as boot
//! does. Entries, allowances, the audit log, the sweep
//! attempt and both ledger records must come back intact,
//! and the gate must then refuse to pull the same invoice
//! twice: it returns the persisted pull instead.

use std::sync::Arc;

use uuid::Uuid;

use super::super::fiat_tests::test_db_url;
use super::super::test_state;
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::db::{NodeDb, WalletRegistryPersister};
use crate::wallet_registry::{
    ChainKind, FeeSource, PlatformFeeSweeper, Rail, SignedWalletPolicy, Verification, WalletEntry,
    WalletKind, WalletRegistry, WalletScope, WalletStatus,
};

const WALLET_ID: &str = "op-main-base";
const COLLECTOR: &str = "0x2000000000000000000000000000000000000002";
const CAP_MINOR: u64 = 10_000_000;
/// USD 1.00 flat + 1% of USD 1.20, as in the wiring tests.
const FEE_MINOR: u64 = 1_012_000;
const ACCRUAL_MINOR: u64 = 500;

struct FailingSweeper;

impl PlatformFeeSweeper for FailingSweeper {
    fn sweep_platform_fees(
        &self,
        _wallet_id: &str,
        _collector: &str,
        _amount_minor: u64,
    ) -> Result<String, String> {
        Err("stub sweeper: no chain in tests".to_string())
    }
}

/// The isolated database URL for `suffix`, rebuilt with the
/// same naming the isolated-test-db helper uses, so the
/// persister's own pool lands in the same database the
/// fixture created.
fn isolated_url(base: &str, suffix: &str) -> String {
    let (prefix, name) = base
        .rsplit_once('/')
        .expect("test db url has a database name");
    assert!(!name.contains('?'), "test db url carries no query");
    format!("{prefix}/{name}_{suffix}")
}

fn base_entry() -> WalletEntry {
    WalletEntry {
        id: WALLET_ID.to_string(),
        scope: WalletScope::node_operator(),
        kind: WalletKind::Stablecoin {
            chain: ChainKind::Base,
        },
        identifier: "0x1000000000000000000000000000000000000001".to_string(),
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

fn invoice_record(id: Uuid) -> crate::db::FiatInvoiceRecord {
    crate::db::FiatInvoiceRecord {
        id,
        tenant_id: Uuid::new_v4(),
        project_id: None,
        rail_account_id: Uuid::new_v4(),
        external_ref: "restart-order-1".to_string(),
        amount_fiat_minor: 10_050,
        currency: "INR".to_string(),
        amount_usd_micros: 1_200_000,
        txn_ref: String::new(),
        status: "awaiting_payment".to_string(),
        payer_utr: None,
        utr_reported_at: None,
        confirmation_method: None,
        confirmed_by: None,
        confirmed_at: None,
        created_at: time::OffsetDateTime::from_unix_timestamp(1_700_000_100)
            .expect("fixed timestamp"),
    }
}

/// Snapshot the state's registry through its installed
/// persister — the same write the wiring performs after a
/// mutation.
fn write_through(state: &crate::api::NodeState) {
    let snapshot = state.wallet_registry.lock().expect("registry lock").clone();
    state
        .wallet_persist
        .as_ref()
        .expect("persister installed")
        .sync_blocking(snapshot)
        .expect("write-through");
}

#[tokio::test]
async fn wallet_registry_state_survives_restart_with_fee_pull_dedupe() {
    let base_url = test_db_url();
    let suffix = format!("walletpersist_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&base_url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let persister = Arc::new(
        WalletRegistryPersister::new(&isolated_url(&base_url, &suffix))
            .expect("persister connects to the isolated db"),
    );

    // ── First lifetime: build the registry state ──────────
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        vec![7; 32],
    );
    {
        let state_mut = Arc::get_mut(&mut state).expect("unique test state");
        state_mut.db = db.clone();
        state_mut.wallet_persist = Some(Arc::clone(&persister));
    }
    let invoice_id = Uuid::new_v4();
    let audit_len_before;
    {
        let mut guard = state.wallet_registry.lock().expect("registry lock");
        guard
            .register("operator@test.local", base_entry(), 1_700_000_000)
            .expect("register");
        // A merchant-scope fiat entry rides along so the
        // scope, merchant-id and rail columns round-trip too,
        // not only the operator stablecoin shape the fee gate
        // pulls from.
        guard
            .register(
                "merchant@test.local",
                WalletEntry {
                    id: "merchant-iban-1".to_string(),
                    scope: WalletScope::Merchant {
                        merchant_id: "merchant-42".to_string(),
                        tenant_id: None,
                    },
                    kind: WalletKind::Fiat { rail: Rail::Iban },
                    identifier: "DE89370400440532013000".to_string(),
                    currency: "EUR".to_string(),
                    ..base_entry()
                },
                1_700_000_000,
            )
            .expect("register merchant fiat entry");
        guard
            .set_verification(
                "operator@test.local",
                WALLET_ID,
                Verification::Attestation {
                    by: "operator".to_string(),
                    at: 1_700_000_001,
                },
                1_700_000_001,
            )
            .expect("verify");
        guard
            .set_status(
                "operator@test.local",
                WALLET_ID,
                WalletStatus::Verified,
                1_700_000_002,
            )
            .expect("to verified");
        guard
            .set_status(
                "operator@test.local",
                WALLET_ID,
                WalletStatus::Active,
                1_700_000_003,
            )
            .expect("to active");
        guard
            .approve_allowance("operator@test.local", WALLET_ID, CAP_MINOR, 1_700_000_004)
            .expect("allowance");
        guard
            .apply_signed_policy(
                &SignedWalletPolicy {
                    wallet_id: WALLET_ID.to_string(),
                    merchant_id: None,
                    limit_minor: Some(2_000_000),
                    paused: false,
                    epoch: 1,
                    fee_sweep_threshold_minor: Some(100),
                    fee_sweep_hard_cap_minor: Some(1_000),
                },
                1_700_000_005,
            )
            .expect("signed policy");
        guard
            .accrue_crypto_fee(
                "watcher",
                WALLET_ID,
                ACCRUAL_MINOR,
                None,
                None,
                1_700_000_006,
            )
            .expect("accrual");
        guard
            .run_fee_sweep_tick(WALLET_ID, COLLECTOR, &FailingSweeper, 1_700_000_007)
            .expect("sweep tick records the failed attempt");
        audit_len_before = guard.audit().len();
    }
    // The CRUD-shaped mutations write through, as the
    // handlers do after each change.
    write_through(&state);

    // The fee pull goes through the shared gate's recording
    // entry point, which writes through itself before it
    // reports the pull.
    let invoice = invoice_record(invoice_id);
    let outcome = crate::api::record_fee_pull_on_confirm(&state, "operator@test.local", &invoice);
    assert_eq!(outcome["recorded"], true, "pull recorded: {outcome}");
    assert_eq!(outcome["amountMinor"], FEE_MINOR);
    let pull_seq = outcome["seq"].as_u64().expect("pull seq");

    // ── Restart: drop the state, rebuild from the DB ─────
    drop(state);
    let _ = std::fs::remove_dir_all(&secrets_dir);
    let loaded: WalletRegistry = db
        .load_wallet_registry()
        .await
        .expect("boot load rebuilds the registry");

    let entry = loaded
        .wallet_scoped(&WalletScope::node_operator(), WALLET_ID)
        .expect("entry survives");
    assert_eq!(entry.status, WalletStatus::Active);
    assert_eq!(entry.verification.label(), "attested");
    assert_eq!(entry.allowance_cap_minor, Some(CAP_MINOR));
    assert_eq!(
        entry.allowance_remaining_minor,
        Some(CAP_MINOR - FEE_MINOR),
        "the pull's allowance deduction survives"
    );
    assert_eq!(entry.limit_minor, Some(2_000_000));
    assert_eq!(entry.fee_sweep_threshold_minor, Some(100));
    assert_eq!(entry.fee_sweep_hard_cap_minor, Some(1_000));
    assert_eq!(entry.policy_epoch, 1);

    assert_eq!(loaded.entries().count(), 2, "both entries survive");
    let merchant_entry = loaded
        .wallet_scoped(
            &WalletScope::Merchant {
                merchant_id: "merchant-42".to_string(),
                tenant_id: None,
            },
            "merchant-iban-1",
        )
        .expect("merchant fiat entry survives");
    assert_eq!(
        merchant_entry.kind,
        WalletKind::Fiat { rail: Rail::Iban },
        "the fiat kind and rail survive"
    );
    assert_eq!(merchant_entry.currency, "EUR");

    assert_eq!(
        loaded.audit().len(),
        audit_len_before + 1,
        "audit survives, plus the pull's own entry"
    );
    assert!(loaded
        .audit()
        .iter()
        .any(|row| row.action == "wallet.fee_pull" && row.wallet_id == WALLET_ID));

    let pulls = loaded.fee_pulls();
    assert_eq!(pulls.len(), 2, "accrual and pull both survive");
    let accrual = &pulls[0];
    assert_eq!(accrual.source, FeeSource::CryptoSweepAccrual);
    assert_eq!(accrual.amount_minor, ACCRUAL_MINOR);
    assert!(accrual.settlement.is_none());
    let pull = &pulls[1];
    assert_eq!(pull.seq, pull_seq);
    assert_eq!(pull.source, FeeSource::FiatAllowancePull);
    assert_eq!(pull.amount_minor, FEE_MINOR);
    assert_eq!(
        pull.invoice_id.as_deref(),
        Some(invoice_id.to_string().as_str())
    );
    assert!(pull.fx.is_some(), "the stored FX rate survives");
    // The unified ledger counts every unsettled record —
    // the accrual and the fiat pull alike — as uncollected.
    assert_eq!(
        loaded.accrued_uncollected_minor(WALLET_ID),
        ACCRUAL_MINOR + FEE_MINOR
    );

    let attempts = loaded.fee_sweep_attempts();
    assert_eq!(attempts.len(), 1, "the failed sweep attempt survives");
    assert_eq!(attempts[0].amount_minor, ACCRUAL_MINOR);
    assert_eq!(attempts[0].collector, COLLECTOR);
    assert!(matches!(
        attempts[0].outcome,
        crate::wallet_registry::FeeSweepOutcome::Failed { .. }
    ));

    // ── Second lifetime: the gate must not pull twice ─────
    let (mut state2, secrets_dir2) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        vec![7; 32],
    );
    {
        let state_mut = Arc::get_mut(&mut state2).expect("unique test state");
        state_mut.db = db.clone();
        state_mut.wallet_persist = Some(Arc::clone(&persister));
        state_mut.wallet_registry = Arc::new(std::sync::Mutex::new(loaded));
    }
    assert!(
        crate::api::wallet_registry::fee_pull_recorded(&state2, invoice_id),
        "the dedupe record survives the restart"
    );
    let gated = crate::api::ensure_fee_pulled(&state2, "operator@test.local", &invoice)
        .expect("gate accepts the persisted pull");
    assert_eq!(gated["recorded"], true);
    assert_eq!(
        gated["seq"].as_u64(),
        Some(pull_seq),
        "the gate returns the persisted pull, not a new one"
    );
    {
        let guard = state2.wallet_registry.lock().expect("registry lock");
        assert_eq!(guard.fee_pulls().len(), 2, "no second pull was recorded");
        let entry = guard
            .wallet_scoped(&WalletScope::node_operator(), WALLET_ID)
            .expect("entry still present");
        assert_eq!(
            entry.allowance_remaining_minor,
            Some(CAP_MINOR - FEE_MINOR),
            "the allowance was not charged twice"
        );
    }
    let _ = std::fs::remove_dir_all(&secrets_dir2);
}
