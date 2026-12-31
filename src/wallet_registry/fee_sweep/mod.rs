//! Platform fee auto-sweep with an exposure cap (follow-on to
//! the wallet registry, item H).
//!
//! Accrued platform fees inside an operator's system must not
//! sit uncollected. The unified fee ledger (the registry's
//! fee-pull ledger in the `allowance` submodule) records BOTH
//! sources of platform-share accrual against the operator's
//! main wallet: fiat allowance pulls and crypto sweep-fee
//! accruals. Every record names its source path
//! ([`super::allowance::FeeSource`]), so one ledger, one total.
//!
//! Timer and threshold — read this before changing the cadence:
//! a timer evaluates accrual against the caps every minute.
//! The CHECK is near-continuous; the on-chain sweep is NOT.
//! An on-chain sweep runs only when accrued uncollected fees
//! reach the signed threshold cap, because sweeping per second
//! (or per invoice) would burn gas moving dust. The timer is
//! the backstop that notices the threshold was crossed and
//! retries a failed sweep; it never sweeps below threshold.
//!
//! State machine (per main wallet, driven by signed caps):
//! - `Disabled`: no signed caps applied. No auto-sweep, no
//!   pause. This is the default state when no policy carrying
//!   caps has arrived — the feature is off, stated plainly.
//! - `Collecting`: accrual below the threshold. New invoices
//!   (crypto and fiat alike) are allowed.
//! - `SweepDue`: accrual at or above the threshold but below
//!   the hard cap. The timer triggers a sweep; new invoices
//!   are still allowed while it is in flight.
//! - `PausedHardCap`: accrual at or above the hard cap, which
//!   includes the case where a sweep has failed and accrual
//!   kept growing. NEW invoices pause (crypto and fiat alike);
//!   in-flight payments complete. The gate reopens only when a
//!   sweep lands and accrued-uncollected drops below the hard
//!   cap.
//!
//! Sweep mechanics reuse the existing sweeper path: this
//! module is a trigger + accounting layer only. The wiring
//! layer hands in a [`PlatformFeeSweeper`] backed by the
//! existing sweep engine and the platform collector address
//! from signed config / shared core (the same collector the
//! existing sweep split uses — there is no new collector
//! concept here). A record is marked settled ONLY with a
//! confirmed sweep transaction reference returned by that
//! path. A failed attempt is appended to the sweep-attempt
//! ledger and the audit log — never silently dropped, never
//! fake-succeeded — and the next timer evaluation retries it.
//! Settlement is all-or-nothing over the records accrued at
//! attempt time: records that accrue while a sweep is in
//! flight stay unsettled and count toward the next cycle, so
//! a partial confirmation can never settle a record the
//! confirmed sweep did not cover.

use super::allowance::{FeeSettlement, FeeSource};
use super::{RegistryError, WalletRegistry, WalletStatus};

/// What the timer should do for one wallet right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeeSweepEvaluation {
    /// No signed caps: the feature is disabled for this wallet.
    Disabled,
    /// Accrual below the threshold; nothing to do.
    Collecting {
        /// Accrued uncollected platform fees, minor units.
        accrued_uncollected_minor: u64,
    },
    /// Threshold reached: run a sweep for the accrued amount.
    SweepDue {
        /// Accrued uncollected platform fees, minor units.
        accrued_uncollected_minor: u64,
    },
    /// Hard cap reached: new invoices are paused; a sweep is
    /// due and is retried by the timer until it lands.
    PausedHardCap {
        /// Accrued uncollected platform fees, minor units.
        accrued_uncollected_minor: u64,
    },
}

/// Outcome of one sweep attempt, as recorded in the attempt
/// ledger. Failure carries the sweeper's reason verbatim.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum FeeSweepOutcome {
    /// The sweep confirmed; records were settled with this
    /// transaction reference.
    Succeeded {
        /// Confirmed sweep transaction reference.
        sweep_tx_ref: String,
    },
    /// The sweep failed; nothing was settled.
    Failed {
        /// Failure reason reported by the existing sweeper.
        reason: String,
    },
}

