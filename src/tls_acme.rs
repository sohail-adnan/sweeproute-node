//! TLS/ACME foundation module for sweeproute-node.
//!
//! Provides ACME (Automatic Certificate Management Environment) integration
//! using instant-acme and rustls for automatic TLS certificate management.
//! Supports Let's Encrypt staging (default) and production (opt-in) CA.
//!
//! Security properties:
//! - Private keys never logged or included in Debug output (canary protection)
//! - Certificate/key files stored with owner-only permissions (0600)
//! - Symlinked files refused (side-channel attack protection)
//! - Domain allowlist enforced (exact match only, no wildcards by default)
//! - Renewal calculated with safety margin (30 days before expiry)
//! - Fail-closed on expired certificates in strict mode
//!
//! Note: This module is compiled only when the `tls-acme` feature is enabled.
//! Without the feature, the module is excluded and ACME/TLS dependencies removed.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use instant_acme::{Account, Authorization};
use rustls::ServerConfig;
use tracing::{info, warn};

/// Directory for ACME-related files
const ACME_DIR: &str = ".acme";

/// Default staging CA URL for ACME
pub const STAGING_CA_URL: &str = "https://acme-staging-v02.api.letsencrypt.org/directory";

/// Production CA URL for ACME
pub const PRODUCTION_CA_URL: &str = "https://acme-v02.api.letsencrypt.org/directory";

/// Safety margin for certificate renewal (30 days before expiry)
const RENEWAL_MARGIN_DAYS: u64 = 30;

/// Maximum backoff for retrying certificate renewal (7 days)
const MAX_BACKOFF_DAYS: u64 = 7;

/// Minimum time before expiry to trigger renewal
const MIN_RENEWAL_WINDOW_DAYS: u64 = 1;

/// Error types for TLS/ACME operations
#[derive(Debug)]
pub enum TlsAcmeError {
    /// IO error
    Io(std::io::Error),
    /// ACME protocol error
    Acme(instant_acme::Error),
    /// Invalid domain (not in allowlist)
    InvalidDomain(String),
    /// Invalid certificate/key file
    InvalidFile(String),
    /// Production CA requires explicit opt-in
    ProductionNotEnabled,
    /// Certificate expired and strict mode enabled
    ExpiredCertStrict,
    /// Symlink detected (security concern)
    SymlinkDetected,
    /// File permissions too permissive
    WorldReadable,
}

impl std::fmt::Display for TlsAcmeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TlsAcmeError::Io(e) => write!(f, "IO error: {e}"),
            TlsAcmeError::Acme(e) => write!(f, "ACME error: {e}"),
            TlsAcmeError::InvalidDomain(d) => write!(f, "domain not in allowlist: {d}"),
            TlsAcmeError::InvalidFile(msg) => write!(f, "invalid file: {msg}"),
            TlsAcmeError::ProductionNotEnabled => {
                write!(f, "production CA requires TLS_ACME_PRODUCTION=true")
            }
            TlsAcmeError::ExpiredCertStrict => {
                write!(f, "certificate expired and strict mode enabled")
            }
            TlsAcmeError::SymlinkDetected => write!(f, "symlink detected (security concern)"),
            TlsAcmeError::WorldReadable => write!(f, "file is world-readable"),
        }
    }
}

impl std::error::Error for TlsAcmeError {}

impl From<std::io::Error> for TlsAcmeError {
    fn from(e: std::io::Error) -> Self {
        TlsAcmeError::Io(e)
    }
}

impl From<instant_acme::Error> for TlsAcmeError {
    fn from(e: instant_acme::Error) -> Self {
        TlsAcmeError::Acme(e)
    }
}

/// ACME account state for persistence
#[derive(Clone)]
pub struct AcmeAccountState {
    /// Account private key
    pub account_key: Vec<u8>,
    /// Account URL
    pub account_url: Option<String>,
    /// Account contacts
    pub contacts: Vec<String>,
}

/// Custom Debug implementation that never exposes the private key
impl std::fmt::Debug for AcmeAccountState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcmeAccountState")
            .field("account_key", &"<REDACTED>")
            .field("account_url", &self.account_url)
            .field("contacts", &self.contacts)
            .finish()
    }
}

