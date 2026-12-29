//! TLS/ACME boundary (feature `tls-acme`, off by default: no ACME
//! or rustls code and no extra dependency in a default build).
//!
//! Real wiring, no stubs: account creation and certificate
//! issuance go through the `instant-acme` client (account builder,
//! order, HTTP-01 challenge, finalise, certificate poll), and the
//! rustls server config is built from PEM bytes parsed with the
//! maintained `rustls-pki-types` PEM reader. This module never touches disk,
//! environment or clock itself: callers load PEM bytes and account
//! credentials from the secret manager and pass them in, and the
//! production opt-in arrives as a plain boolean. That keeps every
//! side effect in declared adapters elsewhere.
//!
//! Secret handling: an ACME account key exists only inside the
//! opaque credentials blob returned by the client. This module
//! stores a secret reference (for example `secret://file/acme`)
//! plus the account URL, never key bytes, and the credentials and
//! issued-key wrappers redact their `Debug` output. The caller
//! persists the credentials blob through the secret manager under
//! that reference.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, RwLock};

use instant_acme::{
    Account, AccountCredentials, ChallengeType, Identifier, NewAccount, NewOrder, RetryPolicy,
};
use rustls::ServerConfig;

/// Default staging CA directory URL.
pub const STAGING_CA_URL: &str = "https://acme-staging-v02.api.letsencrypt.org/directory";

/// Production CA directory URL.
pub const PRODUCTION_CA_URL: &str = "https://acme-v02.api.letsencrypt.org/directory";

/// Days before expiry at which renewal should start.
pub const RENEWAL_MARGIN_DAYS: u64 = 30;

const SECS_PER_DAY: u64 = 86_400;

/// Why a TLS/ACME operation was refused or failed. Every variant
/// is a refusal: no partial certificate is ever returned.
#[derive(Debug)]
pub enum TlsAcmeError {
    /// The ACME client reported an error.
    Acme(instant_acme::Error),
    /// A domain is not in the allowlist.
    InvalidDomain(String),
    /// Certificate or key bytes could not be parsed or used.
    InvalidMaterial(String),
    /// Production CA was requested without the explicit opt-in.
    ProductionNotEnabled,
    /// The CA offered no HTTP-01 challenge for an authorization.
    NoHttpChallenge(String),
    /// The order did not reach the expected state.
    OrderNotReady(String),
    /// Stored account credentials could not be decoded.
    BadCredentials(String),
}

impl fmt::Display for TlsAcmeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Acme(e) => write!(f, "ACME error: {e}"),
            Self::InvalidDomain(d) => write!(f, "domain not in allowlist: {d}"),
            Self::InvalidMaterial(m) => write!(f, "invalid TLS material: {m}"),
            Self::ProductionNotEnabled => {
                f.write_str("production CA requires the explicit production opt-in")
            }
            Self::NoHttpChallenge(d) => write!(f, "no HTTP-01 challenge offered for {d}"),
            Self::OrderNotReady(s) => write!(f, "ACME order not ready: {s}"),
            Self::BadCredentials(m) => write!(f, "bad account credentials: {m}"),
        }
    }
}

impl std::error::Error for TlsAcmeError {}

impl From<instant_acme::Error> for TlsAcmeError {
    fn from(e: instant_acme::Error) -> Self {
        Self::Acme(e)
    }
}

/// Opaque ACME account credentials (contains the account private
/// key). `Debug` is redacted; the only way out is
/// [`AcmeCredentialsBlob::expose_for_secret_store`], which the
/// caller uses once to persist the blob in the secret manager.
pub struct AcmeCredentialsBlob(String);

impl AcmeCredentialsBlob {
    /// Wrap a serialised credentials blob loaded from the secret
    /// manager.
    #[must_use]
    pub fn from_secret_store(serialised: String) -> Self {
        Self(serialised)
    }

    /// Reveal the serialised blob so the caller can store it in
    /// the secret manager. Never log the returned value.
    #[must_use]
    pub fn expose_for_secret_store(&self) -> &str {
        &self.0
    }

    fn decode(&self) -> Result<AccountCredentials, TlsAcmeError> {
        serde_json::from_str(&self.0).map_err(|e| TlsAcmeError::BadCredentials(e.to_string()))
    }
}

impl fmt::Debug for AcmeCredentialsBlob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AcmeCredentialsBlob(<REDACTED>)")
    }
}

