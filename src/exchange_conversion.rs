//! Exchange conversion adapter (feature `fiat`, off by
//! default): an `ExchangeClient` trait plus ONE reqwest-based
//! adapter, for the operator's fiat → stablecoin conversion
//! leg (design: native-rails report section 9, Shape 1/3 —
//! batched conversion at the operator's own licensed exchange
//! account, in his own name).
//!
//! Environment honesty, enforced by types:
//! - There is NO live/mainnet environment in this module.
//!   [`ExchangeEnvironment`] has exactly two variants:
//!   `Sandbox` and `TestFixtures`.
//! - LIVE-SANDBOX LEG: PARKED. No global exchange offers a
//!   sandbox/test API without an account signup (and business
//!   KYC) as of 2026-12-29 — Binance testnet, Coinbase sandbox
//!   and Kraken's environments all require an account first.
//!   Signup and KYC are out of scope for this train, so the
//!   adapter is built and proven against recorded fixture
//!   responses served locally, and the exact missing step is:
//!   an operator-owned, KYC-completed exchange account plus a
//!   trade-only API key issued inside it. Until that exists,
//!   no sandbox order can be placed and this module says so.
//! - Supply-chain trap from the library report: there is NO
//!   official Kraken crate. The crates.io `kraken-sdk` 0.1.1
//!   package is an unrelated hackathon project and must never
//!   be adopted. This adapter is hand-written reqwest against
//!   a documented HTTP shape, behind the trait, on purpose.
//!
//! Credential rule: the trade-only API key is held ONLY as a
//! `secret://` reference in this module. The value is resolved
//! at call time through a [`SecretResolver`] the caller
//! supplies (in production, the node's secret manager); it is
//! never stored in the adapter, never logged, and a reference
//! that is not a `secret://` reference is refused at
//! construction. The key must be trade-only (no withdrawal
//! permission) — that restriction is the design, per the
//! report.
//!
//! Withdrawal lock: a conversion flow's withdrawal address
//! starts locked to the node's deposit address and can only
//! move through a pending change approved by a SECOND
//! approver (the existing maker-checker second-approval rule
//! from `foundation_payouts`: the proposer can never approve
//! their own change). There is no direct setter.

use std::str::FromStr;
use std::sync::Arc;

use rust_decimal::Decimal;

/// The only environments this adapter can target. There is
/// deliberately no live variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExchangeEnvironment {
    /// An exchange sandbox/test environment (account-gated;
    /// see the module docs for the parked leg).
    Sandbox,
    /// Recorded fixture responses, served locally in tests.
    TestFixtures,
}

impl ExchangeEnvironment {
    /// Stable wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::TestFixtures => "test-fixtures",
        }
    }
}

/// The exact parked status of the live-sandbox leg, exposed
/// by the operator API verbatim.
pub const LIVE_SANDBOX_PARKED_REASON: &str = "parked: no global exchange offers a sandbox/test API without account signup and KYC, which are out of scope; the missing step is an operator-owned KYC-completed exchange account with a trade-only API key issued inside it";

/// Resolves a `secret://` reference to its value at call
/// time. Production wiring passes the node's secret manager;
/// the adapter itself never stores values.
pub trait SecretResolver: Send + Sync {
    /// Resolve one reference, or `None` when unavailable.
    fn resolve(&self, reference: &str) -> Option<String>;
}

/// A conversion request: sell `amount` of a fiat currency for
/// a stablecoin asset, at market, batched by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionRequest {
    /// Fiat currency sold (ISO 4217, e.g. `EUR`).
    pub from_currency: String,
    /// Stablecoin asset bought (e.g. `USDC`).
    pub to_asset: String,
    /// Exact amount of fiat currency to convert.
    pub amount: Decimal,
}

