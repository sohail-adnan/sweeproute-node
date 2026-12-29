//! Gmail bank-alert detection channel (feature `fiat-gmail`,
//! off by default): the pure boundary for connecting a
//! merchant's or the operator's own Gmail mailbox and matching
//! bank alert emails to open fiat invoices.
//!
//! The design rules (DETECTION-CHANNELS-DESIGN.md) bind every
//! packet in this module:
//! - Detection is not confirmation. An alert produces a match
//!   candidate that enters the existing fiat confirmation
//!   path; it never invents a new way to close an invoice, and
//!   its ledger label is `bank alert match`, never a claim of
//!   bank proof.
//! - Access is OAuth consent only, with the single read-only
//!   scope `gmail.readonly`. The node never sees a Google
//!   password; there is no app-password flow. Token values
//!   live only in the secret provider; the database holds
//!   references and fingerprints.
//! - Polling is restricted: allowlisted senders and a history
//!   watermark window only. The full mailbox is never read,
//!   listed or stored, and mail content is never sent to any
//!   third party or AI service. Alert bodies are not stored;
//!   only extracted match fields and the Gmail message id
//!   survive a poll.
//! - A signal that cannot be verified is recorded as rejected
//!   with its reason and confirms nothing. Fail closed.
//!
//! Library choices (library-first, recorded in the packet
//! reports): the OAuth 2.0 flow is the `oauth2` library; the
//! Gmail API is the node's HTTP client plus `serde` models
//! behind a `MailAlertSource` trait (it lands with the
//! polling packet), in the same trait-plus-adapter shape as
//! the exchange adapter; message parsing is `mail-parser`
//! and Authentication-Results parsing is `email-headers`
//! (both land with the polling packet).

pub mod client;
pub mod extract;
pub mod matcher;
pub mod oauth;
pub mod poller;
pub mod trust;

/// The one and only scope this channel ever requests:
/// read-only mail access. No send scope, no full-account
/// scope, no Drive, no contacts.
pub const GMAIL_READONLY_SCOPE: &str = "https://www.googleapis.com/auth/gmail.readonly";

/// Production Gmail API base. The app config may override it
/// for tests; production has no other correct value.
pub const GMAIL_API_BASE_DEFAULT: &str = "https://gmail.googleapis.com";

/// The operator's Gmail app configuration, built once at
/// startup from the central config (`crate::config`). Holds
/// the OAuth client secret REFERENCE only; the value is
/// resolved per call through the secret provider, so rotation
/// needs no restart.
#[derive(Debug, Clone)]
pub struct GmailAppConfig {
    pub client_id: String,
    pub client_secret_ref: String,
    pub redirect_uri: String,
    /// Gmail API base override for tests. Unset means
    /// [`GMAIL_API_BASE_DEFAULT`].
    pub api_base_url: Option<String>,
    /// OAuth token-endpoint base override for tests. Unset
    /// means Google's production token endpoint.
    pub token_base_url: Option<String>,
}

impl GmailAppConfig {
    /// Build the app config from the central config: present
    /// only when the client id, the client secret reference
    /// and the redirect URI are all configured. The token
    /// endpoint override stays unset outside tests.
    #[must_use]
    pub fn from_config(cfg: &crate::config::Config) -> Option<Self> {
        match (
            cfg.gmail_oauth_client_id.clone(),
            cfg.gmail_oauth_client_secret_ref.clone(),
            cfg.gmail_oauth_redirect_uri.clone(),
        ) {
            (Some(client_id), Some(client_secret_ref), Some(redirect_uri)) => Some(Self {
                client_id,
                client_secret_ref,
                redirect_uri,
                api_base_url: cfg.gmail_api_base_url.clone(),
                token_base_url: None,
            }),
            _ => None,
        }
    }

    /// The Gmail API base in force.
    #[must_use]
    pub fn api_base(&self) -> &str {
        self.api_base_url
            .as_deref()
            .unwrap_or(GMAIL_API_BASE_DEFAULT)
    }
}

/// One OAuth token grant, as returned by Google's token
/// endpoint. Values are credentials: callers pass them
/// straight to the secret provider and never log, return or
/// persist them anywhere else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenGrant {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Access-token lifetime in seconds, when Google reported
    /// one.
    pub expires_in: Option<u64>,
    /// The granted scope string, echoed by Google.
    pub scope: String,
}

/// Why a Gmail channel operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GmailError {
    /// The operator's app configuration is unusable (bad
    /// endpoint URL, bad redirect URI).
    InvalidConfig(String),
    /// The token endpoint refused the grant or answered with
    /// an error payload.
    GrantRefused(String),
    /// The Gmail API answered with a non-success status.
    ApiStatus(u16),
    /// The transport to Google failed.
    Transport(String),
    /// A response body did not have the documented shape.
    BadResponse(String),
}

impl std::fmt::Display for GmailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(why) => write!(f, "gmail app configuration invalid: {why}"),
            Self::GrantRefused(why) => write!(f, "gmail token grant refused: {why}"),
            Self::ApiStatus(status) => write!(f, "gmail api answered status {status}"),
            Self::Transport(why) => write!(f, "gmail transport failed: {why}"),
            Self::BadResponse(why) => write!(f, "gmail response malformed: {why}"),
        }
    }
}

impl std::error::Error for GmailError {}
