//! Fee auto-sweep production wiring (C46): the seams between
//! the wallet registry's fee auto-sweep trigger layer
//! (`crate::wallet_registry::fee_sweep`, item H) and the rest
//! of the node. The registry module is the accounting and
//! policy layer; this module is the wiring layer its docs
//! point at. It owns exactly three things:
//!
//! - **Accrual on real sweep confirmation.** When a crypto
//!   sweep batch is confirmed — by the sweeper loop's verified
//!   receipt path, by the manual confirm route, or by the
//!   C8.E4 reconciliation proof — the platform fee of every
//!   batch item is recomputed from the item's stored deposit
//!   terms through shared core (the same `quote_split` inputs
//!   the batch calldata was built from) and recorded in the
//!   unified fee ledger through
//!   [`WalletRegistry::accrue_crypto_fee`]. Accrual is
//!   accounting only: the factory already paid the platform
//!   fee on chain at sweep time. Accrual never blocks or
//!   reverses a confirmation — the on-chain sweep is the money
//!   truth, and a failed accrual is logged, never hidden.
//! - **The periodic tick.** [`run_fee_sweep_loop`] follows
//!   the node's background-worker shape (interval plus the
//!   shared shutdown watch) and calls
//!   [`WalletRegistry::run_fee_sweep_tick`] once per interval
//!   for every operator main wallet, resolving the platform
//!   collector from the central `PLATFORM_COLLECTOR_<chainId>`
//!   pins for the chains this node is configured for. The
//!   tick is OFF unless `FEE_SWEEP_ENABLED` is exactly `true`
//!   in central config (C46), and its interval is
//!   `FEE_SWEEP_INTERVAL_SECS` (default 60, the one-minute
//!   timer of `docs/fee-auto-sweep.md`).
//! - **The production sweeper seam.**
//!   [`production_fee_sweeper`] is where a
//!   [`PlatformFeeSweeper`] backed by the chain layer plugs
//!   in. It returns `None` today, for the exact reasons in
//!   its documentation; the tick loop therefore does not
//!   start even when enabled, and says so in the log. No
//!   placeholder sweeper is shipped: a sweep that cannot
//!   really move funds must never be recorded as one that
//!   did.
//!
//! Signed wallet policies (limits, pauses, the fee-sweep
//! caps) are applied by the registry's
//! `apply_signed_policy`, but they cannot yet ARRIVE: the
//! signed-config channel cannot carry them at the pinned
//! shared-core revision (see CONTRACTS.md C46 for the exact
//! gap). Until the channel exists, caps reach the registry
//! only through the operator API, and with no caps applied
//! the tick's evaluation is `Disabled` by design — no
//! auto-sweep and no pause, stated plainly.
//!
//! Persistence: every mutation this module makes is written
//! through the migration-0032 persister as a full registry
//! snapshot, exactly like the API layer's mutations. The
//! sync is idempotent over the whole registry, so a failed
//! write is repaired by the next successful one.

use std::sync::{Arc, Mutex};

use tokio::sync::watch;
use tracing::{info, warn};
use uuid::Uuid;

use sweeproute_core::evm::{parse_address, ZERO_ADDRESS};

use crate::db::{NodeDb, SweepBatchFeeItem, WalletRegistryPersister};
use crate::wallet_registry::{
    ChainKind, FeeSource, PlatformFeeSweeper, WalletEntry, WalletKind, WalletRegistry,
    WalletRegistryView, WalletScope,
};

/// The registry handle plus its write-through persister,
/// shared by every confirmation path and by the tick loop.
/// `persister` is `None` only in hand-built test states;
/// production startup always installs one (fail-closed).
#[derive(Clone)]
pub struct FeeSweepHandles {
    registry: Arc<Mutex<WalletRegistry>>,
    persister: Option<Arc<WalletRegistryPersister>>,
}

impl FeeSweepHandles {
    /// Bundle the shared registry with its persister.
    #[must_use]
    pub fn new(
        registry: Arc<Mutex<WalletRegistry>>,
        persister: Option<Arc<WalletRegistryPersister>>,
    ) -> Self {
        Self {
            registry,
            persister,
        }
    }

    /// Write one full registry snapshot through the
    /// persister. A failure is logged and left standing in
    /// memory: the sync is a whole-registry snapshot, so the
    /// next successful write (any later mutation, from any
    /// path) repairs it.
    pub fn persist_snapshot(&self, snapshot: WalletRegistry) {
        if let Some(persister) = &self.persister
            && let Err(e) = persister.sync_blocking(snapshot)
        {
            warn!(
                error = %e,
                "fee auto-sweep wiring: registry snapshot could not be persisted; \
                 the in-memory ledger stands and the next mutation re-syncs the whole registry"
            );
        }
    }