/// Order lifecycle as the adapter reports it. `Unknown` is a
/// real state: an unrecognised provider status maps here,
/// never to a guessed success.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderStatus {
    /// Accepted by the venue, not yet filled.
    Placed,
    /// Fully filled.
    Filled,
    /// Rejected by the venue.
    Rejected,
    /// Status text this adapter does not know.
    Unknown,
}

impl OrderStatus {
    fn from_wire(raw: &str) -> Self {
        match raw {
            "placed" | "open" | "new" => Self::Placed,
            "filled" | "closed" | "done" => Self::Filled,
            "rejected" | "canceled" | "cancelled" | "expired" => Self::Rejected,
            _ => Self::Unknown,
        }
    }
}

/// One conversion order as recorded by the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionOrder {
    /// Venue order id.
    pub order_id: String,
    /// Current status.
    pub status: OrderStatus,
    /// Filled stablecoin amount, when the venue reported one.
    pub filled_amount: Option<Decimal>,
}

/// Why an exchange operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeError {
    /// Configuration refused (bad key reference, bad URL,
    /// environment/URL mismatch).
    Config(String),
    /// The secret reference could not be resolved.
    SecretUnavailable,
    /// HTTP or payload failure (no secret material included).
    Transport(String),
    /// A withdrawal-address change was refused.
    AddressChange(String),
    /// Bad request fields.
    InvalidRequest(String),
}

impl std::fmt::Display for ExchangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(why) => write!(f, "exchange config refused: {why}"),
            Self::SecretUnavailable => write!(f, "exchange api key reference unresolved"),
            Self::Transport(why) => write!(f, "exchange transport failed: {why}"),
            Self::AddressChange(why) => write!(f, "withdrawal address change refused: {why}"),
            Self::InvalidRequest(why) => write!(f, "invalid conversion request: {why}"),
        }
    }
}

impl std::error::Error for ExchangeError {}

/// The exchange boundary. One implementation ships in this
/// packet (reqwest); official per-exchange SDKs, where they
/// exist, would still sit behind this trait.
pub trait ExchangeClient: Send + Sync {
    /// Which environment this client targets.
    fn environment(&self) -> ExchangeEnvironment;
    /// Place a market conversion order.
    ///
    /// # Errors
    /// Returns [`ExchangeError`] on transport or venue failure.
    async fn place_conversion(
        &self,
        request: &ConversionRequest,
    ) -> Result<ConversionOrder, ExchangeError>;
    /// Read an order back.
    ///
    /// # Errors
    /// Returns [`ExchangeError`] on transport or venue failure.
    async fn order_status(&self, order_id: &str) -> Result<ConversionOrder, ExchangeError>;
}

/// The one reqwest-based adapter. It speaks a small documented
/// JSON shape (`POST /v1/orders`, `GET /v1/orders/{id}` with an
/// `X-API-Key` header) — the shape the recorded fixtures use —
/// so a real venue integration is a mapping exercise behind
/// the trait, not a rewrite.
pub struct ReqwestExchangeClient {
    http: reqwest::Client,
    base_url: String,
    api_key_ref: String,
    resolver: Arc<dyn SecretResolver>,
    environment: ExchangeEnvironment,
}

