//! Embedded card-to-crypto on-ramp (feature `onramp-embed`).
//!
//! A merchant's customer pays by card inside the unified checkout;
//! a licensed on-ramp provider takes the fiat and delivers
//! USDT/USDC directly to the merchant's contract wallet (the
//! PartyWallet from the wallet registry). The node never touches
//! the card, the fiat, or the provider's KYC: it creates the
//! provider session bound to the merchant's wallet, records the
//! provider's signed claim, and lets the chain watcher confirm the
//! actual arrival. A provider webhook is a claim, never a
//! confirmation — only a confirmed on-chain transfer closes the
//! checkout, through the existing unified-checkout close path.
//!
//! Safety rules, mirroring `exchange_conversion`:
//! - Credentials live only as `secret://` references in central
//!   config and are resolved through the secret manager at call
//!   time; no key value is ever stored on a struct or in the DB.
//! - There is deliberately NO live environment. The only variants
//!   are `Sandbox` and `TestFixtures`; a sandbox-configured client
//!   refuses a production-looking API host at construction. The
//!   live provider account is a human step that comes later.
//! - An unknown provider status maps to `Unknown`, never to a
//!   guessed success.
//! - Amounts cross the wire as `Decimal` and are converted to
//!   minor units exactly; a non-integral minor amount is refused,
//!   never rounded.
//!
//! Library-first: HTTP and JSON via `reqwest`/`serde_json` (the
//! same stack as the exchange adapter), amounts via `rust_decimal`
//! (already a fiat dependency), webhook signatures via `hmac` +
//! `sha2` with constant-time comparison from the `hmac` crate.
//! Hand-rolled remainder: the provider status vocabulary mapping
//! and this state machine — provider-specific domain rules no
//! library carries.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use secrecy::ExposeSecret;

use crate::exchange_conversion::SecretResolver;
use crate::secrets::{resolve_config_secret, SecretProvider};

pub mod transak;

/// The only environments this build can run in. There is no live
/// variant on purpose: production credentials and a production
/// host cannot be configured into this code until a later,
/// separately reviewed packet adds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnrampEnvironment {
    /// The provider's public sandbox/staging environment.
    Sandbox,
    /// A local fixture server (wiremock in tests).
    TestFixtures,
}

/// Who bears the on-ramp provider's fee. The platform fee is
/// priced into the invoice exactly as today and is never mixed
/// with the provider fee; this only decides whether the provider
/// fee rides on top of the payer's card charge (`Payer`, the
/// default) or comes out of the delivered crypto (`Merchant`,
/// which honestly means the delivered amount is short of the
/// invoice amount and lands in the review queue unless the
/// merchant tops up).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeBearer {
    Payer,
    Merchant,
}

impl FeeBearer {
    /// Parse the central-config value; unset means `Payer`. Any
    /// other value is a configuration error, never a silent
    /// fallback — this is a money setting.
    pub fn from_config(raw: Option<&str>) -> Result<Self, OnrampError> {
        match raw.map(str::trim) {
            None | Some("" | "payer") => Ok(Self::Payer),
            Some("merchant") => Ok(Self::Merchant),
            Some(other) => Err(OnrampError::Config(format!(
                "onramp_fee_bearer must be 'payer' or 'merchant', got '{other}'"
            ))),
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Payer => "payer",
            Self::Merchant => "merchant",
        }
    }
}

/// Errors of the on-ramp boundary. Messages never carry secret
/// values or provider response bodies.
#[derive(Debug)]
pub enum OnrampError {
    /// Static configuration is invalid (fail-closed).
    Config(String),
    /// A configured `secret://` reference did not resolve.
    SecretUnavailable,
    /// The provider could not be reached or answered badly.
    Transport(String),
    /// The request itself is invalid for this boundary.
    InvalidRequest(String),
    /// The provider reported a status this build does not know.
    UnknownStatus(String),
    /// A webhook or response payload did not parse.
    BadPayload(String),
    /// A provider event tried to move a session out of a state
    /// it cannot leave.
    InvalidTransition(String),
}

