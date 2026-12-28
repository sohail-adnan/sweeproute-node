//! Alloy EVM provider boundary, feature `chains-alloy`, off by default.
//!
//! This module is the only Alloy call site in the node. It builds a
//! real Alloy HTTP provider from a validated RPC URL and exposes chain
//! reads through a small trait. Construction performs no network call:
//! the provider connects lazily when a read is made. Every failure is
//! an error value; no read invents a chain id, a block number, or any
//! other chain data, and no transaction is ever sent from here.
//!
//! The RPC URL may embed a credential in its path or query, so it is
//! never included in an error message or a log line.

use std::fmt;
use std::future::Future;

use alloy_provider::{Provider, RootProvider};

/// Provider type for the Ethereum network over HTTP.
type HttpProvider = RootProvider<alloy_provider::network::Ethereum>;

/// Validated configuration for one Alloy chain connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlloyChainConfig {
    chain_id: u64,
    rpc_url: String,
}

impl AlloyChainConfig {
    /// Build a configuration, failing closed on a zero chain id, an
    /// empty or blank RPC URL, a URL that does not parse, a scheme
    /// other than `http` or `https`, or a URL with no host.
    ///
    /// # Errors
    /// Returns the matching [`AlloyChainError`] variant; the offending
    /// URL itself is never echoed back.
    pub fn new(chain_id: u64, rpc_url: &str) -> Result<Self, AlloyChainError> {
        if chain_id == 0 {
            return Err(AlloyChainError::ZeroChainId);
        }
        let trimmed = rpc_url.trim();
        if trimmed.is_empty() {
            return Err(AlloyChainError::EmptyRpcUrl);
        }
        let parsed: url::Url =
            url::Url::parse(trimmed).map_err(|_| AlloyChainError::InvalidRpcUrl)?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(AlloyChainError::UnsupportedRpcUrlScheme);
        }
        if parsed.host_str().is_none() {
            return Err(AlloyChainError::InvalidRpcUrl);
        }
        Ok(Self {
            chain_id,
            rpc_url: trimmed.to_string(),
        })
    }

    #[must_use]
    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }

    /// The configured RPC URL. Callers must treat this as sensitive
    /// (it may carry a credential) and must never log it.
    #[must_use]
    pub fn rpc_url(&self) -> &str {
        &self.rpc_url
    }
}

/// Failures from Alloy configuration or from a provider read. No
/// variant carries the RPC URL or any provider-supplied text, so an
/// error can never leak a credential embedded in the URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlloyChainError {
    ZeroChainId,
    EmptyRpcUrl,
    InvalidRpcUrl,
    UnsupportedRpcUrlScheme,
    ProviderCallFailed,
}

impl fmt::Display for AlloyChainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::ZeroChainId => "chain id must not be zero (fail-closed)",
            Self::EmptyRpcUrl => "RPC URL is empty (fail-closed)",
            Self::InvalidRpcUrl => "RPC URL is invalid (fail-closed)",
            Self::UnsupportedRpcUrlScheme => "RPC URL scheme is not http or https (fail-closed)",
            Self::ProviderCallFailed => "Alloy provider call failed (fail-closed)",
        };
        f.write_str(message)
    }
}

impl std::error::Error for AlloyChainError {}

/// Chain read port backed by a real provider. Reads only: this trait
/// has no send, sign, or write operation, so it cannot move money.
pub trait ChainReader: Send + Sync {
    /// The chain id reported by the connected provider.
    fn chain_id(&self) -> impl Future<Output = Result<u64, AlloyChainError>> + Send;

    /// The latest block number reported by the connected provider.
    fn block_number(&self) -> impl Future<Output = Result<u64, AlloyChainError>> + Send;
}

/// [`ChainReader`] implementation over a real Alloy HTTP provider.
#[derive(Debug)]
pub struct AlloyChainReader {
    config: AlloyChainConfig,
    provider: HttpProvider,
}

