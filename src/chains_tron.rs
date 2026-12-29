//! Tron TRC20 watch-only boundary, feature `chains-tron`, off by
//! default.
//!
//! This module is the only `tronic` call site in the node. It is
//! WATCH-ONLY by construction: it holds a `tronic` gRPC provider and
//! uses only read methods of the `TronProvider` trait
//! (`get_account`, `trigger_constant_contract`,
//! `get_solid_block_number`). No signer exists in this module, no
//! transaction is built for broadcast, and there is deliberately no
//! sweep function: Tron sweeping is parked for a later packet that
//! must design the caller-owned signing path first.
//!
//! Library-first: address parsing/validation is
//! `tronic::domain::address::TronAddress`, the TRC20 balance call is
//! the typed `Trc20Contract::<Usdt>::balance_of` call with
//! `tronic`'s own ABI encoding, and chain reads
//! go through the crate's `GrpcProvider`. The only hand-written
//! pieces are this module's configuration validation, error mapping,
//! and the `TriggerSmartContract` envelope assembly that `tronic`'s
//! own read-contract builder also performs.
//!
//! Testnets only (Shasta and Nile). A mainnet network choice does
//! not exist in [`TronNetwork`], and an endpoint naming mainnet is
//! refused at configuration time. The endpoint may embed a
//! credential, so it is never included in an error.
//!
//! The public TronGrid gRPC ports for Shasta and Nile (50051)
//! serve plaintext HTTP/2 — there is no TLS on them (proven
//! 2026-12-29; see the live test below). An `https` endpoint is
//! for a node fronted by a TLS terminator, which is what the
//! `tonic-tls` feature enables; pointing `https` at a plaintext
//! port fails the connect inside rustls.

use std::fmt;
use std::str::FromStr;

use tronic::contracts::token::usdt::Usdt;
use tronic::contracts::trc20::Trc20Contract;
use tronic::contracts::AbiEncode;
use tronic::domain::address::TronAddress;
use tronic::domain::contract::TriggerSmartContract;
use tronic::provider::grpc::GrpcProvider;
use tronic::provider::TronProvider;

/// Tron testnets this boundary will operate on. There is no
/// mainnet variant: mainnet use fails closed by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TronNetwork {
    Shasta,
    Nile,
}

/// Validated configuration for one Tron watch connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TronWatchConfig {
    network: TronNetwork,
    grpc_endpoint: String,
}

impl TronWatchConfig {
    /// Build a configuration, failing closed on an empty or blank
    /// endpoint, an endpoint naming mainnet, an endpoint that does
    /// not parse as a URI, or a scheme other than `http` or `https`
    /// (the `tronic` gRPC provider connects over HTTP/2 URIs). The
    /// endpoint itself is never echoed in an error.
    ///
    /// # Errors
    /// Returns the matching [`TronChainError`] variant.
    pub fn new(network: TronNetwork, grpc_endpoint: &str) -> Result<Self, TronChainError> {
        let trimmed = grpc_endpoint.trim();
        if trimmed.is_empty() {
            return Err(TronChainError::EmptyEndpoint);
        }
        if trimmed.to_ascii_lowercase().contains("mainnet") {
            return Err(TronChainError::MainnetRefused);
        }
        let parsed: url::Url =
            url::Url::parse(trimmed).map_err(|_| TronChainError::InvalidEndpoint)?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(TronChainError::UnsupportedEndpointScheme);
        }
        if parsed.host_str().is_none() {
            return Err(TronChainError::InvalidEndpoint);
        }
        Ok(Self {
            network,
            grpc_endpoint: trimmed.to_string(),
        })
    }

    #[must_use]
    pub fn network(&self) -> TronNetwork {
        self.network
    }

    /// The configured gRPC endpoint. Treat as sensitive, never log.
    #[must_use]
    pub fn grpc_endpoint(&self) -> &str {
        &self.grpc_endpoint
    }
}

/// Failures from the Tron watch boundary. No variant carries the
/// endpoint. The two provider variants carry the provider error's
/// source chain, rendered as text by [`redacted_source_chain`]
/// with the configured endpoint (and its authority and host)
/// replaced by `[endpoint]`, so a failure stays diagnosable
/// without ever echoing an endpoint that may embed a credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TronChainError {
    EmptyEndpoint,
    InvalidEndpoint,
    UnsupportedEndpointScheme,
    MainnetRefused,
    InvalidAddress,
    ConnectFailed(String),
    ProviderCallFailed(String),
    AmountOverflow,
}