impl fmt::Display for OnrampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(m) => write!(f, "onramp config: {m}"),
            Self::SecretUnavailable => write!(f, "onramp secret reference did not resolve"),
            Self::Transport(m) => write!(f, "onramp transport: {m}"),
            Self::InvalidRequest(m) => write!(f, "onramp invalid request: {m}"),
            Self::UnknownStatus(m) => write!(f, "onramp unknown provider status: {m}"),
            Self::BadPayload(m) => write!(f, "onramp bad payload: {m}"),
            Self::InvalidTransition(m) => write!(f, "onramp invalid transition: {m}"),
        }
    }
}

impl std::error::Error for OnrampError {}

/// One provider session creation, bound by the caller to one
/// unified checkout. `partner_order_id` is OUR session id: it
/// round-trips through the provider's widget and webhooks, which
/// is what makes provider claims matchable to our rows.
#[derive(Debug, Clone)]
pub struct CreateSessionRequest {
    pub partner_order_id: String,
    /// The merchant's contract wallet. The provider must deliver
    /// here and the payer must not be able to change it.
    pub wallet_address: String,
    /// Token symbol on the wire (`USDC` / `USDT`).
    pub asset: String,
    /// Provider network name (`base` / `bsc`).
    pub network: String,
    pub chain_id: u64,
    pub fiat_currency: String,
    pub fiat_amount: Decimal,
    pub fee_bearer: FeeBearer,
}

/// What the provider hands back for one session creation.
#[derive(Debug, Clone)]
pub struct CreatedSession {
    /// The embedded widget URL to render inside the checkout.
    pub widget_url: String,
    /// Unix seconds after which the widget URL is dead and a
    /// fresh one must be minted for the same session.
    pub expires_at_unix: i64,
}

/// A provider order's normalised status. `Settled` means the
/// provider CLAIMS the crypto was sent; it is never treated as
/// on-chain confirmation anywhere in this codebase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderOrderStatus {
    Pending,
    Settled,
    Failed,
    Refunded,
    Expired,
    Unknown,
}

/// A provider order read back from the provider (status polling
/// or a verified webhook, normalised to the same shape).
#[derive(Debug, Clone)]
pub struct ProviderOrder {
    pub provider_order_id: String,
    pub partner_order_id: String,
    pub status: ProviderOrderStatus,
    /// The amount the provider says it delivered, in whole token
    /// units. Converted with the session's decimals by the caller.
    pub delivered_amount: Option<Decimal>,
    pub tx_hash: Option<String>,
}

/// The session lifecycle. Only these states exist; each one is
/// justified in the design note (`DESIGN.md` in the on-ramp
/// packet): `Created` (bound, unpaid), `ProviderSettled`
/// (provider claims delivery; awaiting the watcher),
/// `Closed` (watcher confirmed; checkout closed), `NeedsReview`
/// (money-shaped surprise a human must resolve), `Failed`
/// (provider refused or the order died), `Expired` (window
/// lapsed with nothing delivered), `Refunded` (provider took the
/// money back before any close).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    Created,
    ProviderSettled,
    Closed,
    NeedsReview,
    Failed,
    Expired,
    Refunded,
}

impl SessionStatus {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::ProviderSettled => "provider_settled",
            Self::Closed => "closed",
            Self::NeedsReview => "needs_review",
            Self::Failed => "failed",
            Self::Expired => "expired",
            Self::Refunded => "refunded",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "created" => Some(Self::Created),
            "provider_settled" => Some(Self::ProviderSettled),
            "closed" => Some(Self::Closed),
            "needs_review" => Some(Self::NeedsReview),
            "failed" => Some(Self::Failed),
            "expired" => Some(Self::Expired),
            "refunded" => Some(Self::Refunded),
            _ => None,
        }
    }

    /// States a session cannot leave via a provider event.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Closed | Self::Failed | Self::Expired | Self::Refunded
        )
    }
}

