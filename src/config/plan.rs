//! C31: the effective configuration plan — the config-swap proof
//! surface.
//!
//! [`Config::effective_plan`] renders every value that decides
//! which networks the node serves into one flat, sorted key/value
//! map: per chain the state, factory, token, decimals, collector
//! pin, confirmation count, watcher start block, RPC variable name
//! and RPC endpoint *hosts* (never full URLs: endpoints may embed
//! API keys, so only the host is ever rendered), plus the mainnet
//! gate, the two Safe addresses and the relayer identity.
//!
//! The mainnet acceptance test is a diff of two plans from the
//! same binary: one boot with the testnet configuration, one with
//! a mainnet-shaped configuration pointed at a local fork. If the
//! swap is truly configuration-only, the two plans have identical
//! key sets and every differing key is a configuration value —
//! which is what `c31_config_swap_only_configuration_differs`
//! asserts, and what `sweeproute-node config-plan` prints for the
//! recorded fork proof.

use std::collections::{BTreeMap, HashMap};

use sweeproute_core::constants::{
    BASE_MAINNET_USDC, BASE_SEPOLIA_USDC, BSC_MAINNET_USDT, BSC_TESTNET_USDT,
};
use sweeproute_core::evm::{format_eip55, parse_address};

use super::mainnet::is_mainnet_chain;
use super::Config;

/// The four chains a factory can be configured for, with the plan
/// key prefix and the RPC endpoint variable for each.
const PLAN_CHAINS: [(u64, &str, &str); 4] = [
    (8453, "chain_8453", "BASE_RPC_URL"),
    (84532, "chain_84532", "BASE_SEPOLIA_RPC_URL"),
    (56, "chain_56", "BSC_RPC_URL"),
    (97, "chain_97", "BSC_TESTNET_RPC_URL"),
];

/// Host portion of a URL: scheme, userinfo, port and path removed.
/// Deliberately string-based: endpoint values may be secret
/// references or embed keys, and a URL parser error must never
/// leak the raw value into the plan.
fn url_host(url: &str) -> String {
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if let Some(stripped) = host_port.strip_prefix('[') {
        // IPv6 literal: keep the address inside the brackets.
        return stripped.split(']').next().unwrap_or("").to_string();
    }
    host_port.split(':').next().unwrap_or("").to_string()
}

fn render_address(raw: Option<&str>) -> String {
    match raw {
        Some(raw) => match parse_address(raw) {
            Ok(address) => format_eip55(&address),
            Err(_) => raw.trim().to_string(),
        },
        None => String::new(),
    }
}

impl Config {
    fn factory_field(&self, chain_id: u64) -> Option<&str> {
        match chain_id {
            8453 => self.base_factory.as_deref(),
            84532 => self.base_sepolia_factory.as_deref(),
            56 => self.bsc_factory.as_deref(),
            97 => self.bsc_testnet_factory.as_deref(),
            _ => None,
        }
    }

    fn confirmations_for(&self, chain_id: u64) -> u64 {
        match chain_id {
            8453 => self.base_confirmations(),
            84532 => self.base_sepolia_confirmations(),
            56 => self.bsc_confirmations(),
            _ => self.bsc_testnet_confirmations(),
        }
    }

    /// The pinned token for a chain, mirroring the integrity
    /// preflight's source of truth: the shared-core constant for
    /// every chain, 97 included (C32). A set `BSC_TESTNET_USDT`
    /// deployment field must equal that pin or startup fails
    /// closed in `validate_bsc_testnet_fields`, so the field and
    /// this rendering can never disagree.
    fn token_for(&self, chain_id: u64) -> String {
        match chain_id {
            8453 => BASE_MAINNET_USDC.to_string(),
            84532 => BASE_SEPOLIA_USDC.to_string(),
            56 => BSC_MAINNET_USDT.to_string(),
            97 => BSC_TESTNET_USDT.to_string(),
            _ => String::new(),
        }
    }