impl fmt::Display for TronChainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyEndpoint => f.write_str("gRPC endpoint is empty (fail-closed)"),
            Self::InvalidEndpoint => f.write_str("gRPC endpoint is invalid (fail-closed)"),
            Self::UnsupportedEndpointScheme => {
                f.write_str("gRPC endpoint scheme is not http or https (fail-closed)")
            }
            Self::MainnetRefused => {
                f.write_str("mainnet endpoint refused: testnets only (fail-closed)")
            }
            Self::InvalidAddress => f.write_str("tron address is invalid (fail-closed)"),
            Self::ConnectFailed(source) => {
                write!(f, "tron gRPC connection failed (fail-closed): {source}")
            }
            Self::ProviderCallFailed(source) => {
                write!(f, "tron provider call failed (fail-closed): {source}")
            }
            Self::AmountOverflow => f.write_str("token amount does not fit in u128 (fail-closed)"),
        }
    }
}

impl std::error::Error for TronChainError {}

/// Render `error` and its [`std::error::Error::source`] chain as
/// `outer: inner: innermost`, with every occurrence of the
/// configured endpoint, its `host:port` authority, and its host
/// replaced by `[endpoint]`. The endpoint may embed a credential,
/// so it must never reach an error message or a log line; the rest
/// of the chain (transport, TLS, and protocol error text) is kept
/// verbatim so the failure stays diagnosable.
fn redacted_source_chain(error: &(dyn std::error::Error + 'static), endpoint: &str) -> String {
    let mut rendered = String::new();
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(link) = current {
        if !rendered.is_empty() {
            rendered.push_str(": ");
        }
        rendered.push_str(&link.to_string());
        current = link.source();
    }
    let mut candidates = vec![endpoint.to_string()];
    if let Ok(parsed) = url::Url::parse(endpoint) {
        if let Some(host) = parsed.host_str() {
            if let Some(port) = parsed.port() {
                candidates.push(format!("{host}:{port}"));
            }
            candidates.push(host.to_string());
        }
    }
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.len()));
    let mut redacted = rendered;
    for candidate in candidates {
        if !candidate.is_empty() {
            redacted = redacted.replace(&candidate, "[endpoint]");
        }
    }
    redacted
}

/// Parse and validate a Tron address (base58check, `0x41` prefix)
/// using `tronic`'s own parser.
///
/// # Errors
/// Returns [`TronChainError::InvalidAddress`] for malformed input.
pub fn parse_tron_address(text: &str) -> Result<TronAddress, TronChainError> {
    TronAddress::from_str(text.trim()).map_err(|_| TronChainError::InvalidAddress)
}

/// Build the typed TRC20 `balanceOf` call for a USDT contract using
/// `tronic`'s contract wrapper. Exposed so the call construction
/// can be proven without a network connection.
#[must_use]
pub fn trc20_balance_call(
    contract: TronAddress,
    account: TronAddress,
) -> tronic::contracts::trc20::Trc20::balanceOfCall {
    Trc20Contract::<Usdt>::new(contract).balance_of(account)
}

/// A connected watch-only Tron client: a `tronic` gRPC provider
/// with read methods only. There is no signer and no broadcast
/// path in this type.
pub struct TronWatchClient {
    config: TronWatchConfig,
    provider: GrpcProvider,
}

impl std::fmt::Debug for TronWatchClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TronWatchClient")
            .field("network", &self.config.network())
            .finish_non_exhaustive()
    }
}

impl TronWatchClient {
    /// Connect the gRPC provider for the configured testnet
    /// endpoint. This performs the provider's channel setup; reads
    /// happen on the methods below.
    ///
    /// # Errors
    /// Returns [`TronChainError::ConnectFailed`] if the provider
    /// cannot be constructed for the endpoint, carrying the
    /// provider error's source chain with the endpoint redacted
    /// (see [`TronChainError`]).
    pub async fn connect(config: TronWatchConfig) -> Result<Self, TronChainError> {
        let provider = GrpcProvider::builder()
            .connect(config.grpc_endpoint())
            .await
            .map_err(|error| {
                TronChainError::ConnectFailed(redacted_source_chain(&error, config.grpc_endpoint()))
            })?;
        Ok(Self { config, provider })
    }

    #[must_use]
    pub fn network(&self) -> TronNetwork {
        self.config.network()
    }

