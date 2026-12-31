//! Allowance fee pulls and the per-wallet fee ledger, plus the
//! registry's entry-validation helpers.
//!
//! Fiat fees are NOT paid from a separate fee wallet — there is
//! none. The wallet owner approves a one-time, capped ERC-20
//! allowance on their ONE main stablecoin wallet, and a fiat fee
//! is a pull against that allowance: never more than the
//! remaining allowance. The commission is the same USD 1 + 1% as
//! the crypto sweep path (shared core, unchanged); on the fiat
//! path the stablecoin amount is computed at the STORED FX rate
//! (provider, rate_date, fetched_at recorded by the FX packet),
//! never a live spot rate invented at deduction time, and the
//! rate used is stored on the pull record.
//!
//! A merchant's fiat fee obligation is pulled from the
//! OPERATOR's main wallet (the responsible party), and every
//! pull record names the payer party, the merchant and the
//! invoice where applicable. When the remaining allowance hits
//! zero, `may_create_fiat_invoice` turns false: new fiat
//! invoices pause while in-flight ones complete, until the
//! owner approves a fresh allowance.

use super::{
    Rail, RegistryError, WalletEntry, WalletKind, WalletRegistry, WalletScope, WalletStatus,
};
use serde::{Deserialize, Serialize};

/// An FX rate as stored by the FX packet: who provided it, the
/// rate's date, when it was fetched, and the rate itself as a
/// decimal string (kept verbatim; this module never recomputes
/// or refreshes it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFxRate {
    /// FX provider name.
    pub provider: String,
    /// The rate's date (provider's rate date).
    pub rate_date: String,
    /// Unix seconds when the rate was fetched.
    pub fetched_at: u64,
    /// Rate as a decimal string, exactly as stored.
    pub rate: String,
}

/// Which path a unified fee-ledger record came from. The
/// ledger is ONE ledger with both sources: fiat allowance
/// pulls and crypto sweep-fee accruals, each record naming
/// its source path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FeeSource {
    /// A fiat fee pulled against the main wallet's allowance.
    #[default]
    FiatAllowancePull,
    /// The platform share of a crypto sweep, accrued in the
    /// operator's main wallet (recorded by the fee auto-sweep
    /// packet; see the `fee_sweep` submodule).
    CryptoSweepAccrual,
}

/// Confirmation that a ledger record's accrued fees were
/// collected by a platform fee auto-sweep. A record carries
/// this ONLY when a confirmed sweep covered it — a failed or
/// partial sweep never settles a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeeSettlement {
    /// Confirmed sweep transaction reference.
    pub sweep_tx_ref: String,
    /// Unix seconds the sweep settled the record.
    pub settled_at: u64,
}

/// One fee pull against a main wallet's allowance. This is the
/// fee ledger: every pull, in order, naming the payer party and
/// — where applicable — the merchant and the invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeePullRecord {
    /// Monotonic sequence within the ledger.
    pub seq: u64,
    /// Owning tenant id for this fee pull.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<uuid::Uuid>,
    /// Wallet the fee was pulled from (the responsible party's
    /// main wallet — the operator's for merchant fiat payments).
    pub wallet_id: String,
    /// Party that owed the fee (operator or merchant id).
    pub payer_party: String,
    /// Merchant the payment belonged to, where applicable.
    pub merchant_id: Option<String>,
    /// Invoice the fee belongs to, where applicable.
    pub invoice_id: Option<String>,
    /// Pulled amount in the wallet currency's minor units.
    pub amount_minor: u64,
    /// Stored FX rate used for a fiat-path pull; `None` for a
    /// pull already denominated in the wallet currency.
    pub fx: Option<StoredFxRate>,
    /// Source path of this record in the unified fee ledger.
    #[serde(default)]
    pub source: FeeSource,
    /// Set when a confirmed platform fee auto-sweep collected
    /// this record's amount; `None` while it is still accrued
    /// and uncollected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement: Option<FeeSettlement>,
    /// Unix seconds of the pull.
    pub at: u64,
}

impl WalletRegistry {
    /// The full fee-pull ledger, in order.
    #[must_use]
    pub fn fee_pulls(&self) -> &[FeePullRecord] {
        &self.fee_pulls
    }