impl ReqwestExchangeClient {
    /// Build the adapter. Fails closed when:
    /// - `api_key_ref` is not a `secret://` reference (a raw
    ///   key value is never accepted here);
    /// - the base URL is not https, except loopback http for
    ///   fixture testing;
    /// - the environment is `Sandbox` but the URL does not
    ///   look like a sandbox/test host (or loopback): a
    ///   production-looking URL is refused, always.
    ///
    /// # Errors
    /// Returns [`ExchangeError::Config`] for any of the above.
    pub fn new(
        base_url: &str,
        api_key_ref: &str,
        resolver: Arc<dyn SecretResolver>,
        environment: ExchangeEnvironment,
    ) -> Result<Self, ExchangeError> {
        if !api_key_ref.starts_with("secret://") {
            return Err(ExchangeError::Config(
                "api key must be held as a secret:// reference, never a value".to_string(),
            ));
        }
        let base = base_url.trim().trim_end_matches('/');
        let loopback = base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost");
        if !base.starts_with("https://") && !loopback {
            return Err(ExchangeError::Config(
                "base url must be https (loopback http allowed for fixtures)".to_string(),
            ));
        }
        if environment == ExchangeEnvironment::Sandbox && !loopback {
            let lower = base.to_ascii_lowercase();
            if !(lower.contains("sandbox") || lower.contains("test")) {
                return Err(ExchangeError::Config(
                    "sandbox environment requires a sandbox/test host; production-looking URL refused"
                        .to_string(),
                ));
            }
        }
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| ExchangeError::Config(e.to_string()))?;
        Ok(Self {
            http,
            base_url: base.to_string(),
            api_key_ref: api_key_ref.to_string(),
            resolver,
            environment,
        })
    }

    fn api_key(&self) -> Result<String, ExchangeError> {
        self.resolver
            .resolve(&self.api_key_ref)
            .ok_or(ExchangeError::SecretUnavailable)
    }

    async fn send_order_json(
        &self,
        response: reqwest::Response,
    ) -> Result<ConversionOrder, ExchangeError> {
        if !response.status().is_success() {
            return Err(ExchangeError::Transport(format!(
                "venue returned HTTP {}",
                response.status().as_u16()
            )));
        }
        let value: serde_json::Value = response
            .json()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        let order_id = value
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ExchangeError::Transport("order response missing id".to_string()))?
            .to_string();
        let status = value
            .get("status")
            .and_then(|v| v.as_str())
            .map_or(OrderStatus::Unknown, OrderStatus::from_wire);
        let filled_amount = value
            .get("filledAmount")
            .and_then(|v| v.as_str())
            .and_then(|text| Decimal::from_str(text).ok());
        Ok(ConversionOrder {
            order_id,
            status,
            filled_amount,
        })
    }
}

impl ExchangeClient for ReqwestExchangeClient {
    fn environment(&self) -> ExchangeEnvironment {
        self.environment
    }

    async fn place_conversion(
        &self,
        request: &ConversionRequest,
    ) -> Result<ConversionOrder, ExchangeError> {
        if request.amount <= Decimal::ZERO {
            return Err(ExchangeError::InvalidRequest(
                "amount must be positive".to_string(),
            ));
        }
        let key = self.api_key()?;
        let response = self
            .http
            .post(format!("{}/v1/orders", self.base_url))
            .header("X-API-Key", key)
            .json(&serde_json::json!({
                "fromCurrency": request.from_currency,
                "toAsset": request.to_asset,
                "amount": request.amount.to_string(),
                "type": "market",
            }))
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        self.send_order_json(response).await
    }

    async fn order_status(&self, order_id: &str) -> Result<ConversionOrder, ExchangeError> {
        let key = self.api_key()?;
        let response = self
            .http
            .get(format!("{}/v1/orders/{order_id}", self.base_url))
            .header("X-API-Key", key)
            .send()
            .await
            .map_err(|e| ExchangeError::Transport(e.without_url().to_string()))?;
        self.send_order_json(response).await
    }
}

/// The output of a filled conversion: an instruction to
/// withdraw the bought stablecoin to the node's deposit flow.
/// The withdrawal address on it is the flow's locked address
/// at instruction time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithdrawalInstruction {
    /// The conversion order that produced it.
    pub order_id: String,
    /// Stablecoin asset to withdraw.
    pub asset: String,
    /// Amount to withdraw (the filled amount).
    pub amount: Decimal,
    /// The locked withdrawal address — the node's deposit
    /// address unless a second-approved change moved it.
    pub withdrawal_address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingAddressChange {
    new_address: String,
    proposed_by: String,
}