    /// Record the platform-fee accrual for one confirmed
    /// sweep batch: fetch the batch's fee items, accrue each
    /// item's platform fee into the unified ledger against
    /// the operator's main wallet for the item's chain, and
    /// persist. Idempotent per payment (an item already
    /// accrued is counted as a duplicate and never accrued
    /// twice), so every confirmation path may call this and
    /// a repeated call is harmless. A read or accrual
    /// failure is logged; it never propagates, because the
    /// batch's on-chain confirmation is already the truth
    /// and must not be blocked by an accounting write.
    pub async fn accrue_confirmed_batch(&self, db: &NodeDb, batch_id: Uuid, at: u64) {
        let items = match db.list_sweep_batch_fee_items(batch_id).await {
            Ok(items) => items,
            Err(e) => {
                warn!(
                    batch_id = %batch_id,
                    error = %e,
                    "fee accrual skipped: confirmed batch fee items unreadable (the confirmation itself stands)"
                );
                return;
            }
        };
        if items.is_empty() {
            return;
        }
        let mut snapshot = None;
        let summary = {
            let Ok(mut guard) = self.registry.lock() else {
                warn!(
                    batch_id = %batch_id,
                    "fee accrual skipped: wallet registry lock poisoned"
                );
                return;
            };
            let summary = accrue_fee_items(&mut guard, &items, at);
            if summary.accrued > 0 {
                snapshot = Some(guard.clone());
            }
            summary
        };
        if let Some(snapshot) = snapshot {
            self.persist_snapshot(snapshot);
        }
        if summary.accrued > 0 || summary.duplicates > 0 || summary.skipped > 0 {
            info!(
                batch_id = %batch_id,
                accrued = summary.accrued,
                total_minor = summary.total_minor,
                duplicates = summary.duplicates,
                skipped = summary.skipped,
                "platform fees accrued for confirmed sweep batch"
            );
        }
    }
}

/// The registry chain kind for an EVM chain id, for the two
/// chain families the factory sweeps on. Any other chain id
/// has no factory batch and no main-wallet accrual.
#[must_use]
pub fn chain_kind_for(chain_id: i64) -> Option<ChainKind> {
    match chain_id {
        8453 | 84532 => Some(ChainKind::Base),
        56 | 97 => Some(ChainKind::Bsc),
        _ => None,
    }
}

/// The platform fee, in token minor units, that the factory
/// split out of one batch item — recomputed by shared core
/// from the item's stored terms through the one
/// `SplitRequest` construction the batch builder and this
/// accrual share ([`crate::fee_terms::split_for_terms`]),
/// so the accrual can never drift from the executed split.
/// `None` when the fee cannot be computed or is not a real
/// accrual: unparseable terms, a split core refuses, an
/// unsweepable split (refused at batch build time, so its
/// presence here means the terms changed under a confirmed
/// batch — skip, never invent), a zero platform fee, or a
/// fee too large for the ledger's minor-unit type.
#[must_use]
pub fn platform_fee_minor_for(item: &SweepBatchFeeItem) -> Option<u64> {
    let amount: u128 = item.gross_amount.parse().ok()?;
    let operator_collector = parse_address(&item.operator_collector).ok()?;
    let split = crate::fee_terms::split_for_terms(
        amount,
        u8::try_from(item.expected_decimals).ok()?,
        u32::try_from(item.flat_fee_usd_micros).ok()?,
        u16::try_from(item.platform_fee_bps).ok()?,
        u16::try_from(item.operator_fee_bps).ok()?,
        operator_collector != ZERO_ADDRESS,
    )
    .ok()?;
    if !split.sweepable || split.platform_fee == 0 {
        return None;
    }
    u64::try_from(split.platform_fee).ok()
}

/// Outcome of one batch accrual pass over the fee items.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AccrueSummary {
    /// Items newly accrued into the ledger.
    pub accrued: usize,
    /// Items already accrued (idempotent re-delivery).
    pub duplicates: usize,
    /// Items skipped: unknown chain family, uncomputable or
    /// zero fee, no operator main wallet registered for the
    /// chain, or a registry refusal.
    pub skipped: usize,
    /// Sum of the newly accrued platform fees, minor units.
    pub total_minor: u64,
}

