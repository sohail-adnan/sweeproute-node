//! Card on-ramp boundary, feature `card-onramp`, off by default.
//!
//! Card payments run through a licensed provider's hosted page:
//! card data never touches this node, and provider secrets live
//! only in the operator's secret manager — this module receives
//! secret *values* from its caller, holds no defaults and reads no
//! environment itself.
//!
//! The audit defect this fixes: configuration used to accept any
//! secret, including the well-known placeholder values the tests
//! and examples shipped with, so a node configured with a known
//! secret "verified" webhooks that anyone could forge — fail-open.
//! Now configuration itself fails closed:
//! - empty, short, or known-placeholder webhook secrets and API
//!   keys are rejected when the config is built, before any session
//!   or webhook code can run;
//! - webhook signatures are HMAC-SHA256 over the raw payload via
//!   the `hmac`/`sha2` libraries, compared in constant time by
//!   `Mac::verify_slice`;
//! - the environment is sandbox or testnet only — there is no live
//!   variant to select;
//! - a webhook event changes a session only through
//!   [`apply_webhook_event`], which requires the event amount and
//!   currency to match the session exactly and refuses unknown
//!   event types and terminal-state replays. Verification must
//!   happen before this function is called; an unverified payload
//!   must never reach it.
//!
//! Scope, stated plainly: this is the provider boundary (config,
//! signature, session state machine). HTTP routes, database
//! storage and the background worker are deliberately not part of
//! this packet; the earlier lane's versions of those targeted an
//! API surface that no longer exists on `main`.

use std::collections::HashMap;

use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Minimum accepted length for the webhook secret and the API key.
pub const MIN_SECRET_LEN: usize = 16;

/// Known placeholder values that must never be accepted as real
/// secrets. Compared case-insensitively after trimming. These are
/// the exact strings the earlier lane code and its tests used.
const KNOWN_PLACEHOLDER_SECRETS: &[&str] = &[
    "test_secret",
    "test_key",
    "test-secret",
    "test-key",
    "changeme",
    "change-me",
    "secret",
    "password",
    "placeholder",
    "mock",
    "mock-secret",
    "sandbox-secret",
    "your-api-key",
    "your-webhook-secret",
];

fn secret_is_usable(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.len() >= MIN_SECRET_LEN
        && !KNOWN_PLACEHOLDER_SECRETS
            .iter()
            .any(|known| trimmed.eq_ignore_ascii_case(known))
}

/// Provider environment. Sandbox and testnet only: no live
/// environment exists in this type, so live card money cannot be
/// selected by configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    /// Provider sandbox.
    Sandbox,
    /// Provider testnet.
    Testnet,
}

impl Environment {
    /// Stable wire name of the environment.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Testnet => "testnet",
        }
    }

    /// Parse an environment name. Anything other than `sandbox` or
    /// `testnet` — including `live`, `prod` and `mainnet` — is
    /// rejected, never silently mapped to a default.
    ///
    /// # Errors
    /// Returns [`OnrampError::UnknownEnvironment`] for any other
    /// value.
    pub fn parse(raw: &str) -> Result<Self, OnrampError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sandbox" => Ok(Self::Sandbox),
            "testnet" => Ok(Self::Testnet),
            _ => Err(OnrampError::UnknownEnvironment(raw.to_string())),
        }
    }
}

/// Why card-onramp configuration or processing was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnrampError {
    /// A secret was empty, too short, or a known placeholder.
    /// Fail-closed: the provider is not configured at all.
    UnusableSecret(&'static str),
    /// Webhook secret and API key were the same value.
    SecretsMustDiffer,
    /// Provider base URL was not an explicit `https` URL.
    InvalidProviderUrl,
    /// Provider id was empty.
    MissingProviderId,
    /// Environment name was not sandbox or testnet.
    UnknownEnvironment(String),
    /// Webhook event type is not one this boundary handles.
    UnknownEventType(String),
    /// Event amount or currency did not match the session.
    EventSessionMismatch,
    /// Session was already in a terminal state.
    SessionAlreadyTerminal,
    /// Event tried to move a session from a state that cannot
    /// accept it.
    InvalidTransition,
    /// No session exists under the requested id.
    SessionNotFound(String),
    /// A session with this id already exists.
    DuplicateSession(String),
    /// Session amount was not positive or currency was empty.
    InvalidSession,
}

