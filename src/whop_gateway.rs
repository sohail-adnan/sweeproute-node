//! Whop fiat-gateway adapter (feature `fiat-whop`, CONTRACTS
//! C39). A merchant connects HIS OWN Whop account to his
//! project; his customers pay by card through Whop inside the
//! unified checkout and Whop settles to the merchant's bank.
//!
//! Design: `~/workspace/sweeproute-whop-adapter-20261230/DESIGN.md`.
//! The shape mirrors the embedded on-ramp (PR 311) and the
//! issuer blacklist monitor (PR 314):
//!
//! - Credentials live only as `secret://` references on the
//!   per-project connection row and are resolved through the
//!   secret manager at call time; no key value is ever stored
//!   on a struct beyond the call or in the DB.
//! - There is deliberately NO live environment. The only
//!   variants are `Sandbox` and `TestFixtures`; construction
//!   refuses the production Whop host. The live leg is a
//!   later, separately reviewed packet.
//! - Whop is a partial merchant of record: chargebacks and
//!   sales tax stay with the merchant (see the disclosure in
//!   this module). Whop publishes no stablecoin settlement and
//!   this adapter never markets one.
//! - A verified `payment.succeeded` webhook is Whop's own
//!   settlement record — Whop is the processor of record for
//!   the card payment, so unlike the on-ramp (where a provider
//!   webhook is only a claim about an external chain) it
//!   confirms the fiat invoice, through the same confirm path
//!   and the same fee-pull recording as every other fiat rail.
//!   An unverified webhook confirms nothing, ever.
//! - The payout target (C44 addendum) is display only: the
//!   connection view shows the merchant the platform wallet
//!   SweepRoute provisioned for his project, with the steps
//!   to register it as a crypto payout method inside his own
//!   Whop account, USDC on Base only. Registration is the
//!   merchant's step in Whop's dashboard; this adapter calls
//!   no Whop API for it and holds no new credential. When a
//!   payout lands, the Base watcher records it as a payout
//!   receipt — informational money truth that confirms no
//!   invoice and closes no checkout.
//!
//! Library-first: HTTP and JSON via `reqwest`/`serde_json`,
//! webhook signatures via `hmac` + `sha2` (constant-time
//! `verify_slice`), amounts via `rust_decimal`, secrets via
//! the node's secret manager. Hand-rolled remainder: the
//! category vocabulary, the session state machine and the
//! Whop status mapping — SweepRoute/Whop domain rules no
//! library carries.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use secrecy::ExposeSecret;

use crate::exchange_conversion::SecretResolver;
use crate::secrets::{resolve_config_secret, SecretProvider};

pub mod payout;
pub mod verify;
pub mod whop_api;

/// Whop's public sandbox API base — the only default this
/// build has.
pub const SANDBOX_API_BASE: &str = "https://sandbox-api.whop.com/api/v1";

/// Whop's production API base. Named only so construction can
/// refuse it: this build cannot call production.
pub const PRODUCTION_API_BASE: &str = "https://api.whop.com/api/v1";

/// The only environments this build can run in. There is no
/// live variant on purpose (the PR 311 rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhopEnvironment {
    /// Whop's public sandbox (separate account, no real money).
    Sandbox,
    /// A local fixture server (wiremock in tests).
    TestFixtures,
}

/// Errors of the Whop boundary. Messages never carry secret
/// values or provider response bodies.
#[derive(Debug)]
pub enum WhopError {
    /// Static configuration is invalid (fail-closed).
    Config(String),
    /// A configured `secret://` reference did not resolve.
    SecretUnavailable,
    /// The provider could not be reached or answered badly.
    Transport(String),
    /// The request itself is invalid for this boundary.
    InvalidRequest(String),
    /// The merchant's declared category is on Whop's published
    /// prohibited list; the string is the reason shown to the
    /// merchant. Onboarding into a ban is refused, always.
    CategoryRefused(String),
    /// The merchant has not acknowledged the current Whop
    /// terms disclosure.
    TermsNotAcknowledged,
    /// A provider event tried to move a session out of a state
    /// it cannot leave.
    InvalidTransition(String),
    /// A webhook or response payload did not parse.
    BadPayload(String),
}