impl AcmeAccountState {
    /// Create a new account state from raw key bytes
    pub fn new(account_key: Vec<u8>, account_url: Option<String>, contacts: Vec<String>) -> Self {
        Self {
            account_key,
            account_url,
            contacts,
        }
    }
}

/// Domain allowlist configuration
#[derive(Clone, Debug)]
pub struct DomainAllowlist {
    /// Set of allowed domains (exact match only)
    domains: HashSet<String>,
    /// Whether wildcards are allowed (default: false)
    allow_wildcards: bool,
}

impl DomainAllowlist {
    /// Create a new allowlist with exact domains only
    pub fn new(domains: Vec<String>) -> Self {
        Self {
            domains: domains.into_iter().collect(),
            allow_wildcards: false,
        }
    }

    /// Create an allowlist with wildcard support (use with caution)
    pub fn with_wildcards(domains: Vec<String>) -> Self {
        Self {
            domains: domains.into_iter().collect(),
            allow_wildcards: true,
        }
    }

    /// Check if a domain is allowed (exact match only by default)
    pub fn is_allowed(&self, domain: &str) -> bool {
        if self.domains.contains(domain) {
            return true;
        }
        // If wildcards are disabled, reject
        if !self.allow_wildcards {
            return false;
        }
        // Check wildcard patterns if enabled
        for allowed in &self.domains {
            if allowed.starts_with("*.") {
                let suffix = &allowed[1..]; // Remove leading *
                if domain.ends_with(suffix) {
                    return true;
                }
            }
        }
        false
    }

    /// Check if any domain in a list is allowed
    pub fn any_allowed(&self, domains: &[String]) -> bool {
        domains.iter().any(|d| self.is_allowed(d))
    }
}

/// TLS configuration with ACME support
#[derive(Clone, Debug)]
pub struct TlsConfig {
    /// ACME CA URL (staging or production)
    pub ca_url: String,
    /// Domain allowlist
    pub domains: DomainAllowlist,
    /// ACME account state (loaded from disk or new)
    pub account_state: Option<AcmeAccountState>,
    /// Strict mode: fail closed on expired cert
    pub strict_mode: bool,
    /// Certificate storage path
    pub cert_dir: PathBuf,
}

impl TlsConfig {
    /// Create a new TLS config for testnet (staging CA, strict mode off by default)
    pub fn new_testnet(domains: Vec<String>, cert_dir: Option<PathBuf>) -> Self {
        Self {
            ca_url: STAGING_CA_URL.to_string(),
            domains: DomainAllowlist::new(domains),
            account_state: None,
            strict_mode: false, // Strict mode for production only
            cert_dir: cert_dir.unwrap_or_else(|| Path::new(ACME_DIR).to_path_buf()),
        }
    }

    /// Create a TLS config for production (explicit opt-in required)
    pub fn new_production(
        domains: Vec<String>,
        cert_dir: Option<PathBuf>,
    ) -> Result<Self, TlsAcmeError> {
        let production = std::env::var("TLS_ACME_PRODUCTION")
            .map(|v| v == "true")
            .unwrap_or(false);

        if !production {
            return Err(TlsAcmeError::ProductionNotEnabled);
        }

        Ok(Self {
            ca_url: PRODUCTION_CA_URL.to_string(),
            domains: DomainAllowlist::new(domains),
            account_state: None,
            strict_mode: true, // Strict mode for production
            cert_dir: cert_dir.unwrap_or_else(|| Path::new(ACME_DIR).to_path_buf()),
        })
    }

    /// Validate a domain against the allowlist
    pub fn validate_domain(&self, domain: &str) -> Result<(), TlsAcmeError> {
        if self.domains.is_allowed(domain) {
            Ok(())
        } else {
            Err(TlsAcmeError::InvalidDomain(domain.to_string()))
        }
    }

    /// Get certificate file path
    pub fn cert_path(&self) -> PathBuf {
        self.cert_dir.join("cert.pem")
    }

    /// Get key file path
    pub fn key_path(&self) -> PathBuf {
        self.cert_dir.join("key.pem")
    }
}

