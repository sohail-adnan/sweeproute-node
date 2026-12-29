//! The shared node state struct, split from `super` for
//! the module size gate. Re-exported as `crate::api::NodeState`.

use std::{collections::HashMap, sync::Arc};

use sweeproute_core::evm::{Address, Bytes32};
use sweeproute_core::ratelimit::RateLimiter;

use crate::cloud::CloudFailoverClient;
use crate::db::NodeDb;
use crate::secrets::SecretProvider;

#[cfg(feature = "shopify")]
use super::shopify;

pub struct NodeState {
    pub db: NodeDb,
    pub secrets: Arc<dyn SecretProvider>,
    pub setup_token: Option<String>,
    pub allowed_origin: Option<String>,
    pub session_secret: Vec<u8>,
    pub init_code_hash: Bytes32,
    pub factories: HashMap<u64, Address>,
    pub bsc_testnet_usdt: Option<String>,
    pub chain_rpcs: HashMap<u64, crate::rpc::ChainRpcConfig>,
    pub chain_integrity: crate::integrity::ChainIntegrityMap,
    pub allow_dev_defaults: bool,
    pub cloud: CloudFailoverClient,
    pub signed_config: Arc<crate::signed_config::SignedConfigGate>,
    pub modules: sweeproute_modules::ModuleSet,
    pub rate_limiter: Arc<std::sync::Mutex<RateLimiter>>,
    pub sensitive_auth_rate_limiter: Arc<std::sync::Mutex<RateLimiter>>,
    #[cfg(feature = "remote-patch")]
    pub remote_patch: Arc<std::sync::Mutex<crate::remote_patch::PatchBook>>,
    #[cfg(feature = "card-onramp")]
    pub card_onramp: Arc<std::sync::Mutex<crate::card_onramp::OnrampStore>>,
    #[cfg(feature = "fiat")]
    pub fiat: Arc<std::sync::Mutex<crate::fiat::FiatRouteState>>,
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    pub wallet_registry: Arc<std::sync::Mutex<crate::wallet_registry::WalletRegistry>>,
    #[cfg(feature = "shopify")]
    pub shopify: Option<shopify::ShopifyAppConfig>,
    #[cfg(feature = "fiat-gmail")]
    pub gmail: Option<crate::fiat_gmail::GmailAppConfig>,
    #[cfg(feature = "onramp-embed")]
    pub onramp: std::sync::Arc<crate::onramp_embed::OnrampRuntime>,
}
