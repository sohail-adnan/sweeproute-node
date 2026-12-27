//! Hardened HTTP API + embedded SPA (`rust-embed`) for `sweeproute-node`.
//! Fixes Issue #1: setup token, strict RBAC, API key auth, TOTP replay prevention, pinned token
//! allowlist, non-seizing invoice validation, tenant-isolated sweep lifecycle, webhook SSRF guard,
//! CSP/security headers, and restricted CORS.

use std::{collections::HashMap, sync::Arc};

use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::Response,
    routing::{get, post, put},
    Json, Router,
};
#[cfg(feature = "dashboard")]
use axum::{http::Uri, response::IntoResponse};
#[cfg(test)]
use merchant::{
    create_payment_inner, default_fee_payer, default_rate, default_status, default_wait,
    default_zero, ApiInvoiceReq,
};
#[cfg(feature = "dashboard")]
use rust_embed::Embed;
use serde_json::{json, Value};
use sweeproute_core::evm::format_eip55;
#[cfg(any(feature = "escrow", test))]
use sweeproute_core::evm::parse_address;
use sweeproute_core::evm::{Address, Bytes32};
#[cfg(test)]
use sweeproute_core::evm::{DepositTerms, ZERO_ADDRESS};
#[cfg(test)]
use sweeproute_core::fees::{quote_split, SplitRequest};
use sweeproute_core::ratelimit::RateLimiter;
use sweeproute_modules::Module;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
#[cfg(test)]
use uuid::Uuid;

use crate::{
    auth::{
        can_create_invoices, can_manage_projects, hash_password, random_hex, sha256_hex,
        totp_enrollment, verify_password, verify_totp_disable, verify_totp_hex_step,
    },
    cloud::CloudFailoverClient,
    db::NodeDb,
    health::{detailed_health_body, health_access, public_health_body, HealthAccess},
    secrets::FileSecretProvider,
    webhooks::is_safe_webhook_url,
};

#[cfg(feature = "escrow")]
use crate::escrow::fetch_pending_escrow;

mod account;
mod dashboard;
mod merchant;
mod session;
mod terms;
mod webhook_config;
#[cfg(test)]
use terms::{resolve_invoice_fees, CreatePaymentReq};

#[cfg(feature = "invoice")]
mod checkout;
mod sweep;
#[cfg(test)]
use sweep::{required_confirm_tx_hash, ConfirmSweepReq};
#[cfg(test)]
use sweeproute_core::evm::parse_bytes32;

#[cfg(test)]
use session::auth_response;
#[cfg(any(feature = "invoice", feature = "escrow", test))]
use session::resolve_chain_token;
use session::{delete_secret_ref, err, extract_cookie, logout, refresh_session, require_auth};
pub use session::{SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};

#[cfg(feature = "dashboard")]
#[derive(Embed)]
#[folder = "web/"]
struct WebAssets;

pub struct NodeState {
    pub db: NodeDb,
    pub secrets: Arc<FileSecretProvider>,
    pub setup_token: Option<String>,
    pub allowed_origin: Option<String>,
    pub session_secret: Vec<u8>,
    pub init_code_hash: Bytes32,
    pub factories: HashMap<u64, Address>,
    pub bsc_testnet_usdt: Option<String>,
    pub chain_rpcs: HashMap<u64, crate::watcher::ChainRpcConfig>,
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
        .route("/api/auth/setup-status", get(account::setup_status))
        .route("/api/auth/setup", post(account::setup_root))
        .route("/api/auth/login", post(account::login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/refresh", post(refresh_session))
        .route("/api/auth/totp/setup", post(account::totp_setup))
        .route("/api/auth/totp/verify", post(account::totp_verify))
        .route("/api/auth/totp/disable", post(account::totp_disable))
        .route("/api/users", post(account::invite_user))
        .route(
            "/api/projects",
            get(merchant::list_projects).post(merchant::create_project),
        );
    if modules.is_enabled(Module::ConfigSync) {
        router = router.route("/api/cloud/status", get(cloud_status));
    }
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
    if modules.is_enabled(Module::MerchantApi) {
        router = router.route(
            "/api/v1/invoices",
            post(merchant::create_payment_via_api_key),
        );
    }
    #[cfg(feature = "dashboard")]
    if modules.is_enabled(Module::Dashboard) {
        router = router.fallback(serve_spa);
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

/// C15: public health is exactly `{"status":"ok"}` (minimal 503 body when
/// the database is down). Component detail requires a valid session;
/// supplied-but-invalid credentials are rejected, never downgraded.
async fn health(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let has_credentials =
        headers.contains_key("authorization") || extract_cookie(&headers, "sr_session").is_some();
    let access = health_access(
        has_credentials,
        has_credentials && require_auth(&state, &headers).await.is_ok(),
    );
    if access == HealthAccess::Reject {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "invalid or expired session token",
        ));
    }
    let db_ok = state.db.health().await;
    let code = if db_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = match access {
        HealthAccess::Detailed => {
            let chains: Vec<u64> = state.factories.keys().copied().collect();
            detailed_health_body(db_ok, &chains)
        }
        _ => public_health_body(db_ok),
    };
    Ok((code, Json(body)))
}

/// C15: cloud endpoint URLs are internal topology; authenticated only.
#[cfg_attr(not(feature = "config-sync"), allow(dead_code))]
async fn cloud_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;
    Ok(Json(json!(state.cloud.probe().await)))
}

#[cfg(feature = "dashboard")]
async fn serve_spa(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let asset = if path.is_empty() {
        WebAssets::get("index.html")
    } else {
        WebAssets::get(path).or_else(|| WebAssets::get("index.html"))
    };
    match asset {
        Some(content) => {
            let mime = if path.is_empty() || !path.contains('.') {
                "text/html; charset=utf-8".to_string()
            } else {
                mime_guess::from_path(path)
                    .first_or_octet_stream()
                    .to_string()
            };
            ([(header::CONTENT_TYPE, mime)], content.data).into_response()
        }
        None => (StatusCode::NOT_FOUND, "UI asset not found").into_response(),
    }
}

#[cfg(test)]
mod tests;