impl fmt::Display for WhopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(m) => write!(f, "whop config: {m}"),
            Self::SecretUnavailable => write!(f, "whop secret reference did not resolve"),
            Self::Transport(m) => write!(f, "whop transport: {m}"),
            Self::InvalidRequest(m) => write!(f, "whop invalid request: {m}"),
            Self::CategoryRefused(m) => write!(f, "whop category refused: {m}"),
            Self::TermsNotAcknowledged => {
                write!(f, "whop terms disclosure has not been acknowledged")
            }
            Self::InvalidTransition(m) => write!(f, "whop invalid transition: {m}"),
            Self::BadPayload(m) => write!(f, "whop bad payload: {m}"),
        }
    }
}

impl std::error::Error for WhopError {}

/// The category pre-check verdict. The vocabulary is fixed in
/// code and mirrored by the dashboard's category select; the
/// lists transcribe Whop's published Prohibited Businesses
/// page as captured in the fiat providers scout (2026-12-30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryVerdict {
    /// Named by Whop as accepted/tolerated.
    Accepted,
    /// Not named by Whop either way. Accepted, but the warning
    /// is stored on the connection: unnamed is not approval.
    AcceptedWithWarning(&'static str),
    /// On Whop's published prohibited list; the string is the
    /// reason shown to the merchant.
    Refused(&'static str),
}

/// The warning recorded for categories Whop does not name.
pub const UNNAMED_CATEGORY_WARNING: &str = "Whop does not name this category in its published \
accepted or prohibited lists. Not being named is not an approval: Whop classifies businesses by \
what they actually sell and can re-check at any time.";

const PROHIBITED_CATEGORIES: &[(&str, &str)] = &[
    (
        "adult",
        "Whop prohibits adult content, products and services.",
    ),
    (
        "gambling_platform",
        "Whop prohibits gambling platforms and wagering. (Gambling information and picks are not banned; a platform that takes wagers is.)",
    ),
    (
        "crypto_asset_sales",
        "Whop prohibits selling cryptocurrencies, NFTs and other digital assets.",
    ),
    (
        "staking_yield_mining",
        "Whop prohibits staking, yield and cloud-mining offers.",
    ),
    (
        "cannabis_cbd",
        "Whop prohibits cannabis and CBD products.",
    ),
    (
        "alcohol_tobacco_vape",
        "Whop prohibits alcohol, tobacco and vape products.",
    ),
    (
        "prop_trading",
        "Whop prohibits prop-trading firms.",
    ),
    (
        "debt_lending",
        "Whop prohibits debt and lending services.",
    ),
    ("mlm", "Whop prohibits multi-level marketing."),
    (
        "lifetime_access",
        "Whop prohibits lifetime-access offers.",
    ),
];

const ACCEPTED_CATEGORIES: &[&str] = &[
    "courses",
    "paid_community",
    "coaching",
    "software",
    "templates",
    "trading_education",
    "digital_goods",
    "subscriptions",
];

/// Judge one declared category slug. A slug outside the whole
/// vocabulary is an invalid request, never a silent accept.
pub fn category_verdict(raw: &str) -> Result<CategoryVerdict, WhopError> {
    let slug = raw.trim();
    if let Some((_, reason)) = PROHIBITED_CATEGORIES.iter().find(|(name, _)| *name == slug) {
        return Ok(CategoryVerdict::Refused(reason));
    }
    if ACCEPTED_CATEGORIES.contains(&slug) {
        return Ok(CategoryVerdict::Accepted);
    }
    if slug == "other" {
        return Ok(CategoryVerdict::AcceptedWithWarning(
            UNNAMED_CATEGORY_WARNING,
        ));
    }
    Err(WhopError::InvalidRequest(format!(
        "unknown merchant category '{slug}'"
    )))
}

/// Every category slug the connect form may offer, refused
/// ones included (the form shows why they are refused).
#[must_use]
pub fn category_vocabulary() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = ACCEPTED_CATEGORIES.to_vec();
    all.push("other");
    all.extend(PROHIBITED_CATEGORIES.iter().map(|(name, _)| *name));
    all
}

/// The current disclosure version. Bump when the disclosure
/// text changes; connections stored on an older version stop
/// creating sessions until the merchant re-acknowledges.
/// Version 2 is the payout-target addendum (C44): the payout
/// bullet now describes Whop's own crypto payout aimed at
/// the merchant's platform wallet, so every connected
/// merchant re-acknowledges before new sessions.
pub const DISCLOSURE_VERSION: i32 = 2;