impl std::fmt::Display for OnrampError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnusableSecret(field) => {
                write!(f, "card-onramp {field} is empty, short or a known placeholder; refusing to configure (fail-closed)")
            }
            Self::SecretsMustDiffer => {
                write!(f, "card-onramp webhook secret and API key must differ")
            }
            Self::InvalidProviderUrl => write!(f, "card-onramp provider URL must be an https URL"),
            Self::MissingProviderId => write!(f, "card-onramp provider id is empty"),
            Self::UnknownEnvironment(raw) => write!(f, "unknown card-onramp environment: {raw}"),
            Self::UnknownEventType(raw) => write!(f, "unknown card-onramp event type: {raw}"),
            Self::EventSessionMismatch => write!(
                f,
                "card-onramp event does not match session amount or currency"
            ),
            Self::SessionAlreadyTerminal => write!(f, "card-onramp session already terminal"),
            Self::InvalidTransition => write!(
                f,
                "card-onramp event not allowed from current session state"
            ),
            Self::SessionNotFound(id) => write!(f, "card-onramp session not found: {id}"),
            Self::DuplicateSession(id) => {
                write!(f, "card-onramp session already exists: {id}")
            }
            Self::InvalidSession => {
                write!(
                    f,
                    "card-onramp session amount must be positive with a currency"
                )
            }
        }
    }
}

impl std::error::Error for OnrampError {}

/// Validated provider configuration. Constructible only through
/// [`ProviderConfig::build`], so a value of this type is proof the
/// fail-closed secret checks ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    provider_id: String,
    webhook_secret: String,
    api_key: String,
    provider_base_url: String,
    environment: Environment,
}

impl ProviderConfig {
    /// Build a configuration, rejecting unusable secrets.
    ///
    /// The secrets arrive from the operator's secret manager via
    /// the caller; nothing is read from the environment here and no
    /// default exists for either secret.
    ///
    /// # Errors
    /// Returns [`OnrampError`] for an empty provider id, a
    /// non-https provider URL, an unusable webhook secret or API
    /// key, or identical secret values.
    pub fn build(
        provider_id: &str,
        webhook_secret: &str,
        api_key: &str,
        provider_base_url: &str,
        environment: Environment,
    ) -> Result<Self, OnrampError> {
        if provider_id.trim().is_empty() {
            return Err(OnrampError::MissingProviderId);
        }
        if !provider_base_url.starts_with("https://") || provider_base_url.len() <= 8 {
            return Err(OnrampError::InvalidProviderUrl);
        }
        if !secret_is_usable(webhook_secret) {
            return Err(OnrampError::UnusableSecret("webhook secret"));
        }
        if !secret_is_usable(api_key) {
            return Err(OnrampError::UnusableSecret("API key"));
        }
        if webhook_secret.trim() == api_key.trim() {
            return Err(OnrampError::SecretsMustDiffer);
        }
        Ok(Self {
            provider_id: provider_id.trim().to_string(),
            webhook_secret: webhook_secret.trim().to_string(),
            api_key: api_key.trim().to_string(),
            provider_base_url: provider_base_url.to_string(),
            environment,
        })
    }

    /// Provider identifier, for session records.
    #[must_use]
    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    /// Configured environment (sandbox or testnet only).
    #[must_use]
    pub fn environment(&self) -> Environment {
        self.environment
    }

    /// Provider base URL the adapter would call.
    #[must_use]
    pub fn provider_base_url(&self) -> &str {
        &self.provider_base_url
    }

    /// The `Authorization` header value for provider API calls.
    /// Callers must never log this value.
    #[must_use]
    pub fn authorization_header(&self) -> String {
        format!("Bearer {}", self.api_key)
    }