/// Apply one provider status to a session state. Pure and total:
/// every (state, status) pair has exactly one answer, and the
/// money-dangerous ones are errors or `NeedsReview`, never a
/// silent success. Mirrors the terminal-state contract of the
/// card-onramp boundary (PR 211/259).
pub fn apply_provider_status(
    current: SessionStatus,
    incoming: ProviderOrderStatus,
) -> Result<SessionStatus, OnrampError> {
    if current == SessionStatus::NeedsReview {
        // Sticky: only a human moves a session out of review.
        return Ok(SessionStatus::NeedsReview);
    }
    if current.is_terminal() {
        return Err(OnrampError::InvalidTransition(format!(
            "session is {} and accepts no provider event",
            current.as_str()
        )));
    }
    match (current, incoming) {
        (_, ProviderOrderStatus::Pending | ProviderOrderStatus::Unknown) => Ok(current),
        (SessionStatus::Created, ProviderOrderStatus::Settled) => {
            Ok(SessionStatus::ProviderSettled)
        }
        (SessionStatus::ProviderSettled, ProviderOrderStatus::Settled) => {
            Ok(SessionStatus::ProviderSettled)
        }
        (SessionStatus::Created, ProviderOrderStatus::Failed) => Ok(SessionStatus::Failed),
        (SessionStatus::Created, ProviderOrderStatus::Expired) => Ok(SessionStatus::Expired),
        (SessionStatus::Created, ProviderOrderStatus::Refunded) => Ok(SessionStatus::Refunded),
        // A refund or failure AFTER the provider claimed delivery
        // is a money-shaped surprise: a human resolves it.
        (
            SessionStatus::ProviderSettled,
            ProviderOrderStatus::Refunded
            | ProviderOrderStatus::Failed
            | ProviderOrderStatus::Expired,
        ) => Ok(SessionStatus::NeedsReview),
        // Unreachable today (terminal states returned above); an
        // error, not a panic, if the guards ever change.
        _ => Err(OnrampError::InvalidTransition(format!(
            "no transition from {} on this provider status",
            current.as_str()
        ))),
    }
}

/// The asset this build can route per chain: symbol, provider
/// network name, token decimals. Only the two shared-core pins
/// exist — USDC on Base (8453) and USDT on BSC (56). Any other
/// chain is refused here, before any provider call.
#[must_use]
pub fn asset_for_chain(chain_id: u64) -> Option<(&'static str, &'static str, u32)> {
    match chain_id {
        8453 => Some(("USDC", "base", 6)),
        56 => Some(("USDT", "bsc", 6)),
        _ => None,
    }
}

/// Convert a whole-token `Decimal` amount to minor units exactly.
/// Returns `None` when the amount is negative or does not land on
/// a whole minor unit — a fractional minor unit is refused, never
/// rounded (the exchange adapter's rule, PR 297).
#[must_use]
pub fn crypto_amount_to_minor(amount: Decimal, decimals: u32) -> Option<u128> {
    if amount.is_sign_negative() {
        return None;
    }
    let scaled = amount.checked_mul(Decimal::from(10u64.checked_pow(decimals)?))?;
    if scaled != scaled.trunc() {
        return None;
    }
    rust_decimal::prelude::ToPrimitive::to_u128(&scaled)
}

/// One boxed provider call. The trait returns these so it stays
/// dyn-compatible (the runtime holds the provider behind `Arc<dyn
/// OnrampProvider>`) without an async-trait dependency — the
/// pattern this codebase uses instead of adding crates.
pub type OnrampFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, OnrampError>> + Send + 'a>>;

/// The provider boundary, mirroring `ExchangeClient` (PR 297).
/// Implementations hold only `secret://` references and resolve
/// them per call through the injected resolver.
pub trait OnrampProvider: Send + Sync {
    /// Stable provider id (`transak`); the webhook route matches
    /// the URL segment against it.
    fn provider_id(&self) -> &'static str;

    fn environment(&self) -> OnrampEnvironment;

