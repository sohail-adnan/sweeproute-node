//! Hardened HTTP API + embedded SPA for `sweeproute-node` (setup token, RBAC,
//! TOTP replay prevention, tenant isolation, webhook SSRF guard, CSP/CORS).

use std::{collections::HashMap, sync::Arc};

#[cfg(test)]
use axum::http::StatusCode;
use axum::http::{HeaderValue, header};
use axum::{
    Router,
    response::Response,
    routing::{get, post, put},
};
#[cfg(test)]
use merchant::{
    ApiInvoiceReq, create_payment_inner, default_fee_payer, default_rate, default_status,
    default_wait, default_zero,
};
use sweeproute_core::evm::format_eip55;
#[cfg(any(feature = "escrow", test))]
use sweeproute_core::evm::parse_address;
use sweeproute_core::evm::{Address, Bytes32};
#[cfg(test)]
use sweeproute_core::evm::{DepositTerms, ZERO_ADDRESS};
#[cfg(test)]
use sweeproute_core::fees::{SplitRequest, quote_split};
use sweeproute_core::ratelimit::RateLimiter;
use sweeproute_modules::Module;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
#[cfg(test)]
use uuid::Uuid;

pub(crate) use crate::ssrf::is_safe_webhook_url;
use crate::{
    auth::{
        can_create_invoices, can_manage_projects, hash_password, random_hex, sha256_hex,
        totp_enrollment, verify_password, verify_totp_disable, verify_totp_hex_step,
    },
    cloud::CloudFailoverClient,
    db::NodeDb,
    secrets::{FileSecretProvider, SecretProvider},
};

#[cfg(feature = "escrow")]
use crate::escrow::fetch_pending_escrow;

mod account;
mod health_routes;
use health_routes::health;
mod dashboard;
mod merchant;
mod session;
mod terms;
#[cfg(feature = "webhook")]
mod webhook_config;
#[cfg(test)]
use terms::{CreatePaymentReq, resolve_invoice_fees_with_signed};

#[cfg(feature = "invoice")]
mod checkout;
#[cfg(feature = "foundation-payouts")]
mod foundation_payouts;
#[cfg(feature = "sweeper")]
mod sweep;
#[cfg(all(test, feature = "sweeper"))]
use sweep::{ConfirmSweepReq, required_confirm_tx_hash};
#[cfg(test)]
use sweeproute_core::evm::parse_bytes32;

#[cfg(test)]
use session::auth_response;
#[cfg(any(feature = "invoice", feature = "escrow", test))]
use session::resolve_chain_token;
pub use session::{SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use session::{delete_secret_ref, err, extract_cookie, logout, refresh_session, require_auth};

pub struct NodeState {
    pub db: NodeDb,
    pub secrets: Arc<FileSecretProvider>,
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
}

pub fn build_router(state: Arc<NodeState>) -> Router {
    let cors = match state
        .allowed_origin
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(o) => o
            .parse::<HeaderValue>()
            .map_or_else(|_| CorsLayer::new(), |hv| CorsLayer::new().allow_origin(hv)),
        None => CorsLayer::new(), // No wildcard CORS `*`
    };
    let modules = state.modules;

    // Core routes always mount: health, authentication and projects.
    // Every optional module mounts its routes only while it is enabled
    // (CONTRACTS.md C28); a disabled module answers 404, never a stub.
    let mut router = Router::new()
        .route("/health", get(health))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/refresh", post(refresh_session));
    router = account::mount_account_routes(router);
    router = merchant::mount_project_routes(router);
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
                get(merchant::list_sweep_settings).put(merchant::upsert_sweep_setting),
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
    #[cfg(feature = "foundation-payouts")]
    if modules.is_enabled(Module::FoundationPayouts) {
        router = router
            .route(
                "/api/foundation/payouts",
                get(foundation_payouts::list_payouts).post(foundation_payouts::create_payout),
            )
            .route(
                "/api/foundation/payouts/{id}",
                get(foundation_payouts::get_payout),
            )
            .route(
                "/api/foundation/payouts/{id}/approve",
                post(foundation_payouts::approve_payout),
            )
            .route(
                "/api/foundation/payouts/{id}/submit",
                post(foundation_payouts::submit_payout),
            )
            .route(
                "/api/foundation/payouts/{id}/otp/verify",
                post(foundation_payouts::verify_otp),
            )
            .route(
                "/api/foundation/recipients",
                get(foundation_payouts::list_recipients).post(foundation_payouts::add_recipient),
            )
            .route(
                "/api/foundation/recipients/allowlist",
                get(foundation_payouts::get_allowlist),
            );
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
    router
        .layer(cors)
        .layer(axum::middleware::map_response(add_security_headers))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn add_security_headers(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'"),
    );
    resp
}

#[cfg(test)]
mod tests;