/// One recorded sweep attempt. Attempts are append-only: a
/// failure stays on record next to the later success that
/// resolved it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeeSweepAttempt {
    /// Monotonic sequence within the attempt ledger.
    pub seq: u64,
    /// Owning tenant id of the wallet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<uuid::Uuid>,
    /// Main wallet the accrued fees were swept from.
    pub wallet_id: String,
    /// Platform collector the sweep was addressed to (from
    /// signed config / shared core, as the existing sweep
    /// split resolves it).
    pub collector: String,
    /// Amount the attempt tried to sweep, minor units.
    pub amount_minor: u64,
    /// How the attempt ended.
    pub outcome: FeeSweepOutcome,
    /// Unix seconds of the attempt.
    pub at: u64,
}

/// The existing sweeper path, as seen by this trigger layer.
/// Implemented by the wiring layer over the existing sweep
/// engine; this module builds no second sweep engine.
pub trait PlatformFeeSweeper {
    /// Sweep `amount_minor` of accrued platform fees from the
    /// main wallet to `collector`. Returns the CONFIRMED sweep
    /// transaction reference on success; an error means no
    /// confirmed sweep happened and nothing may be settled.
    fn sweep_platform_fees(
        &self,
        wallet_id: &str,
        collector: &str,
        amount_minor: u64,
    ) -> Result<String, String>;
}

impl WalletRegistry {
    /// Record a crypto sweep-fee accrual in the unified fee
    /// ledger: the platform share of a crypto sweep, accrued
    /// in the operator's main wallet. This is accounting only —
    /// no allowance is touched (the funds are already in the
    /// main wallet from the sweep split) and nothing moves on
    /// chain until the auto-sweep threshold is reached.
    pub fn accrue_crypto_fee(
        &mut self,
        actor: &str,
        wallet_id: &str,
        amount_minor: u64,
        merchant_id: Option<String>,
        invoice_id: Option<String>,
        at: u64,
    ) -> Result<super::FeePullRecord, RegistryError> {
        if amount_minor == 0 {
            return Err(RegistryError::Invalid(
                "fee accrual amount must be positive".into(),
            ));
        }
        let Some(entry) = self.entries.get(wallet_id) else {
            return Err(RegistryError::NotFound(wallet_id.to_string()));
        };
        let record = super::FeePullRecord {
            seq: self.fee_pulls.len() as u64 + 1,
            tenant_id: entry.scope.tenant_id(),
            wallet_id: wallet_id.to_string(),
            payer_party: "platform".to_string(),
            merchant_id,
            invoice_id,
            amount_minor,
            fx: None,
            source: FeeSource::CryptoSweepAccrual,
            settlement: None,
            at,
        };
        self.fee_pulls.push(record.clone());
        self.record(
            actor,
            "wallet.fee_accrue",
            wallet_id,
            at,
            format!("crypto platform fee accrual {amount_minor}"),
        );
        Ok(record)
    }

    /// Accrued platform fees not yet collected for one wallet:
    /// every unsettled ledger record (both sources), in minor
    /// units. This is the number the caps are evaluated
    /// against.
    #[must_use]
    pub fn accrued_uncollected_minor(&self, wallet_id: &str) -> u64 {
        self.fee_pulls
            .iter()
            .filter(|r| r.wallet_id == wallet_id && r.settlement.is_none())
            .map(|r| r.amount_minor)
            .sum()
    }

    /// All recorded sweep attempts, in order.
    #[must_use]
    pub fn fee_sweep_attempts(&self) -> &[FeeSweepAttempt] {
        &self.fee_sweep_attempts
    }

    /// Evaluate one wallet against its signed caps. Called by
    /// the one-minute timer (and by the invoice gate). Pure
    /// read: it never sweeps and never mutates.
    #[must_use]
    pub fn evaluate_fee_sweep(&self, wallet_id: &str) -> FeeSweepEvaluation {
        let Some(entry) = self.entries.get(wallet_id) else {
            return FeeSweepEvaluation::Disabled;
        };
        let (Some(threshold), Some(hard_cap)) = (
            entry.fee_sweep_threshold_minor,
            entry.fee_sweep_hard_cap_minor,
        ) else {
            return FeeSweepEvaluation::Disabled;
        };
        let accrued = self.accrued_uncollected_minor(wallet_id);
        if accrued >= hard_cap {
            FeeSweepEvaluation::PausedHardCap {
                accrued_uncollected_minor: accrued,
            }
        } else if accrued >= threshold {
            FeeSweepEvaluation::SweepDue {
                accrued_uncollected_minor: accrued,
            }
        } else {
            FeeSweepEvaluation::Collecting {
                accrued_uncollected_minor: accrued,
            }
        }
    }