    /// TRX balance of an address, in sun (the smallest TRX unit),
    /// from one `get_account` provider call.
    ///
    /// # Errors
    /// Returns [`TronChainError::InvalidAddress`] for a malformed
    /// address and [`TronChainError::ProviderCallFailed`] on a
    /// provider failure. No balance is ever invented.
    pub async fn trx_balance_sun(&self, address: &str) -> Result<i64, TronChainError> {
        let address = parse_tron_address(address)?;
        let account = self.provider.get_account(address).await.map_err(|error| {
            TronChainError::ProviderCallFailed(redacted_source_chain(
                &error,
                self.config.grpc_endpoint(),
            ))
        })?;
        Ok(account.balance.to_sun())
    }

    /// TRC20 (USDT) balance of `account` at `contract`, as the raw
    /// integer amount in the token's smallest unit, returned as a
    /// decimal string so no float ever touches a money value. One
    /// `trigger_constant_contract` provider call with `tronic`'s
    /// typed call encoding; the returned ABI word is decoded the
    /// same way `tronic`'s own balance builder decodes it.
    ///
    /// # Errors
    /// Returns [`TronChainError::InvalidAddress`] for a malformed
    /// address, [`TronChainError::ProviderCallFailed`] on a
    /// provider failure, and [`TronChainError::AmountOverflow`] if
    /// the decoded amount does not fit in `u128`.
    pub async fn trc20_usdt_balance_raw(
        &self,
        contract: &str,
        account: &str,
    ) -> Result<String, TronChainError> {
        let contract = parse_tron_address(contract)?;
        let account = parse_tron_address(account)?;
        let call = trc20_balance_call(contract, account);
        let trigger = TriggerSmartContract {
            owner_address: account,
            contract_address: contract,
            data: call.encode().into(),
            ..Default::default()
        };
        let mut extension = self
            .provider
            .trigger_constant_contract(trigger)
            .await
            .map_err(|error| {
                TronChainError::ProviderCallFailed(redacted_source_chain(
                    &error,
                    self.config.grpc_endpoint(),
                ))
            })?;
        // Decode exactly as tronic's own Trc20BalanceOf::get does:
        // pop the constant result, require one 32-byte ABI word,
        // and read it as a big-endian unsigned integer. The word is
        // decoded by hand into u128 (refusing larger values) so
        // this module needs no extra numeric dependency.
        let word = extension.constant_result.pop().ok_or_else(|| {
            TronChainError::ProviderCallFailed("provider returned no constant result".to_string())
        })?;
        if word.len() != 32 || word[..16].iter().any(|byte| *byte != 0) {
            return Err(TronChainError::AmountOverflow);
        }
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&word[16..]);
        Ok(u128::from_be_bytes(bytes).to_string())
    }

    /// The solidified block number reported by the node, from one
    /// provider call. Used as the watcher's chain-tip signal.
    ///
    /// # Errors
    /// Returns [`TronChainError::ProviderCallFailed`] on failure.
    pub async fn solid_block_number(&self) -> Result<i64, TronChainError> {
        self.provider
            .get_solid_block_number()
            .await
            .map_err(|error| {
                TronChainError::ProviderCallFailed(redacted_source_chain(
                    &error,
                    self.config.grpc_endpoint(),
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Well-known public test/example addresses (from the tronic
    // crate's own test fixtures): no key material, no funds claimed.
    const OWNER: &str = "TKGRE6oiU3rEzasue4MsB6sCXXSTx9BAe3";
    const CONTRACT: &str = "TXYZopYRdj2D9XRtbG411XZZ3kM5VkAeBf";

    #[test]
    fn mainnet_and_bad_endpoints_fail_closed_without_echo() {
        assert_eq!(
            TronWatchConfig::new(TronNetwork::Nile, "https://mainnet.trongrid.io:50051"),
            Err(TronChainError::MainnetRefused)
        );
        assert_eq!(
            TronWatchConfig::new(TronNetwork::Shasta, ""),
            Err(TronChainError::EmptyEndpoint)
        );
        assert_eq!(
            TronWatchConfig::new(TronNetwork::Nile, "grpc://nile.example.invalid:50051"),
            Err(TronChainError::UnsupportedEndpointScheme)
        );
        let error = TronWatchConfig::new(TronNetwork::Nile, "https://mainnet.trongrid.io:50051")
            .unwrap_err();
        assert!(!error.to_string().contains("trongrid"));
    }

    #[test]
    fn testnet_config_keeps_exact_endpoint() {
        let config =
            TronWatchConfig::new(TronNetwork::Nile, " http://grpc.nile.trongrid.io:50051 ")
                .unwrap();
        assert_eq!(config.network(), TronNetwork::Nile);
        assert_eq!(config.grpc_endpoint(), "http://grpc.nile.trongrid.io:50051");
    }

    #[test]
    fn addresses_parse_with_tronic_validation() {
        let owner = parse_tron_address(OWNER).unwrap();
        assert_eq!(owner.to_string(), OWNER);
        assert_eq!(
            parse_tron_address("not-an-address"),
            Err(TronChainError::InvalidAddress)
        );
        assert_eq!(parse_tron_address(""), Err(TronChainError::InvalidAddress));
        // A Bitcoin-style address must not parse as a Tron address.
        assert_eq!(
            parse_tron_address("tb1q72xweewm4uvlkgzevmewy0dk3mmpymgr3n58qx"),
            Err(TronChainError::InvalidAddress)
        );
    }

    #[test]
    fn trc20_balance_call_encodes_the_balance_of_selector() {
        let contract = parse_tron_address(CONTRACT).unwrap();
        let account = parse_tron_address(OWNER).unwrap();
        let call = trc20_balance_call(contract, account);
        let encoded = call.encode();
        // ABI: 4-byte selector for balanceOf(address) is 0x70a08231,
        // followed by the 32-byte left-padded address word.
        assert_eq!(&encoded[..4], &[0x70, 0xa0, 0x82, 0x31]);
        assert_eq!(encoded.len(), 36);
    }

    /// A three-level error chain whose text names the endpoint, as
    /// a transport error's chain may.
    #[derive(Debug)]
    struct ChainError {
        message: String,
        source: Option<Box<ChainError>>,
    }

    impl fmt::Display for ChainError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.message)
        }
    }

    impl std::error::Error for ChainError {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.source
                .as_deref()
                .map(|link| link as &(dyn std::error::Error + 'static))
        }
    }

    #[test]
    fn source_chain_is_carried_but_endpoint_is_redacted() {
        let endpoint = "https://user:secret@grpc.example.invalid:50051";
        let error = ChainError {
            message: format!("transport error connecting to {endpoint}"),
            source: Some(Box::new(ChainError {
                message: "tls handshake to grpc.example.invalid:50051 reset".to_string(),
                source: Some(Box::new(ChainError {
                    message: "HTTP/2 was not negotiated".to_string(),
                    source: None,
                })),
            })),
        };
        let rendered = redacted_source_chain(&error, endpoint);
        // Every level of the chain survives, so the failure stays
        // diagnosable...
        assert!(rendered.contains("transport error connecting to"));
        assert!(rendered.contains("tls handshake to"));
        assert!(rendered.contains("HTTP/2 was not negotiated"));
        // ...but neither the full endpoint, its authority, its
        // host, nor the credential embedded in it ever appears.
        assert!(!rendered.contains(endpoint));
        assert!(!rendered.contains("grpc.example.invalid"));
        assert!(!rendered.contains("secret"));
        assert!(rendered.contains("[endpoint]"));
        // The public error text built from the chain is redacted
        // the same way.
        let public = TronChainError::ConnectFailed(rendered).to_string();
        assert!(public.contains("fail-closed"));
        assert!(!public.contains("grpc.example.invalid"));
    }

    /// Live Nile testnet proof (not run in CI): connect to the
    /// public Nile gRPC endpoint and read the solid block number
    /// plus a TRX balance. No account, API key or faucet is used.
    ///
    /// The endpoint is `http` on purpose: the public Nile gRPC
    /// port serves plaintext HTTP/2. Diagnosed 2026-12-29 from
    /// GitHub runners (proof run 52592411990): openssl shows the
    /// port answers a TLS ClientHello with plaintext bytes (no
    /// certificate, no cipher), an `https` connect fails inside
    /// rustls with `InvalidContentType`, and the identical reads
    /// succeed over plaintext through this module's provider.
    /// `https` stays supported for TLS-fronted endpoints.
    #[tokio::test]
    #[ignore = "live Nile testnet call; run manually with --ignored"]
    async fn live_nile_watch_reads_succeed() {
        let config =
            TronWatchConfig::new(TronNetwork::Nile, "http://grpc.nile.trongrid.io:50051").unwrap();
        let client = TronWatchClient::connect(config).await.unwrap();
        let block = client.solid_block_number().await.unwrap();
        assert!(block > 0);
        let _balance = client.trx_balance_sun(OWNER).await.unwrap();
    }
}