/// A conversion flow bound to one client and one node deposit
/// address. The withdrawal address is locked to the node
/// deposit address; changing it needs a proposal plus a
/// second approver (maker-checker, the same rule as the
/// existing payout second-approval flow — there is no second
/// approval path and no direct setter).
pub struct ConversionFlow<C: ExchangeClient> {
    client: C,
    node_deposit_address: String,
    withdrawal_address: String,
    pending_change: Option<PendingAddressChange>,
}

impl<C: ExchangeClient> ConversionFlow<C> {
    /// A flow whose withdrawal address is locked to the
    /// node's deposit address.
    pub fn new(client: C, node_deposit_address: &str) -> Self {
        Self {
            client,
            node_deposit_address: node_deposit_address.to_string(),
            withdrawal_address: node_deposit_address.to_string(),
            pending_change: None,
        }
    }

    /// The node's deposit address (the original lock target).
    #[must_use]
    pub fn node_deposit_address(&self) -> &str {
        &self.node_deposit_address
    }

    /// The current locked withdrawal address.
    #[must_use]
    pub fn withdrawal_address(&self) -> &str {
        &self.withdrawal_address
    }

    /// Run a conversion and, when the order is filled, produce
    /// the withdrawal-to-node instruction at the locked
    /// address. An unfilled order produces no instruction.
    ///
    /// # Errors
    /// Returns [`ExchangeError`] on transport failure or when
    /// the order is not filled.
    pub async fn convert(
        &self,
        request: &ConversionRequest,
    ) -> Result<WithdrawalInstruction, ExchangeError> {
        let order = self.client.place_conversion(request).await?;
        let order = if order.status == OrderStatus::Placed {
            self.client.order_status(&order.order_id).await?
        } else {
            order
        };
        if order.status != OrderStatus::Filled {
            return Err(ExchangeError::Transport(format!(
                "order {} not filled (status {:?}); no withdrawal instruction",
                order.order_id, order.status
            )));
        }
        let amount = order.filled_amount.ok_or_else(|| {
            ExchangeError::Transport("filled order carried no filled amount".to_string())
        })?;
        Ok(WithdrawalInstruction {
            order_id: order.order_id,
            asset: request.to_asset.clone(),
            amount,
            withdrawal_address: self.withdrawal_address.clone(),
        })
    }

    /// Propose a withdrawal-address change. Nothing moves
    /// until a second approver approves it.
    ///
    /// # Errors
    /// Returns [`ExchangeError::AddressChange`] when a change
    /// is already pending or the address is empty/unchanged.
    pub fn propose_withdrawal_address_change(
        &mut self,
        new_address: &str,
        proposed_by: &str,
    ) -> Result<(), ExchangeError> {
        if self.pending_change.is_some() {
            return Err(ExchangeError::AddressChange(
                "a change is already pending second approval".to_string(),
            ));
        }
        if new_address.trim().is_empty() || new_address == self.withdrawal_address {
            return Err(ExchangeError::AddressChange(
                "new address must differ from the locked address".to_string(),
            ));
        }
        self.pending_change = Some(PendingAddressChange {
            new_address: new_address.trim().to_string(),
            proposed_by: proposed_by.to_string(),
        });
        Ok(())
    }

    /// Approve the pending change as the second approver.
    /// The proposer can never approve their own change.
    ///
    /// # Errors
    /// Returns [`ExchangeError::AddressChange`] when nothing
    /// is pending or the approver is the proposer.
    pub fn approve_withdrawal_address_change(
        &mut self,
        approved_by: &str,
    ) -> Result<(), ExchangeError> {
        let pending = self.pending_change.take().ok_or_else(|| {
            ExchangeError::AddressChange("no pending change to approve".to_string())
        })?;
        if pending.proposed_by == approved_by {
            self.pending_change = Some(pending);
            return Err(ExchangeError::AddressChange(
                "maker cannot approve their own change (second approval required)".to_string(),
            ));
        }
        self.withdrawal_address = pending.new_address;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