/// The Whop terms disclosure, shown verbatim in the connect
/// UI and returned by the connect and connection routes.
/// Wording is the design's §8 text; every figure is from
/// Whop's published schedule and Seller Terms as captured in
/// the fiat providers scout.
pub const DISCLOSURE: &str = "Connecting Whop means selling through your own Whop account, \
under Whop's terms — not SweepRoute's. Read these before you connect:\n\
- Whop is the merchant of record for card-network rules and settlement only. Sales tax and VAT \
stay yours unless you turn on Whop's tax collect-and-remit option (2% extra, US/UK/EU only).\n\
- Chargebacks are taken out of your Whop balance as they happen: the disputed amount plus a $15 fee.\n\
- Whop's terms allow it to hold a reserve of up to 100% of your funds for up to 180 days. If your \
account is suspended, the remaining balance is generally withdrawable only 120 days after the suspension.\n\
- Whop settles to your bank account by default. Whop also offers its own crypto payout inside \
your Whop account (5% + $1 per payout, Whop's published schedule). If you register the wallet \
address shown on this page as a crypto payout method in Whop, choosing USDC on the Base network, \
Whop sends that payout to your platform wallet and it is recorded here as a payout receipt. \
SweepRoute does not operate, convert or charge for that payout: the registration and the asset \
and network choices are yours, inside your Whop account. Whop's published documentation does not \
name the crypto payout asset or network, and names no USDT or BNB-chain payout at all — choose \
only USDC on Base for this wallet. A payout sent in another asset or on another network does not \
arrive in this wallet, and SweepRoute cannot intercept, redirect or recover it.\n\
- Whop's published fee schedule: 2.7% + $0.30 per domestic card payment, +1.5% for international \
cards, +1% for currency conversion, $15 per dispute. Whop's fees are charged by Whop and are \
separate from SweepRoute's fee.\n\
- Whop has not published whether it onboards merchants incorporated in the UAE. If that is you, \
confirm with Whop before you rely on this rail.";

/// The fee line shown next to every Whop checkout: Whop's fee
/// is Whop's, charged under its published schedule, and is
/// never blended into SweepRoute's fee.
pub const FEE_NOTE: &str = "Whop charges its own fee under its published schedule \
(2.7% + $0.30 per domestic card payment, +1.5% international, +1% currency conversion), \
shown by Whop at checkout and separate from SweepRoute's fee. Whop settles to the \
merchant's bank account; it does not settle in stablecoin.";

/// Whop's published fee schedule, structured for display. These
/// are Whop's published figures (scout, 2026-12-30), labelled
/// as the published schedule wherever they are shown — a
/// per-payment fee is displayed only when Whop reports it.
#[derive(Debug, Clone, Copy)]
pub struct PublishedFees {
    pub card_domestic: &'static str,
    pub card_international_extra: &'static str,
    pub currency_conversion_extra: &'static str,
    pub dispute_fee: &'static str,
    pub settlement: &'static str,
}

pub const PUBLISHED_FEES: PublishedFees = PublishedFees {
    card_domestic: "2.7% + $0.30",
    card_international_extra: "+1.5%",
    currency_conversion_extra: "+1%",
    dispute_fee: "$15",
    settlement: "bank (USD/EUR/GBP/CAD/AUD), standard up to 5 business days",
};

/// The payout target's asset (C44). These two constants are
/// the ONLY asset and network strings the payout-target
/// feature may present: of the node's two watched settlement
/// pins, only Base USDC has any evidence behind it as a Whop
/// payout (live-product evidence, not Whop documentation —
/// see the disclosure). BEP20 USDT is excluded entirely: no
/// source of any kind shows Whop paying out USDT or paying
/// out on BSC.
pub const PAYOUT_TARGET_ASSET: &str = "USDC";

/// The payout target's network. See [`PAYOUT_TARGET_ASSET`].
pub const PAYOUT_TARGET_NETWORK: &str = "Base";

/// The payout-target steps, verbatim dashboard copy (design
/// addendum §4.2). The first entry is the block's heading,
/// the second its introduction, the last its closing note;
/// the entries between them are the numbered steps, in
/// order.
pub const PAYOUT_TARGET_STEPS: &[&str] = &[
    "Get Whop payouts into your platform wallet",
    "Whop can pay your balance out in crypto instead of to your bank. To receive it in the \
wallet SweepRoute provisioned for you:",
    "In your Whop dashboard, go to Balances → Payout methods → Add payout method, and choose Crypto.",
    "Choose USDC, and the Base network. No other asset or network reaches this wallet.",
    "Paste the address shown here, exactly.",
    "Confirm in Whop. Whop charges 5% + $1 per crypto payout (its published schedule) and its \
minimum withdrawal is $10.",
    "When a payout lands, it appears below as a payout receipt. A payout is a withdrawal of \
your Whop balance, minus Whop's fee and anything Whop holds in reserve — it is not tied to \
any single sale, and it does not change the status of any invoice.",
];