    /// Verify a provider webhook signature header against the raw
    /// payload. The header is the hex-encoded HMAC-SHA256 of the
    /// payload under the configured webhook secret, compared by the
    /// `hmac` library in constant time. Returns `false` for any
    /// malformed or mismatching header.
    #[must_use]
    pub fn verify_webhook_signature(&self, payload: &[u8], signature_hex: &str) -> bool {
        let Ok(provided) = hex::decode(signature_hex.trim()) else {
            return false;
        };
        let Ok(mut mac) = HmacSha256::new_from_slice(self.webhook_secret.as_bytes()) else {
            return false;
        };
        mac.update(payload);
        mac.verify_slice(&provided).is_ok()
    }
}

/// Session lifecycle. `Completed` and `Failed` are terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    /// Created, awaiting the provider outcome.
    Pending,
    /// Provider reported payment completed and the event matched
    /// the session exactly.
    Completed,
    /// Provider reported payment failed.
    Failed,
    /// A chargeback was recorded against a completed session.
    ChargebackRecorded,
}

impl SessionStatus {
    /// Stable wire name of the status.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::ChargebackRecorded => "chargeback_recorded",
        }
    }

    fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }
}

/// A stored on-ramp session, reduced to what webhook processing
/// needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Session amount in minor units.
    pub amount_cents: i64,
    /// Session currency code.
    pub currency: String,
    /// Current lifecycle state.
    pub status: SessionStatus,
}

/// A provider webhook event, already signature-verified by the
/// caller using [`ProviderConfig::verify_webhook_signature`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookEvent {
    /// Provider event type, for example `payment.completed`.
    pub event_type: String,
    /// Event amount in minor units.
    pub amount_cents: i64,
    /// Event currency code.
    pub currency: String,
}

/// Apply a verified webhook event to a session.
///
/// The event must match the session amount and currency exactly;
/// `payment.completed` and `payment.failed` are accepted only from
/// `Pending`; `chargeback.created` only from `Completed`; every
/// other type is refused. Terminal sessions accept nothing.
///
/// # Errors
/// Returns [`OnrampError`] for a mismatch, an unknown type, a
/// terminal session or an invalid transition.
pub fn apply_webhook_event(
    session: &Session,
    event: &WebhookEvent,
) -> Result<SessionStatus, OnrampError> {
    if session.status.is_terminal() && session.status != SessionStatus::Completed {
        return Err(OnrampError::SessionAlreadyTerminal);
    }
    if event.amount_cents != session.amount_cents || event.currency != session.currency {
        return Err(OnrampError::EventSessionMismatch);
    }
    match (session.status, event.event_type.as_str()) {
        (SessionStatus::Pending, "payment.completed") => Ok(SessionStatus::Completed),
        (SessionStatus::Pending, "payment.failed") => Ok(SessionStatus::Failed),
        (SessionStatus::Completed, "chargeback.created") => Ok(SessionStatus::ChargebackRecorded),
        (_, "payment.completed" | "payment.failed" | "chargeback.created") => {
            Err(OnrampError::InvalidTransition)
        }
        (_, other) => Err(OnrampError::UnknownEventType(other.to_string())),
    }
}

/// In-memory on-ramp store: the validated provider config plus
/// sessions created through the HTTP routes. Nothing is persisted
/// and no card data is ever stored — a session holds only an id,
/// an amount, a currency and a status. The config is present only
/// after [`ProviderConfig::build`] has accepted it, so a stored
/// config is proof the fail-closed secret checks ran.
#[derive(Debug, Default)]
pub struct OnrampStore {
    config: Option<ProviderConfig>,
    sessions: HashMap<String, Session>,
}

impl OnrampStore {
    /// An empty store with no provider configured.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Store a validated provider config, replacing any previous
    /// one. Only reachable with a built [`ProviderConfig`].
    pub fn configure(&mut self, config: ProviderConfig) {
        self.config = Some(config);
    }

    /// The validated provider config, if one was stored.
    #[must_use]
    pub fn config(&self) -> Option<&ProviderConfig> {
        self.config.as_ref()
    }

