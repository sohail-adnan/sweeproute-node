//! Off-ramp wire types for the merchant one-click conversion
//! (design: `sweeproute-offramp-20261230/DESIGN.md`): a
//! merchant's stablecoin goes from his contract wallet to his
//! OWN exchange account, is sold for fiat there, and the fiat
//! is withdrawn to his registered bank account.
//!
//! These types extend the PR 297 boundary; they do not change
//! the operator fiat-to-stablecoin leg. Amounts cross the
//! boundary as [`Decimal`] in major units, rendered as strings
//! on the wire, exactly like the existing `filledAmount`.
//! Statuses are honest: an unrecognised venue status maps to
//! an `Unknown` variant, never to a guessed success.

use std::str::FromStr;

use rust_decimal::Decimal;

/// How a sell order must execute, snapshotted onto a job at
/// creation from the merchant's saved connection rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SellRule {
    /// Sell at the market price when the deposit credits.
    Market,
    /// Sell only at or above this fiat-per-token floor rate.
    Limit {
        /// Lowest acceptable fiat-per-token rate.
        floor_rate: Decimal,
    },
}

/// A request to sell `amount` of a stablecoin asset for fiat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellRequest {
    /// Stablecoin asset sold (e.g. `USDT`).
    pub asset: String,
    /// Fiat currency bought (ISO 4217, e.g. `AED`).
    pub fiat_currency: String,
    /// Exact asset amount to sell.
    pub amount: Decimal,
    /// Market or limit-with-floor execution.
    pub rule: SellRule,
}

/// A venue quote for a sell, when the venue offers one. A
/// venue without quotes returns `None` from the trait call;
/// the node never invents a rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellQuote {
    /// Fiat per one token, as quoted.
    pub rate: Decimal,
    /// Expected fiat proceeds before venue fees.
    pub expected_fiat: Decimal,
    /// The venue's own fee estimate, when it gives one.
    pub fee_estimate: Option<Decimal>,
}

/// A deposit address inside the merchant's own exchange
/// account, for one asset on one network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositAddress {
    /// The address the contract-wallet transfer must pay.
    pub address: String,
    /// Network name as the venue names it (e.g. `bsc`).
    pub network: String,
    /// Memo / destination tag, where the venue requires one.
    pub memo: Option<String>,
}

/// Credit state of one exchange deposit, as the venue reports
/// it. `Unknown` is a real state, never a guessed credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepositStatus {
    /// Seen by the venue, not yet credited.
    Pending,
    /// Credited to the account balance.
    Credited,
    /// Refused by the venue.
    Rejected,
    /// Status text this adapter does not know.
    Unknown,
}

impl DepositStatus {
    pub(crate) fn from_wire(raw: &str) -> Self {
        match raw {
            "pending" | "confirming" | "processing" => Self::Pending,
            "credited" | "completed" | "done" => Self::Credited,
            "rejected" | "failed" | "returned" => Self::Rejected,
            _ => Self::Unknown,
        }
    }
}

/// One exchange deposit, matched by its chain transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExchangeDeposit {
    /// Venue deposit id.
    pub deposit_id: String,
    /// Current credit state.
    pub status: DepositStatus,
    /// Credited token amount, when the venue reports a final one.
    pub credited_amount: Option<Decimal>,
}

/// A request to withdraw fiat to the merchant's registered
/// bank account. The bank destination is named ONLY by the
/// venue-side bank id stored on the merchant's connection;
/// there is no free-form destination field anywhere in this
/// flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiatWithdrawalRequest {
    /// Fiat currency withdrawn (ISO 4217).
    pub fiat_currency: String,
    /// Exact fiat amount to withdraw.
    pub amount: Decimal,
    /// The venue-side id of the registered bank account.
    pub bank_account_id: String,
}

/// Lifecycle of one fiat withdrawal, as the venue reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WithdrawalStatus {
    /// Accepted by the venue, not yet sent.
    Requested,
    /// The venue reports the fiat sent / paid out.
    Completed,
    /// Refused by the venue.
    Rejected,
    /// Status text this adapter does not know.
    Unknown,
}

impl WithdrawalStatus {
    pub(crate) fn from_wire(raw: &str) -> Self {
        match raw {
            "requested" | "pending" | "processing" => Self::Requested,
            "sent" | "completed" | "paid" | "done" => Self::Completed,
            "rejected" | "failed" | "cancelled" | "canceled" => Self::Rejected,
            _ => Self::Unknown,
        }
    }
}

/// One fiat withdrawal as recorded by the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiatWithdrawal {
    /// Venue withdrawal id.
    pub withdrawal_id: String,
    /// Current status.
    pub status: WithdrawalStatus,
    /// Fiat amount the venue acted on.
    pub amount: Decimal,
    /// The venue's withdrawal fee, when it reports one.
    pub fee: Option<Decimal>,
}

/// Parse an optional decimal field out of a venue payload.
pub(crate) fn decimal_field(value: &serde_json::Value, key: &str) -> Option<Decimal> {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .and_then(|text| Decimal::from_str(text).ok())
}