/// An issued certificate key pair. The private key PEM is wrapped
/// so it can never leak through `Debug`; the caller stores it via
/// the secret manager immediately.
pub struct IssuedCertificate {
    /// Certificate chain in PEM form.
    pub certificate_pem: String,
    /// Certificate private key in PEM form (redacted in `Debug`).
    pub private_key_pem: AcmeCredentialsBlob,
}

impl fmt::Debug for IssuedCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IssuedCertificate")
            .field("certificate_pem", &self.certificate_pem)
            .field("private_key_pem", &"<REDACTED>")
            .finish()
    }
}

/// Persistable account state: identifiers and a secret reference
/// only. There is deliberately no key material in this struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcmeAccountState {
    /// Account URL assigned by the CA.
    pub account_url: String,
    /// Secret-manager reference holding the credentials blob.
    pub credentials_secret_ref: String,
    /// Contact URIs registered with the CA.
    pub contacts: Vec<String>,
}

/// Exact-match domain allowlist; wildcards only when explicitly
/// enabled at construction.
#[derive(Clone, Debug)]
pub struct DomainAllowlist {
    domains: HashSet<String>,
    allow_wildcards: bool,
}

impl DomainAllowlist {
    /// Allowlist with exact matches only.
    #[must_use]
    pub fn new(domains: Vec<String>) -> Self {
        Self {
            domains: domains.into_iter().collect(),
            allow_wildcards: false,
        }
    }

    /// Allowlist that also honours `*.example.com` style entries.
    #[must_use]
    pub fn with_wildcards(domains: Vec<String>) -> Self {
        Self {
            domains: domains.into_iter().collect(),
            allow_wildcards: true,
        }
    }

    /// True when `domain` is allowed.
    #[must_use]
    pub fn is_allowed(&self, domain: &str) -> bool {
        if self.domains.contains(domain) {
            return true;
        }
        if !self.allow_wildcards {
            return false;
        }
        self.domains.iter().any(|allowed| {
            allowed
                .strip_prefix("*.")
                .is_some_and(|suffix| domain.ends_with(&format!(".{suffix}")))
        })
    }
}

/// TLS/ACME configuration. Pure data: the production opt-in is a
/// boolean supplied by the caller, which reads its own config.
#[derive(Clone, Debug)]
pub struct TlsConfig {
    /// ACME directory URL (staging or production).
    pub ca_url: String,
    /// Domains that may be issued certificates.
    pub domains: DomainAllowlist,
    /// Fail closed on expired or loosely-permissioned material.
    pub strict_mode: bool,
}

impl TlsConfig {
    /// Staging configuration for testnet use.
    #[must_use]
    pub fn new_testnet(domains: Vec<String>) -> Self {
        Self {
            ca_url: STAGING_CA_URL.to_string(),
            domains: DomainAllowlist::new(domains),
            strict_mode: false,
        }
    }

    /// Production configuration; refused unless `production_opt_in`
    /// is true.
    pub fn new_production(
        domains: Vec<String>,
        production_opt_in: bool,
    ) -> Result<Self, TlsAcmeError> {
        if !production_opt_in {
            return Err(TlsAcmeError::ProductionNotEnabled);
        }
        Ok(Self {
            ca_url: PRODUCTION_CA_URL.to_string(),
            domains: DomainAllowlist::new(domains),
            strict_mode: true,
        })
    }

    /// Refuse a domain that is not in the allowlist.
    pub fn validate_domain(&self, domain: &str) -> Result<(), TlsAcmeError> {
        if self.domains.is_allowed(domain) {
            Ok(())
        } else {
            Err(TlsAcmeError::InvalidDomain(domain.to_string()))
        }
    }
}

/// True when a certificate expiring at `expiry_unix` should be
/// renewed at `now_unix` (inside the renewal margin).
#[must_use]
pub fn renewal_due(now_unix: u64, expiry_unix: u64) -> bool {
    expiry_unix <= now_unix.saturating_add(RENEWAL_MARGIN_DAYS * SECS_PER_DAY)
}

/// Token store for HTTP-01 challenge responses. The HTTP layer
/// (a declared adapter elsewhere) serves `token -> response` at
/// the well-known challenge path; this type is only the map.
#[derive(Clone, Default)]
pub struct ChallengeRoute {
    tokens: Arc<RwLock<HashMap<String, String>>>,
}

impl ChallengeRoute {
    /// An empty challenge store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register the response body for a challenge token.
    pub fn register_token(&self, token: String, response: String) {
        if let Ok(mut tokens) = self.tokens.write() {
            tokens.insert(token, response);
        }
    }

