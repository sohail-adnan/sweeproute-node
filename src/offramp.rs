//! Merchant one-click off-ramp (feature `offramp`, off by
//! default): the conversion job state machine.
//!
//! Design: `sweeproute-offramp-20261230/DESIGN.md`. One click
//! creates ONE job; the job then moves through fixed stages,
//! each stage leaving only on its proof:
//!
//! awaiting_transfer → transfer_submitted → credited →
//! sell_placed → sold → withdrawal_requested → completed
//!
//! Rules the machine enforces by construction:
//! - The driver advances at most one stage per pass, persists
//!   the transition, and writes the audit row before returning.
//! - A stage never advances on a claim: the transfer stage
//!   needs BOTH the on-chain receipt (through
//!   [`TransferVerifier`]) AND the exchange's own credit
//!   report; the sell stage needs the venue's fill amounts;
//!   completion needs the venue's withdrawal completion.
//! - A failure halts the job IN the stage where it happened,
//!   with the reason recorded. A halted job never retries
//!   silently and never reports a later stage.
//! - An unrecognised venue status is a wait, never a success.
//! - No SweepRoute fee exists anywhere in this module: the
//!   job moves the merchant's own settled balance, and the
//!   only fees recorded are the exchange's own, itemised
//!   from its responses.
//!
//! This file touches no clock, database, network or chain
//! directly: time is passed in, persistence is the
//! [`OfframpStore`] trait, the venue is the PR 297
//! [`ExchangeClient`] trait, and chain proof is the
//! [`TransferVerifier`] trait. Adapters live elsewhere and
//! are declared there.

use rust_decimal::Decimal;
use uuid::Uuid;

use crate::exchange_conversion::{ExchangeError, SellRule};

/// Job stages, in order. The wire names are the persisted
/// form and the dashboard's vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStage {
    /// Created; transfer built; waiting for the merchant's
    /// signature and the transaction hash.
    AwaitingTransfer,
    /// Hash recorded; waiting for chain receipt AND venue credit.
    TransferSubmitted,
    /// The venue credited the token amount.
    Credited,
    /// A sell order exists at the venue.
    SellPlaced,
    /// The sell filled; fiat amounts recorded from the fill.
    Sold,
    /// Fiat withdrawal requested to the registered bank account.
    WithdrawalRequested,
    /// The venue reports the fiat sent. Terminal.
    Completed,
}

impl JobStage {
    /// Stable wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AwaitingTransfer => "awaiting_transfer",
            Self::TransferSubmitted => "transfer_submitted",
            Self::Credited => "credited",
            Self::SellPlaced => "sell_placed",
            Self::Sold => "sold",
            Self::WithdrawalRequested => "withdrawal_requested",
            Self::Completed => "completed",
        }
    }

    /// Parse a persisted wire name.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "awaiting_transfer" => Some(Self::AwaitingTransfer),
            "transfer_submitted" => Some(Self::TransferSubmitted),
            "credited" => Some(Self::Credited),
            "sell_placed" => Some(Self::SellPlaced),
            "sold" => Some(Self::Sold),
            "withdrawal_requested" => Some(Self::WithdrawalRequested),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }
}

/// One conversion job. Amounts in token minor units are
/// integers; fiat amounts are minor units (hundredths) once
/// the venue reports them; rates and venue-side amounts in
/// flight are [`Decimal`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfframpJob {
    /// Job id.
    pub id: Uuid,
    /// Owning tenant.
    pub tenant_id: Uuid,
    /// The merchant project that owns the balance.
    pub project_id: Uuid,
    /// The connection the job runs against.
    pub connection_id: Uuid,
    /// Wallet-registry entry id of the merchant's wallet.
    pub wallet_entry_id: String,
    /// The contract wallet address the transfer leaves from.
    pub wallet_address: String,
    /// EVM chain id of the wallet.
    pub chain_id: u64,
    /// Stablecoin asset (`USDT` / `USDC`).
    pub asset: String,
    /// Venue network name for the deposit (e.g. `bsc`).
    pub network: String,
    /// Token decimals for the asset on this chain.
    pub decimals: u32,
    /// Exact token amount, in minor units, fixed at the click.
    pub amount_minor: i64,
    /// Fiat currency the sale targets.
    pub fiat_currency: String,
    /// Sell rule snapshotted from the connection at the click.
    pub sell_rule: SellRule,
    /// Venue-side bank id snapshotted at the click; the only
    /// destination a withdrawal on this job can name.
    pub exchange_bank_id: String,
    /// Deposit address fetched from the venue at the click.
    pub deposit_address: String,
    /// Deposit memo, where the venue requires one.
    pub deposit_memo: Option<String>,
    /// Estimate rate (fiat per token), when a quote existed.
    pub estimate_rate: Option<Decimal>,
    /// Estimated fiat proceeds in minor units, when quoted.
    pub estimate_fiat_minor: Option<i64>,
    /// The venue's fee estimate in fiat minor units, when given.
    pub estimate_fee_minor: Option<i64>,
    /// Chain transaction hash of the merchant's transfer.
    pub transfer_tx_hash: Option<String>,
    /// Venue deposit id.
    pub exchange_deposit_id: Option<String>,
    /// Token amount the venue actually credited, minor units.
    pub credited_amount_minor: Option<i64>,
    /// Venue sell order id.
    pub sell_order_id: Option<String>,
    /// Gross fiat from the fill, minor units.
    pub gross_fiat_minor: Option<i64>,
    /// The venue's trading fee, minor units, itemised.
    pub trading_fee_fiat_minor: Option<i64>,
    /// Net fiat after the trading fee, minor units.
    pub net_fiat_minor: Option<i64>,
    /// Venue fiat withdrawal id.
    pub withdrawal_id: Option<String>,
    /// The venue's withdrawal fee, minor units, itemised.
    pub withdrawal_fee_fiat_minor: Option<i64>,
    /// Final fiat: net after trading and withdrawal fees.
    pub final_fiat_minor: Option<i64>,
    /// Current stage.
    pub stage: JobStage,
    /// Stage the job halted in, when halted.
    pub failed_stage: Option<JobStage>,
    /// The recorded halt reason, verbatim.
    pub failure_reason: Option<String>,
    /// Creation time, unix seconds.
    pub created_at: i64,
    /// Last transition time, unix seconds.
    pub updated_at: i64,
}