/// Accrue every computable item of one confirmed batch into
/// `registry`'s unified fee ledger, against the operator's
/// main wallet for each item's chain, naming the merchant
/// (the payment's project) and the invoice (the payment).
/// Pure registry work: no IO, no clock — the caller supplies
/// the timestamp and persists the result.
pub fn accrue_fee_items(
    registry: &mut WalletRegistry,
    items: &[SweepBatchFeeItem],
    at: u64,
) -> AccrueSummary {
    let mut summary = AccrueSummary::default();
    for item in items {
        let payment_id = item.payment_id.to_string();
        let already_accrued = registry.fee_pulls().iter().any(|record| {
            record.source == FeeSource::CryptoSweepAccrual
                && record.invoice_id.as_deref() == Some(payment_id.as_str())
        });
        if already_accrued {
            summary.duplicates += 1;
            continue;
        }
        let Some(kind) = chain_kind_for(item.chain_id) else {
            summary.skipped += 1;
            continue;
        };
        let Some(fee) = platform_fee_minor_for(item) else {
            summary.skipped += 1;
            continue;
        };
        let Some(wallet) = registry.main_wallet(None, kind) else {
            summary.skipped += 1;
            continue;
        };
        let wallet_id = wallet.id.clone();
        match registry.accrue_crypto_fee(
            "sweep-confirmation",
            &wallet_id,
            fee,
            Some(item.project_id.to_string()),
            Some(payment_id),
            at,
        ) {
            Ok(_) => {
                summary.accrued += 1;
                summary.total_minor = summary.total_minor.saturating_add(fee);
            }
            Err(_) => summary.skipped += 1,
        }
    }
    summary
}

/// Outcome of one tick pass over the operator main wallets.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TickSummary {
    /// Operator main wallets evaluated against their caps.
    pub evaluated: usize,
    /// Sweep attempts recorded by this pass (successes and
    /// failures alike; the registry's attempt ledger holds
    /// each outcome verbatim).
    pub attempts: usize,
}

/// One fee auto-sweep tick: for every operator-scope main
/// stablecoin wallet, resolve its platform collector and run
/// the registry's tick, which evaluates the signed caps and
/// sweeps only at or above the threshold. Wallets with no
/// collector pin for their chain family are skipped — the
/// registry tick itself refuses an empty collector, and a
/// wallet on a chain this node does not serve has nothing
/// to sweep through this node. When any attempt was
/// recorded, the registry snapshot is persisted.
pub fn tick_fee_sweep(
    handles: &FeeSweepHandles,
    sweeper: &dyn PlatformFeeSweeper,
    collector_for: &dyn Fn(&WalletEntry) -> Option<String>,
    at: u64,
) -> TickSummary {
    let mut summary = TickSummary::default();
    let snapshot = {
        let Ok(mut guard) = handles.registry.lock() else {
            return summary;
        };
        let wallets: Vec<WalletEntry> = guard
            .entries()
            .filter(|entry| {
                matches!(entry.scope, WalletScope::Operator { .. })
                    && matches!(entry.kind, WalletKind::Stablecoin { .. })
            })
            .cloned()
            .collect();
        let attempts_before = guard.fee_sweep_attempts().len();
        for entry in &wallets {
            let Some(collector) = collector_for(entry) else {
                continue;
            };
            if collector.trim().is_empty() {
                continue;
            }
            summary.evaluated += 1;
            let _ = guard.run_fee_sweep_tick(&entry.id, &collector, sweeper, at);
        }
        summary.attempts = guard
            .fee_sweep_attempts()
            .len()
            .saturating_sub(attempts_before);
        if summary.attempts > 0 {
            Some(guard.clone())
        } else {
            None
        }
    };
    if let Some(snapshot) = snapshot {
        handles.persist_snapshot(snapshot);
    }
    summary
}

/// The platform collector for one wallet, resolved from the
/// node's configured chains: `configured` pairs each chain
/// id this node serves with its central
/// `PLATFORM_COLLECTOR_<chainId>` pin (or `None`). The first
/// configured chain of the wallet's family with a non-empty
/// pin wins. Bitcoin and Solana wallets resolve to `None`:
/// the signed collector channel is an EVM channel.
#[must_use]
pub fn resolve_collector(
    entry: &WalletEntry,
    configured: &[(u64, Option<String>)],
) -> Option<String> {
    let chain_ids: &[u64] = match entry.kind {
        WalletKind::Stablecoin {
            chain: ChainKind::Base,
        } => &[8453, 84532],
        WalletKind::Stablecoin {
            chain: ChainKind::Bsc,
        } => &[56, 97],
        _ => return None,
    };
    chain_ids.iter().find_map(|id| {
        configured
            .iter()
            .find(|(chain_id, _)| chain_id == id)
            .and_then(|(_, pin)| pin.clone())
            .filter(|pin| !pin.trim().is_empty())
    })
}