/// The payout-target warnings, verbatim dashboard copy
/// (design addendum §4.3). The first entry is the notice's
/// heading; the rest are the warnings, in order.
pub const PAYOUT_TARGET_WARNINGS: &[&str] = &[
    "Read before you register:",
    "The address and the network are a pair. USDC sent on any network other than Base, and \
any asset other than USDC, will not arrive in this wallet. SweepRoute cannot intercept, \
redirect or recover a payout sent the wrong way — the choice is made by you, inside Whop.",
    "Whop's rules say a payout method must belong to you or your verified business, and Whop \
can pause payouts and ask for proof of ownership. Register this address only as your own \
payout method, and only if the wallet is yours to prove.",
    "Whop does not publish whether its crypto payout offers USDC, the Base network, or payouts \
to merchants in the UAE. If your Whop dashboard does not offer USDC on Base, do not substitute \
another asset or network — use a bank payout instead.",
    "Whop does not offer crypto payouts at all in Egypt, Kenya or Ghana (its published restriction).",
];

/// A session's lifecycle. Only these states exist; each is
/// justified in the design (§7). Dispute and refund states are
/// bookkeeping truth about money at Whop; they never rewrite
/// the fiat invoice's confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    /// Checkout configuration created, no payment event yet.
    Created,
    /// Whop reports the payment in flight (pending/authorized/
    /// requires action). Never treated as paid.
    Pending,
    /// `payment.succeeded` applied; invoice confirmed.
    Paid,
    /// Payment failed or was canceled before any success.
    Failed,
    /// Cumulative refunds equal the payment amount.
    Refunded,
    /// A dispute is open against the payment.
    Disputed,
    /// The open dispute was decided for the merchant.
    DisputeWon,
    /// The open dispute was decided against the merchant. No
    /// refund record will ever exist for this money.
    DisputeLost,
    /// A money-shaped surprise a human must resolve (e.g. a
    /// success amount that does not match the invoice).
    NeedsReview,
    /// Whop took the customer's money but SweepRoute's
    /// platform fee (USD 1.00 + 1%, locked at invoice
    /// creation) could not be pulled from the fee wallet, so
    /// the invoice is NOT confirmed and the checkout stays
    /// open (C39.E12). Not terminal: a redelivery re-attempts
    /// the pull once the wallet is funded, and only a
    /// success moves the session on to `paid`.
    FeeOwed,
}

impl SessionStatus {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Pending => "pending",
            Self::Paid => "paid",
            Self::Failed => "failed",
            Self::Refunded => "refunded",
            Self::Disputed => "disputed",
            Self::DisputeWon => "dispute_won",
            Self::DisputeLost => "dispute_lost",
            Self::NeedsReview => "needs_review",
            Self::FeeOwed => "fee_owed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "created" => Some(Self::Created),
            "pending" => Some(Self::Pending),
            "paid" => Some(Self::Paid),
            "failed" => Some(Self::Failed),
            "refunded" => Some(Self::Refunded),
            "disputed" => Some(Self::Disputed),
            "dispute_won" => Some(Self::DisputeWon),
            "dispute_lost" => Some(Self::DisputeLost),
            "needs_review" => Some(Self::NeedsReview),
            "fee_owed" => Some(Self::FeeOwed),
            _ => None,
        }
    }

    /// States no payment event can move a session out of.
    #[must_use]
    pub fn is_terminal_for_payments(&self) -> bool {
        matches!(
            self,
            Self::Paid | Self::Failed | Self::Refunded | Self::DisputeLost | Self::NeedsReview
        )
    }
}

/// The webhook event kinds this adapter acts on. Anything else
/// Whop sends maps to `Unknown` and is recorded, never applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhopEventKind {
    PaymentSucceeded,
    PaymentFailed,
    PaymentPending,
    PaymentAuthorized,
    PaymentRequiresAction,
    PaymentCanceled,
    RefundCreated,
    RefundUpdated,
    DisputeCreated,
    DisputeUpdated,
    DisputeAlert,
    Unknown,
}