    fn decimals_for(chain_id: u64) -> &'static str {
        match chain_id {
            8453 | 84532 => "6",
            _ => "18",
        }
    }

    /// Render the effective plan. `rpc_endpoints` carries the
    /// resolved endpoint URLs per chain (from
    /// `rpc::load_chain_rpcs` in the binary, from fixtures in
    /// tests); only their hosts enter the plan.
    pub fn effective_plan(
        &self,
        rpc_endpoints: &HashMap<u64, Vec<String>>,
    ) -> BTreeMap<String, String> {
        let mut plan = BTreeMap::new();
        plan.insert(
            "mainnet_enabled".to_string(),
            self.mainnet_enabled().to_string(),
        );
        plan.insert(
            "platform_safe_collector".to_string(),
            render_address(self.platform_safe_collector.as_deref()),
        );
        plan.insert(
            "platform_treasury_safe".to_string(),
            render_address(self.platform_treasury_safe.as_deref()),
        );
        plan.insert(
            "relayer_url_host".to_string(),
            self.relayer_url
                .as_deref()
                .map_or_else(String::new, url_host),
        );
        plan.insert(
            "relayer_address".to_string(),
            render_address(self.relayer_address.as_deref()),
        );
        plan.insert(
            "relayer_min_gas_wei".to_string(),
            self.relayer_min_gas_wei().to_string(),
        );
        for (chain_id, prefix, rpc_var) in PLAN_CHAINS {
            let factory = render_address(self.factory_field(chain_id));
            let configured = !factory.is_empty()
                && parse_address(&factory).is_ok_and(|a| a != sweeproute_core::evm::ZERO_ADDRESS);
            let state = if !configured {
                "not-configured"
            } else if is_mainnet_chain(chain_id) && !self.mainnet_enabled() {
                "refused-mainnet-disabled"
            } else {
                "enabled"
            };
            plan.insert(format!("{prefix}.state"), state.to_string());
            plan.insert(
                format!("{prefix}.factory"),
                if configured { factory } else { String::new() },
            );
            plan.insert(
                format!("{prefix}.token"),
                if configured {
                    self.token_for(chain_id)
                } else {
                    String::new()
                },
            );
            plan.insert(
                format!("{prefix}.token_decimals"),
                if configured {
                    Self::decimals_for(chain_id).to_string()
                } else {
                    String::new()
                },
            );
            plan.insert(
                format!("{prefix}.collector"),
                render_address(self.platform_collector(chain_id).as_deref()),
            );
            plan.insert(
                format!("{prefix}.confirmations"),
                self.confirmations_for(chain_id).to_string(),
            );
            plan.insert(
                format!("{prefix}.watcher_start_block"),
                self.watcher_start_block(chain_id)
                    .map_or_else(String::new, |block| block.to_string()),
            );
            plan.insert(format!("{prefix}.rpc_var"), rpc_var.to_string());
            let hosts = rpc_endpoints
                .get(&chain_id)
                .map_or_else(String::new, |urls| {
                    urls.iter()
                        .map(|url| url_host(url))
                        .collect::<Vec<_>>()
                        .join(",")
                });
            plan.insert(format!("{prefix}.rpc_hosts"), hosts);
        }
        plan
    }
}

/// The rendered difference between two plans: one line per key
/// whose value changed, in sorted key order. The config-swap test
/// asserts this list names exactly the configuration keys the swap
/// is allowed to change.
#[cfg(test)]
pub fn plan_diff(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (key, old) in before {
        match after.get(key) {
            Some(new) if new != old => lines.push(format!("{key}: {old} -> {new}")),
            Some(_) => {}
            None => lines.push(format!("{key}: {old} -> <absent>")),
        }
    }
    for (key, new) in after {
        if !before.contains_key(key) {
            lines.push(format!("{key}: <absent> -> {new}"));
        }
    }
    lines.sort();
    lines
}