    /// Fee-pull records visible to `scope`, in order.
    #[must_use]
    pub fn fee_pulls_scoped(&self, scope: &WalletScope) -> Vec<&FeePullRecord> {
        match scope {
            WalletScope::Operator { tenant_id: None } => self.fee_pulls.iter().collect(),
            WalletScope::Operator { tenant_id: Some(t) } => self
                .fee_pulls
                .iter()
                .filter(|p| p.tenant_id == Some(*t))
                .collect(),
            WalletScope::Merchant {
                merchant_id,
                tenant_id,
            } => self
                .fee_pulls
                .iter()
                .filter(|p| {
                    p.merchant_id.as_deref() == Some(merchant_id.as_str())
                        && (tenant_id.is_none()
                            || p.tenant_id.is_none()
                            || p.tenant_id == *tenant_id)
                })
                .collect(),
        }
    }

    /// Record the owner's allowance approval on a main wallet:
    /// a new approval sets both the cap and the remaining amount
    /// (a top-up is a fresh approval, never a silent refill).
    /// Audited with the acting party.
    pub fn approve_allowance(
        &mut self,
        actor: &str,
        wallet_id: &str,
        cap_minor: u64,
        at: u64,
    ) -> Result<(), RegistryError> {
        let entry = self
            .entries
            .get_mut(wallet_id)
            .ok_or_else(|| RegistryError::NotFound(wallet_id.to_string()))?;
        if !matches!(entry.kind, WalletKind::Stablecoin { .. }) {
            return Err(RegistryError::Invalid(
                "allowances exist only on the main stablecoin wallet".into(),
            ));
        }
        if cap_minor == 0 {
            return Err(RegistryError::Invalid(
                "allowance cap must be positive".into(),
            ));
        }
        entry.allowance_cap_minor = Some(cap_minor);
        entry.allowance_remaining_minor = Some(cap_minor);
        self.record(
            actor,
            "wallet.allowance_approve",
            wallet_id,
            at,
            format!("allowance cap {cap_minor}"),
        );
        Ok(())
    }

    /// Whether new fiat invoices may be created against this
    /// wallet: the wallet must be active with allowance
    /// remaining. Exhaustion pauses NEW fiat invoices only;
    /// in-flight invoices are unaffected by this check.
    #[must_use]
    pub fn may_create_fiat_invoice(&self, wallet_id: &str) -> bool {
        match self.entries.get(wallet_id) {
            Some(entry) => {
                entry.status == WalletStatus::Active
                    && entry.allowance_remaining_minor.is_some_and(|r| r > 0)
                    // The fee auto-sweep hard cap pauses NEW fiat
                    // invoices exactly like crypto ones.
                    && self.may_create_new_invoice(wallet_id)
            }
            None => false,
        }
    }

    /// Pull a fiat fee from a main wallet's allowance. Refuses
    /// any pull above the remaining allowance, so a pull can
    /// never exceed the owner's approved cap. On success the
    /// pull is appended to the fee ledger and audited.
    #[allow(clippy::too_many_arguments)]
    pub fn pull_fee(
        &mut self,
        actor: &str,
        wallet_id: &str,
        amount_minor: u64,
        payer_party: &str,
        merchant_id: Option<String>,
        invoice_id: Option<String>,
        fx: Option<StoredFxRate>,
        at: u64,
    ) -> Result<FeePullRecord, RegistryError> {
        self.pull_fee_in_tenant(
            None,
            actor,
            wallet_id,
            amount_minor,
            payer_party,
            merchant_id,
            invoice_id,
            fx,
            at,
        )
    }