    /// Whether NEW invoices (crypto and fiat alike) may be
    /// created against this wallet. Only the hard-cap state
    /// pauses creation; in-flight payments are never blocked
    /// by this gate. With no signed caps the feature is
    /// disabled and this gate never pauses.
    #[must_use]
    pub fn may_create_new_invoice(&self, wallet_id: &str) -> bool {
        let entry_active = self
            .entries
            .get(wallet_id)
            .is_some_and(|e| e.status == WalletStatus::Active);
        entry_active
            && !matches!(
                self.evaluate_fee_sweep(wallet_id),
                FeeSweepEvaluation::PausedHardCap { .. }
            )
    }

    /// One timer tick for one wallet: evaluate, and when a
    /// sweep is due, run it through the existing sweeper path
    /// to `collector` (resolved by the caller from signed
    /// config / shared core, exactly as the existing sweep
    /// split resolves it). Returns the evaluation seen before
    /// the attempt. A failed sweep is recorded in the attempt
    /// ledger and the audit log and settles nothing; the next
    /// tick retries it.
    pub fn run_fee_sweep_tick(
        &mut self,
        wallet_id: &str,
        collector: &str,
        sweeper: &dyn PlatformFeeSweeper,
        at: u64,
    ) -> Result<FeeSweepEvaluation, RegistryError> {
        if collector.trim().is_empty() {
            return Err(RegistryError::Invalid(
                "platform collector must come from signed config".into(),
            ));
        }
        if !self.entries.contains_key(wallet_id) {
            return Err(RegistryError::NotFound(wallet_id.to_string()));
        }
        let evaluation = self.evaluate_fee_sweep(wallet_id);
        let amount = match &evaluation {
            FeeSweepEvaluation::SweepDue {
                accrued_uncollected_minor,
            }
            | FeeSweepEvaluation::PausedHardCap {
                accrued_uncollected_minor,
            } => *accrued_uncollected_minor,
            _ => return Ok(evaluation),
        };
        // Snapshot the records this attempt covers. Only these
        // may be settled, and only by a confirmed sweep.
        let covered: Vec<u64> = self
            .fee_pulls
            .iter()
            .filter(|r| r.wallet_id == wallet_id && r.settlement.is_none())
            .map(|r| r.seq)
            .collect();
        let outcome = match sweeper.sweep_platform_fees(wallet_id, collector, amount) {
            Ok(tx_ref) if !tx_ref.trim().is_empty() => {
                let settlement = FeeSettlement {
                    sweep_tx_ref: tx_ref.clone(),
                    settled_at: at,
                };
                for record in self.fee_pulls.iter_mut() {
                    if covered.contains(&record.seq) {
                        record.settlement = Some(settlement.clone());
                    }
                }
                FeeSweepOutcome::Succeeded {
                    sweep_tx_ref: tx_ref,
                }
            }
            Ok(_) => FeeSweepOutcome::Failed {
                reason: "sweeper returned no transaction reference".to_string(),
            },
            Err(reason) => FeeSweepOutcome::Failed { reason },
        };
        let succeeded = matches!(outcome, FeeSweepOutcome::Succeeded { .. });
        let tenant_id = self
            .entries
            .get(wallet_id)
            .and_then(|e| e.scope.tenant_id());
        self.fee_sweep_attempts.push(FeeSweepAttempt {
            seq: self.fee_sweep_attempts.len() as u64 + 1,
            tenant_id,
            wallet_id: wallet_id.to_string(),
            collector: collector.to_string(),
            amount_minor: amount,
            outcome,
            at,
        });
        self.record(
            "fee-sweep-timer",
            if succeeded {
                "wallet.fee_sweep"
            } else {
                "wallet.fee_sweep_failed"
            },
            wallet_id,
            at,
            format!("auto-sweep attempt for {amount} to {collector}"),
        );
        Ok(evaluation)
    }
}

#[cfg(test)]
mod tests;