    /// Create a pending session under a caller-supplied id.
    ///
    /// # Errors
    /// Returns [`OnrampError::DuplicateSession`] if the id is in
    /// use, or [`OnrampError::InvalidSession`] if the amount is
    /// not positive or the currency is empty.
    pub fn create_session(
        &mut self,
        id: &str,
        amount_cents: i64,
        currency: &str,
    ) -> Result<Session, OnrampError> {
        if amount_cents <= 0 || currency.trim().is_empty() {
            return Err(OnrampError::InvalidSession);
        }
        if self.sessions.contains_key(id) {
            return Err(OnrampError::DuplicateSession(id.to_string()));
        }
        let session = Session {
            amount_cents,
            currency: currency.to_string(),
            status: SessionStatus::Pending,
        };
        self.sessions.insert(id.to_string(), session.clone());
        Ok(session)
    }

    /// Look up a session by id.
    ///
    /// # Errors
    /// Returns [`OnrampError::SessionNotFound`] for an unknown id:
    /// a status is never invented.
    pub fn session(&self, id: &str) -> Result<Session, OnrampError> {
        self.sessions
            .get(id)
            .cloned()
            .ok_or_else(|| OnrampError::SessionNotFound(id.to_string()))
    }

    /// Apply a signature-verified webhook event to a stored
    /// session and return the new status.
    ///
    /// # Errors
    /// Returns [`OnrampError::SessionNotFound`] for an unknown id,
    /// or the [`apply_webhook_event`] refusal unchanged.
    pub fn apply_event(
        &mut self,
        id: &str,
        event: &WebhookEvent,
    ) -> Result<SessionStatus, OnrampError> {
        let session = self.session(id)?;
        let status = apply_webhook_event(&session, event)?;
        if let Some(stored) = self.sessions.get_mut(id) {
            stored.status = status;
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD_SECRET: &str = "whsec-live-sandbox-0123456789abcdef";
    const GOOD_KEY: &str = "provider-api-key-0123456789abcdef";

    fn config() -> ProviderConfig {
        ProviderConfig::build(
            "provider-sandbox",
            GOOD_SECRET,
            GOOD_KEY,
            "https://sandbox.provider.example/api/v1",
            Environment::Sandbox,
        )
        .expect("valid config")
    }

    fn sign(secret: &str, payload: &[u8]) -> String {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
        mac.update(payload);
        hex::encode(mac.finalize().into_bytes())
    }

    #[test]
    fn card_config_rejects_known_placeholder_secrets() {
        // Regression: the shipped lane values must fail closed.
        for bad in [
            "test_secret",
            "test_key",
            "TEST_SECRET",
            "changeme",
            "",
            "short",
        ] {
            let result = ProviderConfig::build(
                "provider-sandbox",
                bad,
                GOOD_KEY,
                "https://sandbox.provider.example/api/v1",
                Environment::Sandbox,
            );
            assert_eq!(
                result,
                Err(OnrampError::UnusableSecret("webhook secret")),
                "placeholder webhook secret accepted: {bad:?}"
            );
            let result = ProviderConfig::build(
                "provider-sandbox",
                GOOD_SECRET,
                bad,
                "https://sandbox.provider.example/api/v1",
                Environment::Sandbox,
            );
            assert_eq!(
                result,
                Err(OnrampError::UnusableSecret("API key")),
                "placeholder API key accepted: {bad:?}"
            );
        }
    }

    #[test]
    fn card_config_rejects_same_secret_and_bad_url_and_live_env() {
        assert_eq!(
            ProviderConfig::build(
                "p",
                GOOD_SECRET,
                GOOD_SECRET,
                "https://sandbox.provider.example",
                Environment::Sandbox
            ),
            Err(OnrampError::SecretsMustDiffer)
        );
        assert_eq!(
            ProviderConfig::build(
                "p",
                GOOD_SECRET,
                GOOD_KEY,
                "http://sandbox.provider.example",
                Environment::Sandbox
            ),
            Err(OnrampError::InvalidProviderUrl)
        );
        for live in ["live", "production", "mainnet", ""] {
            assert!(
                Environment::parse(live).is_err(),
                "live env accepted: {live}"
            );
        }
        assert_eq!(Environment::parse("testnet"), Ok(Environment::Testnet));
        assert_eq!(Environment::Testnet.as_str(), "testnet");
    }

    #[test]
    fn card_webhook_signature_valid_and_invalid() {
        let cfg = config();
        let payload = br#"{"id":"evt_1","type":"payment.completed"}"#;
        assert!(cfg
            .authorization_header()
            .starts_with("Bearer provider-api-key-"));
        assert!(cfg.verify_webhook_signature(payload, &sign(GOOD_SECRET, payload)));
        assert!(!cfg.verify_webhook_signature(payload, &sign(GOOD_SECRET, b"other payload")));
        assert!(!cfg.verify_webhook_signature(payload, "not-hex"));
        assert!(!cfg.verify_webhook_signature(payload, ""));
    }

    #[test]
    fn card_store_flow_config_session_and_signed_event() {
        // The route flow at store level: no config means no
        // session can be verified, a built config verifies only
        // its own signatures, and only a verified event moves a
        // stored session.
        let mut store = OnrampStore::new();
        assert!(store.config().is_none());
        store.configure(config());
        let session = store
            .create_session("s1", 10_000, "USD")
            .expect("create session");
        assert_eq!(session.status, SessionStatus::Pending);
        assert_eq!(
            store.create_session("s1", 10_000, "USD"),
            Err(OnrampError::DuplicateSession("s1".to_string()))
        );
        assert_eq!(
            store.create_session("s2", 0, "USD"),
            Err(OnrampError::InvalidSession)
        );
        assert_eq!(
            store.session("missing"),
            Err(OnrampError::SessionNotFound("missing".to_string()))
        );
        let payload = br#"{"id":"evt_1","type":"payment.completed"}"#;
        let stored = store.config().expect("config");
        assert!(stored.verify_webhook_signature(payload, &sign(GOOD_SECRET, payload)));
        assert!(!stored.verify_webhook_signature(payload, &sign(GOOD_SECRET, b"forged")));
        let event = WebhookEvent {
            event_type: "payment.completed".to_string(),
            amount_cents: 10_000,
            currency: "USD".to_string(),
        };
        assert_eq!(
            store.apply_event("s1", &event),
            Ok(SessionStatus::Completed)
        );
        assert_eq!(
            store.session("s1").expect("stored session").status,
            SessionStatus::Completed
        );
        assert_eq!(SessionStatus::Completed.as_str(), "completed");
    }

    #[test]
    fn card_event_transitions_and_mismatch() {
        let pending = Session {
            amount_cents: 10_000,
            currency: "USD".to_string(),
            status: SessionStatus::Pending,
        };
        let completed_event = WebhookEvent {
            event_type: "payment.completed".to_string(),
            amount_cents: 10_000,
            currency: "USD".to_string(),
        };
        assert_eq!(
            apply_webhook_event(&pending, &completed_event),
            Ok(SessionStatus::Completed)
        );
        // Amount mismatch: even a "completed" event must not move
        // the session.
        let mismatched = WebhookEvent {
            amount_cents: 9_999,
            ..completed_event.clone()
        };
        assert_eq!(
            apply_webhook_event(&pending, &mismatched),
            Err(OnrampError::EventSessionMismatch)
        );
        let unknown = WebhookEvent {
            event_type: "payment.refunded".to_string(),
            ..completed_event.clone()
        };
        assert!(matches!(
            apply_webhook_event(&pending, &unknown),
            Err(OnrampError::UnknownEventType(_))
        ));
        // Terminal replay: a failed session accepts nothing more.
        let failed = Session {
            status: SessionStatus::Failed,
            ..pending.clone()
        };
        assert_eq!(
            apply_webhook_event(&failed, &completed_event),
            Err(OnrampError::SessionAlreadyTerminal)
        );
        // Chargeback only from completed.
        let completed = Session {
            status: SessionStatus::Completed,
            ..pending
        };
        let chargeback = WebhookEvent {
            event_type: "chargeback.created".to_string(),
            ..completed_event
        };
        assert_eq!(
            apply_webhook_event(&completed, &chargeback),
            Ok(SessionStatus::ChargebackRecorded)
        );
    }
}