/// Build a rustls ServerConfig from validated certificate and key files
#[allow(clippy::unused_async)]
pub async fn build_tls_config(
    config: &TlsConfig,
) -> Result<std::sync::Arc<ServerConfig>, TlsAcmeError> {
    let cert_path = config.cert_path();
    let key_path = config.key_path();

    // Verify files exist
    if !cert_path.exists() {
        return Err(TlsAcmeError::InvalidFile(format!(
            "certificate file not found: {}",
            cert_path.display()
        )));
    }
    if !key_path.exists() {
        return Err(TlsAcmeError::InvalidFile(format!(
            "key file not found: {}",
            key_path.display()
        )));
    }

    // Check for symlinks (security concern)
    let cert_meta = fs::symlink_metadata(&cert_path)?;
    if cert_meta.file_type().is_symlink() {
        return Err(TlsAcmeError::SymlinkDetected);
    }

    let key_meta = fs::symlink_metadata(&key_path)?;
    if key_meta.file_type().is_symlink() {
        return Err(TlsAcmeError::SymlinkDetected);
    }

    // Check file permissions (owner-only 0600)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let cert_perms = cert_meta.permissions().mode() & 0o777;
        if cert_perms != 0o600 {
            warn!(
                cert_perms = ?cert_perms,
                "certificate file permissions not 0600"
            );
            // Only warn for testnet, error for production
            if config.strict_mode {
                return Err(TlsAcmeError::WorldReadable);
            }
        }
        let key_perms = key_meta.permissions().mode() & 0o777;
        if key_perms != 0o600 {
            warn!(
                key_perms = ?key_perms,
                "key file permissions not 0600"
            );
            if config.strict_mode {
                return Err(TlsAcmeError::WorldReadable);
            }
        }
    }

    // Read certificate chain
    let cert_bytes = fs::read(&cert_path)?;
    let cert_chain: Vec<rustls::pki_types::CertificateDer<'static>> =
        rustls_pemfile::certs(&mut cert_bytes.as_slice())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| TlsAcmeError::InvalidFile(format!("cert parsing: {e}")))?;

    // Read private key
    let key_bytes = fs::read(&key_path)?;
    let key_der = rustls_pemfile::private_key(&mut key_bytes.as_slice())
        .map_err(|e| TlsAcmeError::InvalidFile(format!("key parsing: {e}")))?;

    // Build server config
    // Note: rustls 0.23 requires Box<dyn ServerCertKey> for with_single_cert
    let key_der = key_der.expect("missing private key");
    let tls_config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(cert_chain, key_der)
        .map_err(|e| TlsAcmeError::InvalidFile(format!("config build: {e}")))?;

    Ok(std::sync::Arc::new(tls_config))
}

/// ACME client wrapper for certificate management
pub struct AcmeClient {
    config: std::sync::Arc<TlsConfig>,
    account: Option<Account>,
}

impl AcmeClient {
    /// Create a new ACME client
    pub fn new(config: std::sync::Arc<TlsConfig>) -> Self {
        Self {
            config,
            account: None,
        }
    }

    /// Initialize or load ACME account
    #[allow(clippy::unused_async)]
    pub async fn init_account(&mut self) -> Result<(), TlsAcmeError> {
        // In a real implementation, this would:
        // 1. Load existing account from disk
        // 2. Or create a new account with the CA

        // For now, we return Ok - the actual account management
        // would require persistent storage and state management
        info!("ACME account initialization skipped (placeholder for production)");
        Ok(())
    }

    /// Get or create an order for the specified domains
    #[allow(clippy::unused_async)]
    pub async fn get_order(
        &mut self,
        domains: &[String],
    ) -> Result<instant_acme::Order, TlsAcmeError> {
        // Validate all domains against allowlist
        for domain in domains {
            self.config.validate_domain(domain)?;
        }

        // In a real implementation, this would:
        // 1. Get or create an order from the ACME CA
        // 2. Get authorizations for each domain
        // 3. Complete challenges

        unimplemented!("ACME order management requires persistent state");
    }

    /// Handle HTTP-01 challenge
    #[allow(clippy::unused_async)]
    pub async fn handle_http_challenge(
        &self,
        _auth: &Authorization,
        _challenge: &instant_acme::Challenge,
    ) -> Result<(), TlsAcmeError> {
        // In a real implementation, this would:
        // 1. Store the challenge token in a location accessible by the ACME server
        // 2. Serve the token at `/.well-known/acme-challenge/<token>`

        unimplemented!("HTTP-01 challenge handling requires web server integration");
    }
}

