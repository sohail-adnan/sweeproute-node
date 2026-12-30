//! Hardened HTTP API + embedded SPA for `sweeproute-node` (RBAC, TOTP, tenant isolation, SSRF guard).
use crate::auth::{
    hash_password, random_hex, sha256_hex, totp_enrollment, verify_password, verify_totp_disable,
    verify_totp_hex_step,
};
#[cfg(test)]
use crate::cloud::CloudFailoverClient;
#[cfg(test)]
use crate::db::NodeDb;
#[cfg(feature = "escrow")]
use crate::escrow::fetch_pending_escrow;
pub(crate) use crate::ssrf::is_safe_webhook_url;
#[cfg(test)]
use axum::http::{header, HeaderValue, StatusCode};
use axum::{
    middleware::{from_fn, map_response},
    routing::{get, post, put},
    Router,
};
#[cfg(test)]
use merchant::{create_payment_inner, default_fee_payer, ApiInvoiceReq};
#[cfg(test)]
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(test)]
use sweep_settings::{default_rate, default_status, default_wait, default_zero};
use sweeproute_core::evm::format_eip55;
#[cfg(any(feature = "escrow", test))]
use sweeproute_core::evm::parse_address;
#[cfg(test)]
use sweeproute_core::evm::{DepositTerms, ZERO_ADDRESS};
#[cfg(test)]
use sweeproute_core::fees::{quote_split, SplitRequest};
#[cfg(test)]
pub use sweeproute_core::ratelimit::RateLimiter;
use sweeproute_modules::Module;
use tower_http::trace::TraceLayer;
#[cfg(test)]
use uuid::Uuid;
mod account;
mod dashboard;
mod health_routes;
#[cfg(feature = "sessions")]
mod library_session;
mod mcp_route;
mod merchant;
mod merchant_keys;
mod metrics_routes;
mod session;
mod state;
pub use state::NodeState;
mod terms;
#[cfg(feature = "webhook")]
mod webhook_config;
#[cfg(feature = "websocket")]
mod websocket;
#[cfg(test)]
use terms::{resolve_invoice_fees_with_signed, CreatePaymentReq};
#[cfg(feature = "blacklist-monitor")]
mod blacklist;
#[cfg(all(test, feature = "blacklist-monitor"))]
#[path = "api/blacklist_tests/tests.rs"]
mod blacklist_tests;
#[cfg(feature = "card-onramp")]
mod card_onramp;
#[cfg(feature = "invoice")]
mod checkout;
#[cfg(feature = "fiat")]
mod fiat;
#[cfg(feature = "payouts")]
mod foundation_payouts;
#[cfg(feature = "offramp")]
mod offramp;
#[cfg(feature = "offramp")]
mod offramp_connection;
#[cfg(all(test, feature = "offramp"))]
#[path = "api/offramp_tests/tests.rs"]
mod offramp_tests;
#[cfg(feature = "onramp-embed")]
mod onramp_embed;
#[cfg(feature = "remote-patch")]
mod remote_patch;
#[cfg(feature = "shopify")]
mod shopify;
#[cfg(feature = "shopify")]
mod shopify_webhook;
#[cfg(feature = "fiat")]
mod unified_checkout;
#[cfg(all(feature = "fiat", feature = "wallet-registry"))]
mod wallet_registry;
#[cfg(feature = "shopify")]
pub use shopify::ShopifyAppConfig;
#[cfg(all(feature = "fiat", feature = "wallet-registry"))]
pub(crate) use wallet_registry::record_fee_pull_on_confirm;
#[cfg(feature = "smart-bridge")]
mod smart_bridge;
#[cfg(feature = "sweeper")]
mod sweep;
mod sweep_settings;
#[cfg(test)]
use session::auth_response;
#[cfg(any(feature = "invoice", feature = "escrow", test))]
use session::resolve_chain_token;
use session::{delete_secret_ref, err, extract_cookie, logout, refresh_session, require_auth};
pub use session::{SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
#[cfg(all(test, feature = "sweeper"))]
use sweep::{required_confirm_tx_hash, ConfirmSweepReq};
#[cfg(test)]
use sweeproute_core::evm::parse_bytes32;
pub fn build_router(state: Arc<NodeState>) -> Router {
    let cors = metrics_routes::cors_layer(state.allowed_origin.as_deref());
    let modules = state.modules;
    let mut router = Router::new()
        .route("/health", get(health_routes::health))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/refresh", post(refresh_session));
    router = account::mount_account_routes(health_routes::mount_analytics_routes(router, modules));
    router = merchant::mount_project_routes(metrics_routes::mount_metrics_routes(router));
    let mut router = mcp_route::mount_mcp_routes(router, &state);
    #[cfg(feature = "payouts")]
    let mut router = foundation_payouts::mount_payout_routes(router, modules);
    #[cfg(feature = "remote-patch")]
    let mut router = remote_patch::mount_remote_patch_routes(router, modules);
    #[cfg(feature = "blacklist-monitor")]
    let mut router = blacklist::mount_blacklist_routes(router);
    #[cfg(feature = "card-onramp")]
    let mut router = card_onramp::mount_card_onramp_routes(router);
    #[cfg(feature = "smart-bridge")]
    let mut router = smart_bridge::mount_smart_bridge_routes(router);
    #[cfg(feature = "fiat")]
    let mut router = fiat::mount_fiat_routes(router);
    #[cfg(feature = "fiat")]
    let mut router = unified_checkout::mount_unified_checkout_routes(router);
    #[cfg(feature = "onramp-embed")]
    let mut router = onramp_embed::mount_onramp_embed_routes(router);
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    let mut router = wallet_registry::mount_wallet_registry_routes(router);
    #[cfg(feature = "offramp")]
    let mut router = offramp::mount_offramp_routes(router);
    #[cfg(feature = "shopify")]
    let mut router = shopify::mount_shopify_routes(router);
    if modules.is_enabled(Module::ConfigSync) {
        router = health_routes::mount_config_sync_routes(router);
    }
    #[cfg(feature = "watcher")]
    if modules.is_enabled(Module::Watcher) {
        router = router.route("/api/watcher/status", get(merchant::watcher_status));
    }
    if modules.is_enabled(Module::Dashboard) {
        router = router.route("/api/overview", get(dashboard::overview));
    }
    #[cfg(feature = "escrow")]
    if modules.is_enabled(Module::Escrow) {
        router = router.route("/api/escrow", get(dashboard::escrow_rows));
    }
    #[cfg(feature = "webhook")]
    if modules.is_enabled(Module::Webhook) {
        router = router
            .route(
                "/api/projects/{id}/webhook",
                put(webhook_config::update_project_webhook),
            )
            .route(
                "/api/webhooks/deliveries",
                get(webhook_config::list_webhook_deliveries),
            )
            .route(
                "/api/webhooks/deliveries/{id}/retry",
                post(webhook_config::retry_webhook_delivery),
            );
    }
    #[cfg(feature = "sweeper")]
    if modules.is_enabled(Module::Sweeper) {
        router = router
            .route(
                "/api/projects/{id}/sweep-settings",
                get(sweep_settings::list_sweep_settings).put(sweep_settings::upsert_sweep_setting),
            )
            .route("/api/sweeps", get(sweep::list_sweeps))
            .route("/api/sweeps/trigger", post(sweep::trigger_sweep))
            .route(
                "/api/sweeps/{id}/submitted",
                post(sweep::mark_sweep_submitted),
            )
            .route(
                "/api/sweeps/{id}/confirmed",
                post(sweep::mark_sweep_confirmed),
            )
            .route("/api/sweeps/{id}/requeue", post(sweep::requeue_sweep));
    }
    #[cfg(feature = "invoice")]
    if modules.is_enabled(Module::Invoice) {
        router = router
            .route(
                "/api/payments",
                get(checkout::list_payments).post(merchant::create_payment),
            )
            .route("/api/checkout/{id}", get(checkout::public_checkout))
            .route(
                "/api/checkout/{id}/qr.svg",
                get(checkout::public_checkout_qr_svg),
            );
    }
    #[cfg(feature = "backup")]
    if modules.is_enabled(Module::Backup) {
        router = router.route("/api/backup/status", get(health_routes::backup_status));
    }
    #[cfg(feature = "alerts")]
    if modules.is_enabled(Module::Alerts) {
        router = router.route("/api/alerts", get(health_routes::alerts));
    }
    if modules.is_enabled(Module::MerchantApi) {
        router = router.route(
            "/api/v1/invoices",
            post(merchant::create_payment_via_api_key),
        );
    }
    #[cfg(feature = "dashboard")]
    if modules.is_enabled(Module::Dashboard) {
        router = router.fallback(dashboard::serve_spa);
    }
    #[cfg(feature = "websocket")]
    let router = websocket::mount(router);
    #[cfg(feature = "sessions")]
    let router = library_session::apply(router, &state);
    #[cfg(feature = "ratelimit")]
    let router = crate::ratelimit::attach(router);
    router
        .layer(cors)
        .layer(map_response(metrics_routes::add_security_headers))
        .layer((
            TraceLayer::new_for_http(),
            from_fn(metrics_routes::metrics_middleware),
        ))
        .with_state(state)
}
#[cfg(test)]
mod tests;