    /// The response registered for `token`, if any.
    #[must_use]
    pub fn token_response(&self, token: &str) -> Option<String> {
        self.tokens.read().ok()?.get(token).cloned()
    }
}

/// Create a real ACME account at the configured CA. Returns the
/// live account plus the opaque credentials blob the caller must
/// persist through the secret manager.
pub async fn create_account(
    config: &TlsConfig,
    contacts: &[String],
) -> Result<(Account, AcmeCredentialsBlob), TlsAcmeError> {
    let contact_refs: Vec<&str> = contacts.iter().map(String::as_str).collect();
    let new_account = NewAccount {
        contact: &contact_refs,
        terms_of_service_agreed: true,
        only_return_existing: false,
    };
    let (account, credentials) = Account::builder()?
        .create(&new_account, config.ca_url.clone(), None)
        .await?;
    let serialised = serde_json::to_string(&credentials)
        .map_err(|e| TlsAcmeError::BadCredentials(e.to_string()))?;
    Ok((account, AcmeCredentialsBlob(serialised)))
}

/// Restore a live ACME account from credentials previously loaded
/// from the secret manager.
pub async fn account_from_credentials(blob: &AcmeCredentialsBlob) -> Result<Account, TlsAcmeError> {
    let account = Account::builder()?.from_credentials(blob.decode()?).await?;
    Ok(account)
}

/// Issue a certificate for `domains` over HTTP-01: create the
/// order, publish every challenge response into `challenges`,
/// mark each challenge ready, wait for the order, finalise and
/// download the certificate chain. Any failure refuses the whole
/// issuance; no partial result is returned.
pub async fn request_certificate(
    account: &Account,
    config: &TlsConfig,
    domains: &[String],
    challenges: &ChallengeRoute,
) -> Result<IssuedCertificate, TlsAcmeError> {
    for domain in domains {
        config.validate_domain(domain)?;
    }
    let identifiers: Vec<Identifier> = domains.iter().map(|d| Identifier::Dns(d.clone())).collect();
    let mut order = account.new_order(&NewOrder::new(&identifiers)).await?;

    let mut authorizations = order.authorizations();
    while let Some(result) = authorizations.next().await {
        let mut auth = result?;
        let auth_url = auth.url().to_string();
        let mut challenge = auth
            .challenge(ChallengeType::Http01)
            .ok_or_else(|| TlsAcmeError::NoHttpChallenge(auth_url))?;
        let response = challenge.key_authorization().as_str().to_string();
        challenges.register_token(challenge.token.clone(), response);
        challenge.set_ready().await?;
    }

    let retries = RetryPolicy::new();
    let status = order.poll_ready(&retries).await?;
    if status != instant_acme::OrderStatus::Ready {
        return Err(TlsAcmeError::OrderNotReady(format!("{status:?}")));
    }
    let private_key_pem = order.finalize().await?;
    let certificate_pem = order.poll_certificate(&retries).await?;
    Ok(IssuedCertificate {
        certificate_pem,
        private_key_pem: AcmeCredentialsBlob(private_key_pem),
    })
}

/// Build a rustls server config from PEM bytes supplied by the
/// caller (loaded from owner-only files or the secret manager by
/// a declared adapter). Parsing is the library's; a missing or
/// mismatched key is refused.
#[allow(deprecated)] // rustls 0.23 builder() picks the installed provider; the provider-explicit form is a separate migration.
pub fn build_server_config(
    cert_pem: &[u8],
    key_pem: &[u8],
) -> Result<Arc<ServerConfig>, TlsAcmeError> {
    use rustls::pki_types::pem::PemObject;
    let cert_chain: Vec<rustls::pki_types::CertificateDer<'static>> =
        rustls::pki_types::CertificateDer::pem_slice_iter(cert_pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| TlsAcmeError::InvalidMaterial(format!("cert parsing: {e}")))?;
    if cert_chain.is_empty() {
        return Err(TlsAcmeError::InvalidMaterial(
            "no certificates in PEM input".to_string(),
        ));
    }
    let key_der = rustls::pki_types::PrivateKeyDer::from_pem_slice(key_pem)
        .map_err(|e| TlsAcmeError::InvalidMaterial(format!("key parsing: {e}")))?;
    let config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(cert_chain, key_der)
        .map_err(|e| TlsAcmeError::InvalidMaterial(format!("server config: {e}")))?;
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests;
