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

/// Issuer blacklist routes (feature `blacklist-monitor`,
/// C33). Declared here rather than in `super` because
/// `src/api.rs` sits at its ratcheted line cap; the routes
/// hang off this shared state, like the state itself.
#[cfg(feature = "blacklist-monitor")]
#[path = "blacklist.rs"]
pub(super) mod blacklist;
#[path = "creation_queue.rs"]
pub mod creation_queue;
#[path = "rbac_admin.rs"]
mod rbac_admin;
#[path = "secrets.rs"]
pub(super) mod secrets;

/// Whop fiat-gateway routes (feature `fiat-whop`, C39).
/// Declared here for the same reason as the blacklist
/// routes: `src/api.rs` sits at its ratcheted line cap.
#[cfg(feature = "fiat-whop")]
#[path = "whop_gateway.rs"]
pub(super) mod whop_gateway;

/// Mounts the default-off feature routes declared beside
/// the shared state (today: the blacklist monitor's routes).
/// Called from `build_router` in the mount chain.
pub(super) fn mount_state_feature_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    let router = secrets::mount_secret_routes(router);
    let router = rbac_admin::mount_rbac_routes(router);
    #[cfg(feature = "blacklist-monitor")]
    let router = blacklist::mount_blacklist_routes(router);
    #[cfg(feature = "fiat-whop")]
    let router = whop_gateway::mount_whop_routes(router);
    router
}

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
    /// Bounded waiting queue for API-key invoice creation (C43):
    /// a creation refused by `rate_limiter` waits for the next
    /// window slot instead of failing at once. Creation path only;
    /// the sensitive-auth limiter below never waits.
    pub creation_queue: Arc<creation_queue::CreationWaitQueue>,
    pub sensitive_auth_rate_limiter: Arc<std::sync::Mutex<RateLimiter>>,
    #[cfg(feature = "remote-patch")]
    pub remote_patch: Arc<std::sync::Mutex<crate::remote_patch::PatchBook>>,
    #[cfg(feature = "card-onramp")]
    pub card_onramp: Arc<std::sync::Mutex<crate::card_onramp::OnrampStore>>,
    #[cfg(feature = "fiat")]
    pub fiat: Arc<std::sync::Mutex<crate::fiat::FiatRouteState>>,
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    pub wallet_registry: Arc<std::sync::Mutex<crate::wallet_registry::WalletRegistry>>,
    /// Blocking bridge that writes registry snapshots through
    /// to Postgres (migration 0032). Production startup always
    /// installs one (construction is fail-closed); only test
    /// states built by hand leave it `None`, and their
    /// persistence calls are no-ops.
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    pub wallet_persist: Option<Arc<crate::db::WalletRegistryPersister>>,
    #[cfg(feature = "shopify")]
    pub shopify: Option<shopify::ShopifyAppConfig>,
    #[cfg(feature = "fiat-gmail")]
    pub gmail: Option<crate::fiat_gmail::GmailAppConfig>,
    #[cfg(feature = "onramp-embed")]
    pub onramp: std::sync::Arc<crate::onramp_embed::OnrampRuntime>,
    #[cfg(feature = "fiat-whop")]
    pub whop: std::sync::Arc<crate::whop_gateway::WhopRuntime>,
}