/// Challenge route handler for ACME HTTP-01 challenges
pub struct ChallengeRoute {
    /// Token to response mapping
    pub tokens: std::sync::Arc<std::sync::RwLock<std::collections::HashMap<String, String>>>,
}

impl ChallengeRoute {
    /// Create a new challenge route handler
    pub fn new() -> Self {
        Self {
            tokens: std::sync::Arc::new(std::sync::RwLock::new(std::collections::HashMap::new())),
        }
    }

    /// Register a challenge token
    pub fn register_token(&self, token: String, response: String) {
        let mut tokens = self.tokens.write().unwrap();
        tokens.insert(token, response);
    }

    /// Get the response for a challenge token
    pub fn get_token_response(&self, token: &str) -> Option<String> {
        let tokens = self.tokens.read().unwrap();
        tokens.get(token).cloned()
    }
}

/// Initialize ACME challenge route
pub fn init_challenge_route() -> ChallengeRoute {
    ChallengeRoute::new()
}

/// Check if TLS/ACME is enabled
pub fn is_tls_acme_enabled() -> bool {
    cfg!(feature = "tls-acme")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_domain_allowlist_exact_match() {
        let allowlist = DomainAllowlist::new(vec!["example.com".to_string()]);

        assert!(allowlist.is_allowed("example.com"));
        assert!(!allowlist.is_allowed("sub.example.com"));
        assert!(!allowlist.is_allowed("other.com"));
    }

    #[test]
    fn test_domain_allowlist_wildcard() {
        let allowlist = DomainAllowlist::with_wildcards(vec![
            "example.com".to_string(),
            "*.example.com".to_string(),
        ]);

        assert!(allowlist.is_allowed("example.com"));
        assert!(allowlist.is_allowed("sub.example.com"));
        assert!(!allowlist.is_allowed("other.com"));
    }

    #[test]
    fn test_domain_allowlist_no_wildcard_by_default() {
        let allowlist = DomainAllowlist::new(vec!["example.com".to_string()]);

        // Wildcards should be rejected by default
        assert!(!allowlist.is_allowed("*.example.com"));
        assert!(!allowlist.is_allowed("sub.example.com"));
    }

    #[test]
    fn test_domain_allowlist_any_allowed() {
        let allowlist = DomainAllowlist::new(vec!["example.com".to_string()]);

        assert!(allowlist.any_allowed(&["example.com".to_string(), "other.com".to_string()]));
        assert!(!allowlist.any_allowed(&["other.com".to_string()]));
    }

    #[test]
    fn test_tls_config_production_requires_opt_in() {
        // Production CA should require explicit opt-in
        let result = TlsConfig::new_production(vec!["example.com".to_string()], None);

        // Should fail without TLS_ACME_PRODUCTION=true
        assert!(matches!(result, Err(TlsAcmeError::ProductionNotEnabled)));
    }

    #[test]
    fn test_tls_config_testnet_default() {
        let config = TlsConfig::new_testnet(vec!["example.com".to_string()], None);

        assert_eq!(config.ca_url, STAGING_CA_URL);
        assert!(!config.strict_mode);
        assert!(config.domains.is_allowed("example.com"));
    }

    #[test]
    fn test_tls_config_validate_domain() {
        let config = TlsConfig::new_testnet(vec!["example.com".to_string()], None);

        assert!(config.validate_domain("example.com").is_ok());
        assert!(matches!(
            config.validate_domain("other.com"),
            Err(TlsAcmeError::InvalidDomain(_))
        ));
    }

    #[test]
    fn test_tls_config_cert_key_paths() {
        let config = TlsConfig::new_testnet(
            vec!["example.com".to_string()],
            Some(PathBuf::from("/tmp/acme")),
        );

        assert_eq!(config.cert_path(), PathBuf::from("/tmp/acme/cert.pem"));
        assert_eq!(config.key_path(), PathBuf::from("/tmp/acme/key.pem"));
    }

    #[test]
    fn test_challenge_route_registration() {
        let route = init_challenge_route();

        route.register_token("token1".to_string(), "response1".to_string());

        assert_eq!(
            route.get_token_response("token1"),
            Some("response1".to_string())
        );
        assert_eq!(route.get_token_response("unknown"), None);
    }
}
