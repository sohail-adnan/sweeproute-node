//! Mainnet readiness (C31): the mainnet half of the central
//! configuration. Everything a mainnet deployment needs is a
//! configuration value declared in `super::Config`; this module
//! owns the gate that keeps mainnet refused until the operator
//! explicitly enables it, the deployment-pin checks for the
//! mainnet token and Safe address fields, and the factory
//! resolution `main` boots from.
//!
//! No code path in this module touches a network, a wallet or a
//! key: it validates configuration shape only. Mainnet acceptance
//! of a *live* chain still goes through the C11.E5 integrity
//! preflight exactly like testnet.

use std::collections::HashMap;

use sweeproute_core::constants::{BASE_MAINNET_USDC, BSC_MAINNET_USDT};
use sweeproute_core::evm::{parse_address, Address, ZERO_ADDRESS};

use super::{env_bool_true_value, Config};

/// The two mainnet chains the node knows factory configuration
/// for. Every other configured chain is a testnet.
pub fn is_mainnet_chain(chain_id: u64) -> bool {
    matches!(chain_id, 8453 | 56)
}

pub(super) fn check_address_field(field: &str, raw: Option<&str>) -> Result<(), String> {
    if let Some(raw) = raw {
        parse_address(raw).map_err(|_| format!("{field} is not a valid address"))?;
    }
    Ok(())
}

pub(super) fn check_token_pin(field: &str, raw: Option<&str>, pinned: &str) -> Result<(), String> {
    let Some(raw) = raw else {
        return Ok(());
    };
    let supplied = parse_address(raw).map_err(|_| format!("{field} is not a valid address"))?;
    let expected = parse_address(pinned)
        .map_err(|e| format!("pinned token for {field} is invalid in core: {e}"))?;
    if supplied != expected {
        return Err(format!(
            "{field} does not match the token address pinned in sweeproute-core; \
             refusing to start (fail-closed)"
        ));
    }
    Ok(())
}

impl Config {
    /// `MAINNET_ENABLED`: exact `true` only, untrimmed, like the
    /// other raw opt-ins. Anything else leaves mainnet refused.
    pub fn mainnet_enabled(&self) -> bool {
        env_bool_true_value(self.mainnet_enabled.clone())
    }

    /// C31 pin checks for the mainnet fields, called from
    /// `Config::validate` on every load: a set token pin must
    /// equal the address pinned once in `sweeproute-core`, and
    /// the Safe fields must be well-formed addresses. Values are
    /// never echoed in errors, only field names.
    pub(super) fn validate_mainnet_fields(&self) -> Result<(), String> {
        check_token_pin(
            "BASE_MAINNET_TOKEN",
            self.base_mainnet_token.as_deref(),
            BASE_MAINNET_USDC,
        )?;
        check_token_pin(
            "BSC_MAINNET_TOKEN",
            self.bsc_mainnet_token.as_deref(),
            BSC_MAINNET_USDT,
        )?;
        check_address_field(
            "PLATFORM_SAFE_COLLECTOR",
            self.platform_safe_collector.as_deref(),
        )?;
        check_address_field(
            "PLATFORM_TREASURY_SAFE",
            self.platform_treasury_safe.as_deref(),
        )?;
        Ok(())
    }

    /// Resolves the configured factory map `main` boots with.
    /// An absent or zero-address factory is unconfigured, exactly
    /// as before centralization of this loop. A configured
    /// mainnet factory is a startup refusal while
    /// `MAINNET_ENABLED` is not true, so a testnet node can never
    /// drift into serving mainnet invoices by configuration
    /// accident; with the flag on, the shape is accepted here and
    /// the chain still has to pass the C11.E5 integrity preflight
    /// before any invoice is created on it.
    pub fn resolve_factories(&self) -> Result<HashMap<u64, Address>, String> {
        let mut factories = HashMap::new();
        for (chain_id, raw) in [
            (8453u64, &self.base_factory),
            (84532u64, &self.base_sepolia_factory),
            (56u64, &self.bsc_factory),
            (97u64, &self.bsc_testnet_factory),
        ] {
            let Some(raw) = raw else {
                continue;
            };
            let addr = parse_address(raw)
                .map_err(|e| format!("invalid factory address format for chain {chain_id}: {e}"))?;
            if addr == ZERO_ADDRESS {
                continue;
            }
            if is_mainnet_chain(chain_id) && !self.mainnet_enabled() {
                return Err(format!(
                    "chain {chain_id} factory is configured but MAINNET_ENABLED is not true; \
                     mainnet stays refused by default (fail-closed)"
                ));
            }
            factories.insert(chain_id, addr);
        }
        Ok(factories)
    }
}