    /// Pull a fiat fee from a main wallet's allowance, recording `tenant_id`
    /// (falling back to the wallet entry's tenant when `None`).
    #[allow(clippy::too_many_arguments)]
    pub fn pull_fee_in_tenant(
        &mut self,
        tenant_id: Option<uuid::Uuid>,
        actor: &str,
        wallet_id: &str,
        amount_minor: u64,
        payer_party: &str,
        merchant_id: Option<String>,
        invoice_id: Option<String>,
        fx: Option<StoredFxRate>,
        at: u64,
    ) -> Result<FeePullRecord, RegistryError> {
        if amount_minor == 0 {
            return Err(RegistryError::Invalid(
                "fee pull amount must be positive".into(),
            ));
        }
        if fx.is_none() && merchant_id.is_some() {
            // A merchant fiat pull is always an FX-denominated
            // fiat fee: the stored rate used must be recorded.
            return Err(RegistryError::Invalid(
                "a fiat fee pull must record the stored FX rate used".into(),
            ));
        }
        let entry = self
            .entries
            .get_mut(wallet_id)
            .ok_or_else(|| RegistryError::NotFound(wallet_id.to_string()))?;
        let remaining = entry
            .allowance_remaining_minor
            .ok_or(RegistryError::NoAllowance(wallet_id.to_string()))?;
        if amount_minor > remaining {
            return Err(RegistryError::AllowanceExhausted {
                remaining_minor: remaining,
                amount_minor,
            });
        }
        entry.allowance_remaining_minor = Some(remaining - amount_minor);
        let resolved_tenant = tenant_id.or_else(|| entry.scope.tenant_id());
        let record = FeePullRecord {
            seq: self.fee_pulls.len() as u64 + 1,
            tenant_id: resolved_tenant,
            wallet_id: wallet_id.to_string(),
            payer_party: payer_party.to_string(),
            merchant_id,
            invoice_id,
            amount_minor,
            fx,
            source: FeeSource::FiatAllowancePull,
            settlement: None,
            at,
        };
        self.fee_pulls.push(record.clone());
        self.record(
            actor,
            "wallet.fee_pull",
            wallet_id,
            at,
            format!(
                "fee pull {amount_minor}, remaining {}",
                remaining - amount_minor
            ),
        );
        Ok(record)
    }
}

pub(super) fn is_secret_like(identifier: &str) -> bool {
    let trimmed = identifier.trim();
    // A bare 64-character hex string is a private-key shape, not
    // a public identifier on any supported rail or chain.
    trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_identifier(kind: WalletKind, identifier: &str) -> Result<(), RegistryError> {
    let id = identifier.trim();
    if id.is_empty() || id.len() > 128 || id.chars().any(char::is_whitespace) {
        return Err(RegistryError::Invalid(
            "identifier must be 1-128 characters without whitespace".into(),
        ));
    }
    if is_secret_like(id) {
        return Err(RegistryError::SecretLikeIdentifier);
    }
    match kind {
        WalletKind::Fiat { rail } => match rail {
            Rail::Upi => {
                if !id.contains('@') {
                    return Err(RegistryError::Invalid(
                        "UPI identifier must be a VPA containing '@'".into(),
                    ));
                }
            }
            Rail::Iban => {
                let compact_ok = id.len() >= 15
                    && id.len() <= 34
                    && id.bytes().all(|b| b.is_ascii_alphanumeric())
                    && id.as_bytes()[0].is_ascii_alphabetic()
                    && id.as_bytes()[1].is_ascii_alphabetic();
                if !compact_ok {
                    return Err(RegistryError::Invalid(
                        "IBAN must be 15-34 alphanumeric characters starting with a country code"
                            .into(),
                    ));
                }
            }
            _ => {}
        },
        WalletKind::Stablecoin { chain, .. } => {
            if chain.is_evm() {
                let hex = id.strip_prefix("0x").unwrap_or_default();
                if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(RegistryError::Invalid(
                        "EVM wallet identifier must be a 0x address".into(),
                    ));
                }
            } else if id.len() < 26 {
                return Err(RegistryError::Invalid(
                    "chain wallet identifier is too short".into(),
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_entry(entry: &WalletEntry) -> Result<(), RegistryError> {
    if entry.id.is_empty() || entry.id.len() > 64 {
        return Err(RegistryError::Invalid(
            "wallet id must be 1-64 characters".into(),
        ));
    }
    // Scope rule: a merchant scope must name its merchant. Every
    // party may hold fiat rail identities and one main stablecoin
    // wallet per chain at its own scope; uniqueness is enforced
    // at registration, where the other entries are visible.
    if let WalletScope::Merchant { merchant_id, .. } = &entry.scope {
        if merchant_id.trim().is_empty() || merchant_id.len() > 64 {
            return Err(RegistryError::Invalid(
                "merchant scope requires a merchant id of 1-64 characters".into(),
            ));
        }
    }
    if entry.currency.is_empty() || entry.currency.len() > 8 {
        return Err(RegistryError::Invalid(
            "currency must be 1-8 characters".into(),
        ));
    }
    validate_identifier(entry.kind, &entry.identifier)
}

pub(super) fn transition_allowed(from: WalletStatus, to: WalletStatus) -> bool {
    matches!(
        (from, to),
        (WalletStatus::Unverified, WalletStatus::Verified)
            | (WalletStatus::Verified, WalletStatus::Active)
            | (WalletStatus::Active, WalletStatus::Paused)
            | (WalletStatus::Paused, WalletStatus::Active)
    )
}
