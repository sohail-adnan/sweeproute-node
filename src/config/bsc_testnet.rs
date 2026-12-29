//! BSC testnet readiness (C32): the chain-97 half of the central
//! configuration. Chain 97 is a testnet, so it follows the Base
//! Sepolia shape exactly and never touches the C31 mainnet gate:
//! a configured `BSC_TESTNET_FACTORY` resolves with
//! `MAINNET_ENABLED` unset, while a configured mainnet factory in
//! the same load is still refused (see
//! `Config::resolve_factories` in `config::mainnet`).
//!
//! Everything chain 97 needs was already a central-config field
//! (PR 275 pattern): `BSC_TESTNET_FACTORY`, `BSC_TESTNET_USDT`,
//! `PLATFORM_COLLECTOR_97`, `WATCHER_START_BLOCK_97`,
//! `BSC_TESTNET_CONFIRMATIONS` (default 3, minimum 1, in the
//! accessor in `super`) and the `BSC_TESTNET_RPC_URL` /
//! `BSC_TESTNET_RPC_URL_REF` endpoint variables resolved through
//! the secret provider in `rpc`. This module adds the missing
//! fail-closed half: the deployment-pin checks that keep a
//! testnet deployment from drifting onto the wrong token or a
//! malformed collector, mirroring the C31 mainnet pin checks.
//!
//! No code path here touches a network, a wallet or a key: it
//! validates configuration shape only. Live chain-97 acceptance
//! still goes through the C11.E5 integrity preflight, which pins
//! 18 decimals for chain 97.

use sweeproute_core::constants::BSC_TESTNET_USDT;

use super::mainnet::{check_address_field, check_token_pin};
use super::Config;

/// The rotation platform collector for BSC testnet: the address
/// the chain-97 factory is deployed with and the value
/// `PLATFORM_COLLECTOR_97` carries for the testnet deployment.
/// Public testnet information (an address only, never a key);
/// later collector changes follow the signed C30 flow, whose
/// starting point is this pin. Referenced by the C32 tests, the
/// runbook and `.env.example`; the node itself only reads the
/// configured field, so no code path defaults to it.
#[allow(dead_code)]
pub const BSC_TESTNET_ROTATION_COLLECTOR: &str = "0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199";

impl Config {
    /// C32 pin checks for the BSC testnet fields, called from
    /// `Config::validate` on every load: a set `BSC_TESTNET_USDT`
    /// must equal the token address pinned once in
    /// `sweeproute-core` or startup fails closed, and a set
    /// `PLATFORM_COLLECTOR_97` must be a well-formed address.
    /// Values are never echoed in errors, only field names.
    pub(super) fn validate_bsc_testnet_fields(&self) -> Result<(), String> {
        check_token_pin(
            "BSC_TESTNET_USDT",
            self.bsc_testnet_usdt.as_deref(),
            BSC_TESTNET_USDT,
        )?;
        check_address_field(
            "PLATFORM_COLLECTOR_97",
            self.platform_collector_97.as_deref(),
        )?;
        Ok(())
    }

    /// The BSC testnet token the integrity preflight pins for
    /// chain 97: the deployment field when set (validated against
    /// the core pin at load), otherwise the core pin itself, so a
    /// factory-only testnet configuration still names the one
    /// pinned token.
    pub fn bsc_testnet_token(&self) -> String {
        self.bsc_testnet_usdt
            .clone()
            .unwrap_or_else(|| BSC_TESTNET_USDT.to_string())
    }
}