impl AlloyChainReader {
    /// Build the Alloy provider from validated configuration.
    /// Construction is local only and performs no network call; the
    /// first network use happens on the first read.
    ///
    /// # Errors
    /// Returns [`AlloyChainError::InvalidRpcUrl`] if the already
    /// validated URL somehow no longer parses.
    pub fn new(config: AlloyChainConfig) -> Result<Self, AlloyChainError> {
        let parsed: url::Url =
            url::Url::parse(config.rpc_url()).map_err(|_| AlloyChainError::InvalidRpcUrl)?;
        let provider = RootProvider::new_http(parsed);
        Ok(Self { config, provider })
    }

    #[must_use]
    pub fn configured_chain_id(&self) -> u64 {
        self.config.chain_id()
    }

    /// The configured RPC URL, with the same sensitivity rule as
    /// [`AlloyChainConfig::rpc_url`]: never log it.
    #[must_use]
    pub fn rpc_url(&self) -> &str {
        self.config.rpc_url()
    }
}

impl ChainReader for AlloyChainReader {
    async fn chain_id(&self) -> Result<u64, AlloyChainError> {
        self.provider
            .get_chain_id()
            .await
            .map_err(|_| AlloyChainError::ProviderCallFailed)
    }

    async fn block_number(&self) -> Result<u64, AlloyChainError> {
        self.provider
            .get_block_number()
            .await
            .map_err(|_| AlloyChainError::ProviderCallFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_blank_rpc_url_fail_closed() {
        assert_eq!(
            AlloyChainConfig::new(8453, ""),
            Err(AlloyChainError::EmptyRpcUrl)
        );
        assert_eq!(
            AlloyChainConfig::new(8453, "   "),
            Err(AlloyChainError::EmptyRpcUrl)
        );
    }

    #[test]
    fn invalid_rpc_url_fails_closed_without_echoing_it() {
        for bad in ["not-a-url", "://missing-scheme", "http://", "https://"] {
            let error = AlloyChainConfig::new(8453, bad).unwrap_err();
            assert_eq!(error, AlloyChainError::InvalidRpcUrl, "{bad}");
            assert!(
                !error.to_string().contains(bad),
                "error must never echo the RPC URL"
            );
        }
    }

    #[test]
    fn non_http_scheme_and_zero_chain_fail_closed() {
        assert_eq!(
            AlloyChainConfig::new(8453, "ftp://rpc.example.invalid"),
            Err(AlloyChainError::UnsupportedRpcUrlScheme)
        );
        assert_eq!(
            AlloyChainConfig::new(8453, "ws://rpc.example.invalid"),
            Err(AlloyChainError::UnsupportedRpcUrlScheme)
        );
        assert_eq!(
            AlloyChainConfig::new(0, "https://rpc.example.invalid"),
            Err(AlloyChainError::ZeroChainId)
        );
    }

    #[test]
    fn provider_constructs_without_network_call() {
        // Port 9 (discard) on loopback: nothing listens there, so a
        // construction-time network call would fail or hang. Building
        // the reader must succeed locally and keep the exact config.
        let config = AlloyChainConfig::new(84532, "http://127.0.0.1:9/rpc").unwrap();
        let reader = AlloyChainReader::new(config).unwrap();
        assert_eq!(reader.configured_chain_id(), 84532);
        assert_eq!(reader.rpc_url(), "http://127.0.0.1:9/rpc");
    }

    #[test]
    fn provider_constructs_for_https_url_and_trims_blanks() {
        let config = AlloyChainConfig::new(8453, "  https://rpc.example.invalid/base  ").unwrap();
        assert_eq!(config.chain_id(), 8453);
        assert_eq!(config.rpc_url(), "https://rpc.example.invalid/base");
        let reader = AlloyChainReader::new(config).unwrap();
        assert_eq!(reader.configured_chain_id(), 8453);
    }
}