impl OfframpJob {
    /// Terminal means completed or halted: nothing further
    /// will ever happen on this job.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        self.stage == JobStage::Completed || self.failed_stage.is_some()
    }

    /// The token amount a sell must use: what the venue
    /// credited, which is the only amount known to be there.
    #[must_use]
    pub fn sellable_minor(&self) -> Option<i64> {
        self.credited_amount_minor
    }

    fn token_amount(&self, minor: i64) -> Decimal {
        Decimal::new(minor, self.decimals)
    }
}

/// Why an off-ramp operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfframpError {
    /// Persistence failed.
    Store(String),
    /// The venue call failed.
    Exchange(ExchangeError),
    /// The request itself is invalid.
    Invalid(String),
    /// No such job.
    NotFound,
}

impl std::fmt::Display for OfframpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(why) => write!(f, "off-ramp store failed: {why}"),
            Self::Exchange(error) => write!(f, "off-ramp venue failed: {error}"),
            Self::Invalid(why) => write!(f, "invalid off-ramp request: {why}"),
            Self::NotFound => write!(f, "off-ramp job not found"),
        }
    }
}

impl std::error::Error for OfframpError {}

impl From<ExchangeError> for OfframpError {
    fn from(error: ExchangeError) -> Self {
        Self::Exchange(error)
    }
}

/// Persistence for jobs and audit rows. The database adapter
/// lives in `crate::db::offramp`; tests use an in-memory one.
pub trait OfframpStore: Send + Sync {
    /// Insert a new job.
    ///
    /// # Errors
    /// Returns [`OfframpError::Store`] on persistence failure.
    async fn create_job(&self, job: &OfframpJob) -> Result<(), OfframpError>;
    /// Load one job by id.
    ///
    /// # Errors
    /// Returns [`OfframpError::Store`] on persistence failure.
    async fn job(&self, id: Uuid) -> Result<Option<OfframpJob>, OfframpError>;
    /// Persist the job's current state.
    ///
    /// # Errors
    /// Returns [`OfframpError::Store`] on persistence failure.
    async fn save_job(&self, job: &OfframpJob) -> Result<(), OfframpError>;
    /// Append one audit row for the job's tenant.
    ///
    /// # Errors
    /// Returns [`OfframpError::Store`] on persistence failure.
    async fn audit(
        &self,
        tenant_id: Uuid,
        action: &str,
        details: serde_json::Value,
    ) -> Result<(), OfframpError>;
}

/// Chain proof for the transfer stage: the node's single RPC
/// client implements this in the wiring layer.
pub trait TransferVerifier: Send + Sync {
    /// Whether the transfer transaction is confirmed on chain
    /// (receipt success at the chain's confirmation depth).
    ///
    /// # Errors
    /// Returns [`OfframpError`] when the chain cannot be read.
    async fn transfer_confirmed(&self, chain_id: u64, tx_hash: &str) -> Result<bool, OfframpError>;
}

/// The connection facts a job snapshots at the click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionSnapshot {
    /// Connection id.
    pub id: Uuid,
    /// Fiat currency the sale targets.
    pub fiat_currency: String,
    /// Saved sell rule.
    pub sell_rule: SellRule,
    /// Venue-side id of the registered bank account.
    pub exchange_bank_id: String,
}

/// Everything the click supplies, after the API layer has
/// authenticated the merchant and resolved his wallet and
/// connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateJob {
    /// Job id, minted by the caller.
    pub id: Uuid,
    /// Owning tenant.
    pub tenant_id: Uuid,
    /// Merchant project.
    pub project_id: Uuid,
    /// Connection snapshot.
    pub connection: ConnectionSnapshot,
    /// Wallet-registry entry id of the source wallet.
    pub wallet_entry_id: String,
    /// Contract wallet address.
    pub wallet_address: String,
    /// EVM chain id.
    pub chain_id: u64,
    /// Stablecoin asset.
    pub asset: String,
    /// Venue network name.
    pub network: String,
    /// Token decimals.
    pub decimals: u32,
    /// Exact amount in minor units.
    pub amount_minor: i64,
    /// Acting merchant identity, for the audit row.
    pub actor: String,
}

/// The pre-built contract-wallet transfer the dashboard asks
/// the merchant's owner wallet to sign after the click. This
/// node never holds keys; the call is data, the signature is
/// the merchant's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferCall {
    /// The contract wallet that must call `transferToken`.
    pub wallet_address: String,
    /// The token contract.
    pub asset: String,
    /// The venue deposit address.
    pub to: String,
    /// Exact amount in minor units.
    pub amount_minor: i64,
}

/// What one `advance` pass did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvanceOutcome {
    /// The job moved to the returned stage.
    Advanced(JobStage),
    /// No proof yet; the job stays where it is.
    NoChange,
    /// The job halted in the returned stage.
    Halted(JobStage),
}

pub mod chain;
mod driver;

pub use driver::OfframpDriver;

#[cfg(test)]
mod tests;