/// The production [`PlatformFeeSweeper`]: the seam where a
/// chain-backed implementation plugs into the tick.
///
/// Returns `None` today. A production implementation cannot
/// be built honestly yet, for four exact reasons:
///
/// 1. **No transfer calldata encoder in shared core.** The
///    sweep out of a main wallet is an ERC-20 `transferFrom`
///    (or `transfer` from a contract wallet). Shared core at
///    the pinned revision encodes only `sweepMany`; the
///    node's C21 rule (enforced by the `ci_no_hand_rolled_evm`
///    gate) forbids hand-rolled ABI encoding in the node, so
///    the encoder must land in core first.
/// 2. **The allowance spender is designated nowhere.** The
///    registry records the owner's approved cap, but no
///    design record, contract clause or config key names
///    WHO the owner approves as the ERC-20 spender. The
///    node's only broadcaster is the gas-only relayer; a
///    `transferFrom` broadcast by a spender the owner never
///    approved reverts on chain, so wiring one would wire a
///    guaranteed failure.
/// 3. **The tick's combined total is not all in the main
///    wallet.** The factory pays the crypto platform fee
///    directly to its immutable `platformFeeCollector` at
///    sweep time, so crypto accrual records are accounting
///    for fees already collected on chain, while fiat pulls
///    are amounts still owed out of the main wallet.
///    Sweeping the combined accrued total from the main
///    wallet would collect the crypto share twice. The
///    settlement semantics need a design decision first
///    (for example: the tick sweeps fiat-pull records only,
///    and crypto accruals settle against the on-chain
///    `Swept` proof that already confirmed them).
/// 4. **Sync trait, async machinery.** The trait returns a
///    CONFIRMED transaction reference synchronously; every
///    submission and confirmation path in the node is
///    async, and no blocking chain client exists in the
///    tree to bridge them without new surface.
///
/// Until these close, the tick loop logs the block and does
/// not start; accrual, caps evaluation and the hard-cap
/// invoice pause all keep working through the registry,
/// because none of them move funds.
#[must_use]
pub fn production_fee_sweeper() -> Option<Arc<dyn PlatformFeeSweeper + Send + Sync>> {
    None
}

/// The fee auto-sweep tick worker: the node's standard
/// background-loop shape (interval plus the shared shutdown
/// watch), spawned from `main` whenever the wallet registry
/// is compiled in. It returns immediately when the switch
/// is off (the default) and when no production sweeper is
/// available, logging the reason in both cases; with a
/// sweeper it ticks every `interval_secs` until shutdown.
pub async fn run_fee_sweep_loop(
    handles: FeeSweepHandles,
    sweeper: Option<Arc<dyn PlatformFeeSweeper + Send + Sync>>,
    enabled: bool,
    interval_secs: u64,
    configured: Vec<(u64, Option<String>)>,
    mut shutdown: watch::Receiver<bool>,
) {
    if !enabled {
        info!(
            "fee auto-sweep tick not started: FEE_SWEEP_ENABLED is not \"true\" (default off, C46)"
        );
        return;
    }
    let Some(sweeper) = sweeper else {
        warn!(
            "fee auto-sweep tick enabled but no production sweeper is available; \
             tick not starting (accrual and caps evaluation continue through the registry)"
        );
        return;
    };
    let interval_secs = interval_secs.max(1);
    info!(interval_secs, "fee auto-sweep tick started (C46)");
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(interval_secs));
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let summary = tick_fee_sweep(
                    &handles,
                    sweeper.as_ref(),
                    &|entry| resolve_collector(entry, &configured),
                    crate::signed_config::unix_now(),
                );
                if summary.attempts > 0 {
                    info!(
                        evaluated = summary.evaluated,
                        attempts = summary.attempts,
                        "fee auto-sweep tick recorded sweep attempts"
                    );
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    info!("fee auto-sweep tick stopped");
                    break;
                }
            }
        }
    }
}

/// Spawn the tick worker onto the runtime with the
/// production sweeper seam resolved. `main` calls this
/// whenever the wallet registry is compiled in, passing the
/// central config (the switch, the interval and the
/// collector pins are all read from it here) and the chain
/// ids this node serves; the loop itself decides whether
/// there is anything to run.
pub fn spawn_fee_sweep_loop(
    handles: FeeSweepHandles,
    settings: &crate::config::Config,
    chain_ids: Vec<u64>,
    shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    let configured: Vec<(u64, Option<String>)> = chain_ids
        .iter()
        .map(|id| (*id, settings.platform_collector(*id)))
        .collect();
    tokio::spawn(run_fee_sweep_loop(
        handles,
        production_fee_sweeper(),
        settings.fee_sweep_enabled(),
        settings.fee_sweep_interval_secs(),
        configured,
        shutdown,
    ))
}

#[cfg(test)]
mod tests;