impl WhopEventKind {
    #[must_use]
    pub fn from_event_type(raw: &str) -> Self {
        match raw {
            "payment.succeeded" => Self::PaymentSucceeded,
            "payment.failed" => Self::PaymentFailed,
            "payment.pending" => Self::PaymentPending,
            "payment.authorized" => Self::PaymentAuthorized,
            "payment.requires_action" => Self::PaymentRequiresAction,
            "payment.canceled" => Self::PaymentCanceled,
            "refund.created" => Self::RefundCreated,
            "refund.updated" => Self::RefundUpdated,
            "dispute.created" => Self::DisputeCreated,
            "dispute.updated" => Self::DisputeUpdated,
            "dispute_alert.created" => Self::DisputeAlert,
            _ => Self::Unknown,
        }
    }

    #[must_use]
    pub fn is_payment_event(&self) -> bool {
        matches!(
            self,
            Self::PaymentSucceeded
                | Self::PaymentFailed
                | Self::PaymentPending
                | Self::PaymentAuthorized
                | Self::PaymentRequiresAction
                | Self::PaymentCanceled
        )
    }
}

/// Apply one payment event kind to a session state. Pure and
/// total over payment events: `NeedsReview` is sticky (only a
/// human moves a session out of review), terminal states
/// refuse payment transitions, and an in-flight signal never
/// confirms anything. Refund and dispute kinds are NOT handled
/// here — they are ledger bookkeeping in the DB layer, because
/// they turn on payload amounts and dispute statuses, not on
/// the session's payment state.
pub fn apply_payment_event(
    current: SessionStatus,
    kind: WhopEventKind,
) -> Result<SessionStatus, WhopError> {
    if current == SessionStatus::NeedsReview {
        return Ok(SessionStatus::NeedsReview);
    }
    if current == SessionStatus::FeeOwed {
        // The fee gate (C39.E12): only the success whose
        // apply re-attempts the fee pull may move a fee-owed
        // session, and only to `paid`; every other payment
        // signal leaves the state untouched.
        return Ok(match kind {
            WhopEventKind::PaymentSucceeded => SessionStatus::Paid,
            _ => SessionStatus::FeeOwed,
        });
    }
    if current.is_terminal_for_payments() {
        return Err(WhopError::InvalidTransition(format!(
            "session is {} and accepts no payment event",
            current.as_str()
        )));
    }
    match (current, kind) {
        (
            _,
            WhopEventKind::PaymentPending
            | WhopEventKind::PaymentAuthorized
            | WhopEventKind::PaymentRequiresAction,
        ) => Ok(SessionStatus::Pending),
        (_, WhopEventKind::PaymentSucceeded) => Ok(SessionStatus::Paid),
        (_, WhopEventKind::PaymentFailed | WhopEventKind::PaymentCanceled) => {
            Ok(SessionStatus::Failed)
        }
        _ => Err(WhopError::InvalidTransition(format!(
            "event kind is not a payment transition for a session in {}",
            current.as_str()
        ))),
    }
}

/// One checkout creation, bound by the caller to one unified
/// checkout. Our session id round-trips through Whop's
/// metadata, which is what makes webhook deliveries matchable
/// to our rows.
#[derive(Debug, Clone)]
pub struct CreateCheckoutRequest {
    /// The merchant's Whop account id (`biz_…`).
    pub account_id: String,
    /// Our session id (metadata `sweeproute_session_id`).
    pub session_id: String,
    /// Our unified checkout id (metadata).
    pub checkout_id: String,
    /// Our fiat invoice id (metadata).
    pub invoice_id: String,
    /// Exact amount in major units (converted from the fiat
    /// invoice's minor units by the caller, exactly).
    pub amount: Decimal,
    /// ISO currency, lower-cased for Whop's enum.
    pub currency: String,
    /// Where Whop sends the buyer after checkout.
    pub redirect_url: Option<String>,
}

/// What Whop hands back for one checkout configuration.
#[derive(Debug, Clone)]
pub struct CreatedCheckout {
    pub configuration_id: String,
    pub purchase_url: String,
}

/// The outcome of one refund call: the updated payment's
/// cumulative refunded amount, when Whop reports it.
#[derive(Debug, Clone)]
pub struct RefundOutcome {
    pub payment_id: String,
    pub refunded_amount_minor: Option<i64>,
}

/// One boxed provider call (the codebase's dyn-compatible
/// future pattern, as in `OnrampProvider`).
pub type WhopFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, WhopError>> + Send + 'a>>;

/// The provider boundary. Implementations hold only a
/// `secret://` reference for ONE merchant connection's API key
/// and resolve it per call through the injected resolver.
pub trait WhopProvider: Send + Sync {
    /// Stable provider id (`whop`).
    fn provider_id(&self) -> &'static str;