    /// Create one embedded session. The implementation must lock
    /// the destination wallet so the payer cannot change it.
    fn create_session<'a>(
        &'a self,
        request: &'a CreateSessionRequest,
    ) -> OnrampFuture<'a, CreatedSession>;

    /// Read one order back from the provider by OUR order id.
    /// Used to confirm webhooks whose signature cannot be checked
    /// and to reconcile sessions whose webhooks never arrived.
    fn session_status<'a>(&'a self, partner_order_id: &'a str) -> OnrampFuture<'a, ProviderOrder>;

    /// Verify one raw webhook body. `signature` is the provider's
    /// signature header when the delivery carries one; some
    /// providers sign inside the body instead. Constant-time
    /// comparison only.
    fn verify_provider_webhook(&self, raw_body: &[u8], signature: Option<&str>) -> bool;

    /// Parse one (already verified, or to-be-confirmed) webhook
    /// body into the normalised order shape.
    fn parse_webhook(&self, raw_body: &[u8]) -> Result<ProviderOrder, OnrampError>;
}

/// Resolves `secret://` references through the node's secret
/// provider — the production `SecretResolver`, so on-ramp keys
/// live exactly where every other node secret lives.
pub struct NodeSecretResolver(pub Arc<dyn SecretProvider>);

impl SecretResolver for NodeSecretResolver {
    fn resolve(&self, reference: &str) -> Option<String> {
        resolve_config_secret(self.0.as_ref(), reference)
            .ok()
            .map(|secret| secret.expose_secret().to_string())
    }
}

/// The runtime the API layer holds: the configured provider (or
/// the reason there is none) and the fee-bearer setting. Built
/// once at startup from central config; a misconfigured on-ramp
/// degrades to "not configured" (routes answer 503), it never
/// takes the node down and never half-works.
pub struct OnrampRuntime {
    pub provider: Option<Arc<dyn OnrampProvider>>,
    pub fee_bearer: FeeBearer,
    /// Why no provider is configured, when that is the case.
    /// Safe to show to an operator; never contains a secret value.
    pub unconfigured_reason: Option<String>,
}

/// Build the runtime for node startup from the node's secret
/// provider, logging why the card rail is off when it is off.
/// Called once from `main`; kept here so the startup wiring in
/// `main` stays a single line.
pub fn build_runtime(
    cfg: &crate::config::Config,
    secrets: &Arc<dyn SecretProvider>,
) -> Arc<OnrampRuntime> {
    let runtime =
        OnrampRuntime::from_config(cfg, Arc::new(NodeSecretResolver(Arc::clone(secrets))));
    if let Some(reason) = &runtime.unconfigured_reason {
        tracing::warn!(%reason, "embedded on-ramp not configured; the card rail answers 503");
    }
    Arc::new(runtime)
}

impl OnrampRuntime {
    pub fn from_config(cfg: &crate::config::Config, resolver: Arc<dyn SecretResolver>) -> Self {
        let fee_bearer = match FeeBearer::from_config(cfg.onramp_fee_bearer.as_deref()) {
            Ok(bearer) => bearer,
            Err(err) => {
                return Self {
                    provider: None,
                    fee_bearer: FeeBearer::Payer,
                    unconfigured_reason: Some(err.to_string()),
                };
            }
        };
        let provider_name = cfg.onramp_provider.as_deref().unwrap_or("");
        if provider_name.is_empty() {
            return Self {
                provider: None,
                fee_bearer,
                unconfigured_reason: Some("onramp_provider is not set".to_string()),
            };
        }
        if provider_name != transak::PROVIDER_ID {
            return Self {
                provider: None,
                fee_bearer,
                unconfigured_reason: Some(format!(
                    "onramp provider '{provider_name}' is not implemented in this build"
                )),
            };
        }
        match transak::TransakClient::from_config(cfg, resolver) {
            Ok(client) => Self {
                provider: Some(Arc::new(client)),
                fee_bearer,
                unconfigured_reason: None,
            },
            Err(err) => Self {
                provider: None,
                fee_bearer,
                unconfigured_reason: Some(err.to_string()),
            },
        }
    }
}

#[cfg(test)]
mod tests;