    fn environment(&self) -> WhopEnvironment;

    /// Prove the API key belongs to the named account with one
    /// authenticated read (the documented webhook list, which
    /// requires `account_id`). Used once at connect time.
    fn verify_account<'a>(&'a self, account_id: &'a str) -> WhopFuture<'a, ()>;

    /// Create one checkout configuration on the merchant's
    /// account and return its hosted purchase URL.
    fn create_checkout<'a>(
        &'a self,
        request: &'a CreateCheckoutRequest,
    ) -> WhopFuture<'a, CreatedCheckout>;

    /// Refund one payment, fully or by `partial_amount_minor`.
    /// `idempotency_key` is sent as Whop's `Idempotency-Key`
    /// header so a retried call cannot refund twice.
    fn refund_payment<'a>(
        &'a self,
        payment_id: &'a str,
        partial_amount_minor: Option<i64>,
        idempotency_key: &'a str,
    ) -> WhopFuture<'a, RefundOutcome>;
}

/// Resolves `secret://` references through the node's secret
/// provider (the on-ramp's `NodeSecretResolver` pattern).
pub struct NodeSecretResolver(pub Arc<dyn SecretProvider>);

impl SecretResolver for NodeSecretResolver {
    fn resolve(&self, reference: &str) -> Option<String> {
        resolve_config_secret(self.0.as_ref(), reference)
            .ok()
            .map(|secret| secret.expose_secret().to_string())
    }
}

/// The runtime the API layer holds: the environment every
/// per-connection client is built with, the resolver, and —
/// when the configuration is unusable — the reason the Whop
/// routes answer 503. Built once at startup from central
/// config; a misconfigured Whop rail degrades to "not
/// configured", it never takes the node down.
pub struct WhopRuntime {
    pub environment: WhopEnvironment,
    pub api_base_url: String,
    pub resolver: Arc<dyn SecretResolver>,
    /// Why no client can be built, when that is the case.
    /// Safe to show to an operator; never a secret value.
    pub unconfigured_reason: Option<String>,
}

/// Build the runtime for node startup. Called once from
/// `main`; kept here so the startup wiring stays one line.
pub fn build_runtime(
    cfg: &crate::config::Config,
    secrets: &Arc<dyn SecretProvider>,
) -> Arc<WhopRuntime> {
    let runtime = WhopRuntime::from_config(cfg, Arc::new(NodeSecretResolver(Arc::clone(secrets))));
    if let Some(reason) = &runtime.unconfigured_reason {
        tracing::warn!(%reason, "whop adapter not configured; the whop routes answer 503");
    }
    Arc::new(runtime)
}

impl WhopRuntime {
    pub fn from_config(cfg: &crate::config::Config, resolver: Arc<dyn SecretResolver>) -> Self {
        let base = cfg
            .whop_api_base_url
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| SANDBOX_API_BASE.to_string());
        let trimmed = base.trim().trim_end_matches('/').to_string();
        if trimmed == PRODUCTION_API_BASE || trimmed.starts_with("https://api.whop.com") {
            return Self {
                environment: WhopEnvironment::Sandbox,
                api_base_url: trimmed,
                resolver,
                unconfigured_reason: Some(
                    "the production Whop host is refused in this build (sandbox only)".to_string(),
                ),
            };
        }
        let environment = if trimmed == SANDBOX_API_BASE {
            WhopEnvironment::Sandbox
        } else {
            WhopEnvironment::TestFixtures
        };
        Self {
            environment,
            api_base_url: trimmed,
            resolver,
            unconfigured_reason: None,
        }
    }

    /// Build the wire client for one merchant connection.
    /// Fails closed when the runtime is unconfigured.
    pub fn client_for(&self, api_key_ref: &str) -> Result<whop_api::WhopApiClient, WhopError> {
        if let Some(reason) = &self.unconfigured_reason {
            return Err(WhopError::Config(reason.clone()));
        }
        whop_api::WhopApiClient::new(
            self.api_base_url.clone(),
            api_key_ref.to_string(),
            Arc::clone(&self.resolver),
            self.environment,
        )
    }
}

/// Convert a fiat minor-unit amount to major units exactly,
/// for the two-decimal currencies the fiat rails issue.
/// Negative amounts are refused; nothing is ever rounded.
#[must_use]
pub fn minor_to_major(amount_minor: i64) -> Option<Decimal> {
    if amount_minor < 0 {
        return None;
    }
    Some(Decimal::new(amount_minor, 2))
}

#[cfg(test)]
mod tests;
