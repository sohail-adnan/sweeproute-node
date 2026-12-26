//! Hardened HTTP API + embedded SPA (`rust-embed`) for `sweeproute-node`.
//! Fixes Issue #1: setup token, strict RBAC, API key auth, TOTP replay prevention, pinned token
//! allowlist, non-seizing invoice validation, tenant-isolated sweep lifecycle, webhook SSRF guard,
//! CSP/security headers, and restricted CORS.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{json, Value};
use sweeproute_core::constants::{
    pinned_token_for_chain, MAX_PLATFORM_FEE_BPS, MAX_PLATFORM_FLAT_USD_MICROS,
};
use sweeproute_core::evm::{
    derive_deposit_address, derive_invoice_order_id, format_bytes32, format_eip55, parse_address,
    parse_bytes32, Address, Bytes32, DepositTerms, ZERO_ADDRESS,
};
use sweeproute_core::fees::{quote_split, SplitRequest};
use sweeproute_core::ratelimit::RateLimiter;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use subtle::ConstantTimeEq;

use crate::{
    auth::{
        can_create_invoices, can_manage_projects, hash_password, issue_session_token, random_hex,
        sha256_hex, totp_enrollment, verify_password, verify_session_token, verify_totp_disable,
        verify_totp_hex_step, SessionClaims,
    },
    cloud::CloudFailoverClient,
    db::{NodeDb, RefreshRotate},
    escrow::fetch_pending_escrow,
    health::{detailed_health_body, health_access, public_health_body, HealthAccess},
    secrets::{FileSecretProvider, SecretRef},
    webhooks::is_safe_webhook_url,
};

#[derive(Embed)]
#[folder = "web/"]
struct WebAssets;

pub struct NodeState {
    pub db: NodeDb,
    pub secrets: Arc<FileSecretProvider>,
    pub valkey_url: Option<String>,
    pub setup_token: Option<String>,
    pub allowed_origin: Option<String>,
    pub session_secret: Vec<u8>,
    pub init_code_hash: Bytes32,
    pub factories: HashMap<u64, Address>,
    pub bsc_testnet_usdt: Option<String>,
    pub chain_rpcs: HashMap<u64, crate::watcher::ChainRpcConfig>,
    pub chain_integrity: HashMap<u64, crate::integrity::ChainIntegrityStatus>,
    pub allow_dev_defaults: bool,
    pub cloud: CloudFailoverClient,
    pub rate_limiter: Arc<std::sync::Mutex<RateLimiter>>,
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

    Router::new()
        .route("/health", get(health))
        .route("/api/cloud/status", get(cloud_status))
        .route("/api/watcher/status", get(watcher_status))
        .route("/api/auth/setup-status", get(setup_status))
        .route("/api/auth/setup", post(setup_root))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/refresh", post(refresh_session))
        .route("/api/auth/totp/setup", post(totp_setup))
        .route("/api/auth/totp/verify", post(totp_verify))
        .route("/api/auth/totp/disable", post(totp_disable))
        .route("/api/users", post(invite_user))
        .route("/api/overview", get(overview))
        .route("/api/escrow", get(escrow_rows))
        .route("/api/projects", get(list_projects).post(create_project))
        .route("/api/projects/{id}/webhook", put(update_project_webhook))
        .route(
            "/api/projects/{id}/sweep-settings",
            get(list_sweep_settings).put(upsert_sweep_setting),
        )
        .route("/api/payments", get(list_payments).post(create_payment))
        .route("/api/v1/invoices", post(create_payment_via_api_key))
        .route("/api/sweeps", get(list_sweeps))
        .route("/api/sweeps/trigger", post(trigger_sweep))
        .route("/api/sweeps/{id}/submitted", post(mark_sweep_submitted))
        .route("/api/sweeps/{id}/confirmed", post(mark_sweep_confirmed))
        .route("/api/sweeps/{id}/requeue", post(requeue_sweep))
        .route("/api/webhooks/deliveries", get(list_webhook_deliveries))
        .route(
            "/api/webhooks/deliveries/{id}/retry",
            post(retry_webhook_delivery),
        )
        .route("/api/checkout/{id}", get(public_checkout))
        .route("/api/checkout/{id}/qr.svg", get(public_checkout_qr_svg))
        .fallback(serve_spa)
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

fn err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

fn check_rate_limit(state: &NodeState, key: &str) -> Result<(), (StatusCode, Json<Value>)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let ok = state
        .rate_limiter
        .lock()
        .is_ok_and(|mut rl| rl.allow(key, now));
    if !ok {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded"));
    }
    Ok(())
}

fn check_totp_rate_limit(
    state: &NodeState,
    headers: &HeaderMap,
) -> Result<(), (StatusCode, Json<Value>)> {
    let raw = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .or_else(|| extract_cookie(headers, "sr_session"))
        .ok_or_else(|| {
            err(
                StatusCode::UNAUTHORIZED,
                "missing session cookie or bearer token",
            )
        })?;
    let claims = verify_session_token(&state.session_secret, raw)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid or expired session token"))?;
    check_rate_limit(state, &format!("auth:totp:{}", claims.user_id))
}

/// Access tokens are short-lived; the rotating refresh token (issue #30)
/// carries the long session and can revoke the whole family on replay.
const ACCESS_TOKEN_TTL_SECS: u64 = 900;
const REFRESH_TOKEN_TTL_DAYS: i64 = 30;

fn cookie_header(name: &str, value: &str, path: &str, max_age: u64) -> HeaderValue {
    let secure = std::env::var("COOKIE_SECURE").is_ok_and(|v| v == "true");
    let mut val =
        format!("{name}={value}; HttpOnly; SameSite=Strict; Path={path}; Max-Age={max_age}");
    if secure {
        val.push_str("; Secure");
    }
    HeaderValue::from_str(&val)
        .unwrap_or_else(|_| HeaderValue::from_static("sr_session=; HttpOnly; Path=/; Max-Age=0"))
}

fn session_cookie_header(token: &str) -> HeaderValue {
    cookie_header("sr_session", token, "/", ACCESS_TOKEN_TTL_SECS)
}

fn refresh_cookie_header(token: &str) -> HeaderValue {
    cookie_header(
        "sr_refresh",
        token,
        "/api/auth",
        (REFRESH_TOKEN_TTL_DAYS as u64) * 86_400,
    )
}

fn clear_auth_cookies(resp: &mut Response) {
    resp.headers_mut()
        .append(header::SET_COOKIE, cookie_header("sr_session", "", "/", 0));
    resp.headers_mut().append(
        header::SET_COOKIE,
        cookie_header("sr_refresh", "", "/api/auth", 0),
    );
}

fn new_refresh_token() -> String {
    format!("sr_refresh_{}", random_hex(32))
}

fn issue_access_token(
    state: &NodeState,
    user_id: Uuid,
    tenant_id: Uuid,
    email: &str,
    role: &str,
    family_id: Uuid,
) -> Result<String, (StatusCode, Json<Value>)> {
    let exp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + ACCESS_TOKEN_TTL_SECS;
    issue_session_token(
        &state.session_secret,
        &SessionClaims {
            user_id,
            tenant_id,
            email: email.to_string(),
            role: role.to_string(),
            exp,
            family_id: Some(family_id),
        },
    )
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))
}

/// Starts a new session family and returns (access token, refresh token).
async fn issue_auth_pair(
    state: &NodeState,
    user_id: Uuid,
    tenant_id: Uuid,
    email: &str,
    role: &str,
) -> Result<(String, String), (StatusCode, Json<Value>)> {
    let refresh = new_refresh_token();
    let family_id = state
        .db
        .create_refresh_family(
            tenant_id,
            user_id,
            &sha256_hex(&refresh),
            REFRESH_TOKEN_TTL_DAYS,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let access = issue_access_token(state, user_id, tenant_id, email, role, family_id)?;
    Ok((access, refresh))
}

fn auth_response(status: StatusCode, mut body: Value, access: &str, refresh: &str) -> Response {
    if let Some(obj) = body.as_object_mut() {
        obj.insert("token".to_string(), json!(access));
        // Refresh token is cookie-only (HttpOnly): putting the long-lived
        // token in JSON defeats httpOnly against XSS/log capture.
        obj.insert("expiresIn".to_string(), json!(ACCESS_TOKEN_TTL_SECS));
    }
    let mut resp = (status, Json(body)).into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, session_cookie_header(access));
    resp.headers_mut()
        .append(header::SET_COOKIE, refresh_cookie_header(refresh));
    resp
}

fn extract_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim() == name && !v.trim().is_empty() {
                return Some(v.trim());
            }
        }
    }
    None
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RefreshReq {
    #[serde(default)]
    refresh_token: Option<String>,
}

fn presented_refresh_token(headers: &HeaderMap, body: Option<&Json<RefreshReq>>) -> Option<String> {
    body.and_then(|Json(b)| b.refresh_token.as_deref())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .or_else(|| extract_cookie(headers, "sr_refresh").map(str::to_string))
}

/// Rotates the refresh token (issue #30). Replaying an already-rotated token
/// revokes the whole session family in the DB layer; the response stays a
/// generic 401 so an attacker learns nothing beyond "invalid".
async fn refresh_session(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    body: Option<Json<RefreshReq>>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    let presented = presented_refresh_token(&headers, body.as_ref())
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid refresh token"))?;
    check_rate_limit(
        &state,
        &format!("auth:refresh:{}", &sha256_hex(&presented)[..12]),
    )?;
    let next_refresh = new_refresh_token();
    let outcome = state
        .db
        .rotate_refresh_token(&sha256_hex(&presented), &sha256_hex(&next_refresh))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    match outcome {
        RefreshRotate::Rotated(session) => {
            let access = issue_access_token(
                &state,
                session.user_id,
                session.tenant_id,
                &session.email,
                &session.role,
                session.family_id,
            )?;
            Ok(auth_response(
                StatusCode::OK,
                json!({ "user": { "id": session.user_id, "email": session.email, "role": session.role, "totpEnabled": session.totp_enabled } }),
                &access,
                &next_refresh,
            ))
        }
        RefreshRotate::Invalid | RefreshRotate::Replay => {
            Err(err(StatusCode::UNAUTHORIZED, "invalid refresh token"))
        }
    }
}

async fn logout(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    body: Option<Json<RefreshReq>>,
) -> Response {
    // Revoke the whole family so neither token works after logout.
    if let Some(refresh) = presented_refresh_token(&headers, body.as_ref()) {
        state
            .db
            .revoke_refresh_family_by_token(&sha256_hex(&refresh), "logout")
            .await;
    } else if let Some(raw) = extract_cookie(&headers, "sr_session") {
        if let Some(claims) = verify_session_token(&state.session_secret, raw) {
            if let Some(family_id) = claims.family_id {
                state.db.revoke_refresh_family(family_id, "logout").await;
            }
        }
    }
    let mut resp = Json(json!({ "ok": true })).into_response();
    clear_auth_cookies(&mut resp);
    resp
}

async fn require_auth(
    state: &NodeState,
    headers: &HeaderMap,
) -> Result<SessionClaims, (StatusCode, Json<Value>)> {
    let raw = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .or_else(|| extract_cookie(headers, "sr_session"))
        .ok_or_else(|| {
            err(
                StatusCode::UNAUTHORIZED,
                "missing session cookie or bearer token",
            )
        })?;
    let claims = verify_session_token(&state.session_secret, raw)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid or expired session token"))?;
    // Family must still be live: replay/logout revocation kills access
    // tokens too, and pre-#30 tokens without a family are not accepted.
    let family_id = claims
        .family_id
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid or expired session token"))?;
    if !state
        .db
        .session_family_active(family_id, claims.user_id)
        .await
    {
        return Err(err(StatusCode::UNAUTHORIZED, "session revoked"));
    }
    Ok(claims)
}

/// Resolves a user's TOTP secret from the provider via its database
/// reference. Fail-closed: a missing reference or file is an error naming
/// the reference only, never a value (CONTRACTS.md C13).
fn resolve_totp_secret(
    state: &NodeState,
    user: &crate::db::UserRow,
) -> Result<secrecy::SecretString, (StatusCode, Json<Value>)> {
    let raw = user.totp_secret_ref.as_deref().ok_or_else(|| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "TOTP secret reference missing (fail-closed)",
        )
    })?;
    resolve_secret_ref(state, raw, user.totp_secret_fingerprint.as_deref())
}

fn resolve_secret_ref(
    state: &NodeState,
    raw: &str,
    fingerprint: Option<&str>,
) -> Result<secrecy::SecretString, (StatusCode, Json<Value>)> {
    let reference = SecretRef::parse(raw).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let fingerprint = fingerprint.ok_or_else(|| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "secret {} fingerprint missing (fail-closed)",
                reference.as_str()
            ),
        )
    })?;
    state
        .secrets
        .get_verified(&reference, fingerprint)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))
}

fn delete_secret_ref(state: &NodeState, raw: &str) {
    match SecretRef::parse(raw) {
        Ok(reference) => {
            if let Err(error) = state.secrets.delete(&reference) {
                tracing::warn!(
                    reference = %reference.as_str(),
                    error = %error,
                    "unable to remove secret file"
                );
            }
        }
        Err(error) => tracing::warn!(error = %error, "unable to parse replaced secret reference"),
    }
}

fn resolve_chain_token(
    state: &NodeState,
    chain_id: u64,
) -> Result<(String, &'static str, u8), (StatusCode, Json<Value>)> {
    if let Some((addr, sym, dec)) = pinned_token_for_chain(chain_id) {
        return Ok((addr.to_string(), sym, dec));
    }
    if chain_id == 97 {
        if let Some(addr) = state
            .bsc_testnet_usdt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            let norm = format_eip55(
                &parse_address(addr)
                    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
            );
            return Ok((norm, "USDT", 18));
        }
    }
    Err(err(
        StatusCode::BAD_REQUEST,
        format!("chainId {chain_id} has no allowlisted v1 token configured"),
    ))
}

async fn check_valkey(url: Option<&str>) -> bool {
    let Some(u) = url else { return false };
    let Ok(client) = redis::Client::open(u) else {
        return false;
    };
    let Ok(mut conn) = client.get_connection_manager().await else {
        return false;
    };
    redis::cmd("PING")
        .query_async::<String>(&mut conn)
        .await
        .is_ok_and(|s| s == "PONG")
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
            let vk = check_valkey(state.valkey_url.as_deref()).await;
            let chains: Vec<u64> = state.factories.keys().copied().collect();
            detailed_health_body(db_ok, vk, &chains)
        }
        _ => public_health_body(db_ok),
    };
    Ok((code, Json(body)))
}

/// C15: cloud endpoint URLs are internal topology; authenticated only.
async fn cloud_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;
    Ok(Json(json!(state.cloud.probe().await)))
}

async fn setup_status(
    State(state): State<Arc<NodeState>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let initialized = state
        .db
        .has_root_user()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        json!({ "initialized": initialized, "requiresSetupToken": state.setup_token.is_some() }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetupReq {
    setup_token: String,
    tenant_name: String,
    mode: String,
    #[serde(default)]
    operator_collector: Option<String>,
    email: String,
    password: String,
}

async fn setup_root(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<SetupReq>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    check_rate_limit(&state, "auth:setup")?;
    let expected = state
        .setup_token
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            err(
                StatusCode::FORBIDDEN,
                "SETUP_TOKEN not configured on server",
            )
        })?;
    if !bool::from(
        body.setup_token
            .trim()
            .as_bytes()
            .ct_eq(expected.as_bytes()),
    ) {
        return Err(err(StatusCode::FORBIDDEN, "invalid setup token"));
    }
    if state
        .db
        .has_root_user()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(
            StatusCode::CONFLICT,
            "root account already initialized",
        ));
    }
    if !matches!(body.mode.as_str(), "merchant" | "operator" | "hybrid") {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "mode must be merchant, operator, or hybrid",
        ));
    }
    if body.password.len() < 12 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "password must be at least 12 characters",
        ));
    }
    let op_addr = match body
        .operator_collector
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        Some(s) => format_eip55(
            &parse_address(s).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?,
        ),
        None => format_eip55(&ZERO_ADDRESS),
    };
    let hash =
        hash_password(&body.password).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let (tenant, user) = state
        .db
        .create_initial_setup(
            body.tenant_name.trim(),
            &body.mode,
            &op_addr,
            body.email.trim(),
            &hash,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    state
        .db
        .write_audit(
            tenant.id,
            Some(user.id),
            "root.initialized",
            json!({ "mode": body.mode }),
        )
        .await;
    let (token, refresh) =
        issue_auth_pair(&state, user.id, tenant.id, &user.email, &user.role).await?;
    Ok(auth_response(
        StatusCode::CREATED,
        json!({ "tenant": tenant }),
        &token,
        &refresh,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginReq {
    email: String,
    password: String,
    #[serde(default)]
    totp_code: Option<String>,
}

async fn login(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<LoginReq>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    check_rate_limit(
        &state,
        &format!("auth:login:{}", body.email.trim().to_lowercase()),
    )?;
    let user = state
        .db
        .find_user_by_email(body.email.trim())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid credentials"))?;

    if !verify_password(&body.password, &user.password_hash) {
        return Err(err(StatusCode::UNAUTHORIZED, "invalid credentials"));
    }
    if user.totp_enabled {
        let code = body.totp_code.as_deref().unwrap_or("");
        let secret = resolve_totp_secret(&state, &user)?;
        let matched_step = verify_totp_hex_step(
            secrecy::ExposeSecret::expose_secret(&secret),
            code,
            user.last_totp_step,
        )
        .ok_or_else(|| {
            err(
                StatusCode::UNAUTHORIZED,
                "valid fresh 6-digit TOTP code required",
            )
        })?;
        // Atomic step claim: concurrent replay of the same code loses here.
        if !state
            .db
            .update_last_totp_step(user.id, matched_step)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        {
            return Err(err(StatusCode::UNAUTHORIZED, "TOTP code already used"));
        }
    }

    let (token, refresh) =
        issue_auth_pair(&state, user.id, user.tenant_id, &user.email, &user.role).await?;
    Ok(auth_response(
        StatusCode::OK,
        json!({ "user": { "id": user.id, "email": user.email, "role": user.role, "totpEnabled": user.totp_enabled } }),
        &token,
        &refresh,
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TotpSetupReq {
    password: String,
    #[serde(default)]
    current_code: Option<String>,
}

async fn totp_setup(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TotpSetupReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_totp_rate_limit(&state, &headers)?;
    let claims = require_auth(&state, &headers).await?;
    let user = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "user not found"))?;
    if !verify_password(&body.password, &user.password_hash) {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "current password required to configure 2FA",
        ));
    }
    if user.totp_enabled {
        let existing = resolve_totp_secret(&state, &user)?;
        let step = verify_totp_disable(
            true,
            secrecy::ExposeSecret::expose_secret(&existing),
            body.current_code.as_deref(),
            user.last_totp_step,
        )
        .ok_or_else(|| {
            err(
                StatusCode::UNAUTHORIZED,
                "current valid 6-digit TOTP code required to replace enabled 2FA",
            )
        })?;
        if !state
            .db
            .update_last_totp_step(user.id, step)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        {
            return Err(err(StatusCode::UNAUTHORIZED, "TOTP code already used"));
        }
    }
    let secret_hex = random_hex(20);
    let (base32, otpauth) = totp_enrollment(&hex::decode(&secret_hex).unwrap(), &claims.email);
    // Unique provider name per generation: staging/promoting never
    // overwrites the file the active reference points at.
    let (reference, fingerprint) = state
        .secrets
        .put(
            &format!("totp-{}-{}", claims.user_id, random_hex(8)),
            &secrecy::SecretString::from(secret_hex),
        )
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if user.totp_enabled {
        // Replace: stage pending (ref+fingerprint+10m expiry in DB, value
        // only in provider). Old 2FA stays active until verify promotes.
        state
            .db
            .stage_totp_pending_secret_ref(claims.user_id, reference.as_str(), &fingerprint)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if let Some(old_pending) = user.totp_pending_secret_ref.as_deref() {
            delete_secret_ref(&state, old_pending);
        }
        return Ok(Json(json!({
            "base32Secret": base32, "otpauthUri": otpauth,
            "pending": true, "pendingExpiresInSecs": 600
        })));
    }
    state
        .db
        .save_totp_secret_ref(
            claims.user_id,
            Some((reference.as_str(), &fingerprint)),
            false,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        json!({ "base32Secret": base32, "otpauthUri": otpauth, "pending": false }),
    ))
}

#[derive(Deserialize)]
struct TotpVerifyReq {
    code: String,
}

async fn totp_verify(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TotpVerifyReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_totp_rate_limit(&state, &headers)?;
    let claims = require_auth(&state, &headers).await?;
    let user = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "user not found"))?;
    if let Some(pending_ref) = user.totp_pending_secret_ref.clone() {
        let unexpired = user
            .totp_pending_expires_at
            .is_some_and(|exp| exp > time::OffsetDateTime::now_utc());
        if !unexpired {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "pending TOTP replacement expired; run totp/setup again",
            ));
        }
        let pending_secret = resolve_secret_ref(
            &state,
            &pending_ref,
            user.totp_pending_secret_fingerprint.as_deref(),
        )?;
        let step = verify_totp_hex_step(
            secrecy::ExposeSecret::expose_secret(&pending_secret),
            &body.code,
            user.last_totp_step,
        )
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid or replayed TOTP code"))?;
        // Atomic: bound pending ref + unexpired + step claim in one UPDATE.
        if !state
            .db
            .promote_totp_pending_secret_ref(claims.user_id, &pending_ref, step)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "TOTP code already used or pending replacement superseded",
            ));
        }
        if let Some(old_ref) = user.totp_secret_ref.as_deref() {
            delete_secret_ref(&state, old_ref);
        }
        state
            .db
            .write_audit(
                claims.tenant_id,
                Some(claims.user_id),
                "totp.replaced",
                json!({}),
            )
            .await;
        return Ok(Json(json!({ "totpEnabled": true })));
    }
    let reference = user
        .totp_secret_ref
        .clone()
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "run totp/setup first"))?;
    let secret_hex = resolve_totp_secret(&state, &user)?;
    let step = verify_totp_hex_step(
        secrecy::ExposeSecret::expose_secret(&secret_hex),
        &body.code,
        user.last_totp_step,
    )
    .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid or replayed TOTP code"))?;
    if !state
        .db
        .update_last_totp_step(claims.user_id, step)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(StatusCode::UNAUTHORIZED, "TOTP code already used"));
    }
    let fingerprint =
        crate::secrets::fingerprint_of(secrecy::ExposeSecret::expose_secret(&secret_hex));
    state
        .db
        .save_totp_secret_ref(claims.user_id, Some((&reference, &fingerprint)), true)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "totp.enabled",
            json!({}),
        )
        .await;
    Ok(Json(json!({ "totpEnabled": true })))
}

#[derive(Deserialize)]
struct TotpDisableReq {
    password: String,
    code: String,
}

async fn totp_disable(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TotpDisableReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_totp_rate_limit(&state, &headers)?;
    let claims = require_auth(&state, &headers).await?;
    let user = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "user not found"))?;
    if !verify_password(&body.password, &user.password_hash) {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "current password required to disable 2FA",
        ));
    }
    let reference = user
        .totp_secret_ref
        .clone()
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "2FA is not enabled"))?;
    let secret_hex = resolve_totp_secret(&state, &user)?;
    let step = verify_totp_disable(
        user.totp_enabled,
        secrecy::ExposeSecret::expose_secret(&secret_hex),
        Some(&body.code),
        user.last_totp_step,
    )
    .ok_or_else(|| {
        err(
            StatusCode::UNAUTHORIZED,
            "valid fresh 6-digit TOTP code required to disable 2FA",
        )
    })?;
    if !state
        .db
        .update_last_totp_step(claims.user_id, step)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(StatusCode::UNAUTHORIZED, "TOTP code already used"));
    }
    state
        .db
        .save_totp_secret_ref(claims.user_id, None, false)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    delete_secret_ref(&state, &reference);
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "totp.disabled",
            json!({}),
        )
        .await;
    Ok(Json(json!({ "totpEnabled": false })))
}

#[derive(Deserialize)]
struct InviteUserReq {
    email: String,
    password: String,
    role: String,
}

async fn invite_user(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<InviteUserReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !matches!(claims.role.as_str(), "root" | "operator_admin") {
        return Err(err(
            StatusCode::FORBIDDEN,
            "only root/operator_admin can invite users",
        ));
    }
    if !matches!(
        body.role.as_str(),
        "operator_admin" | "merchant_admin" | "project_lead" | "viewer"
    ) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid role"));
    }
    if body.password.len() < 12 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "password must be at least 12 characters",
        ));
    }
    let hash =
        hash_password(&body.password).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let uid = state
        .db
        .create_user(claims.tenant_id, body.email.trim(), &hash, &body.role)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "user.invited",
            json!({ "userId": uid, "role": body.role }),
        )
        .await;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "userId": uid, "email": body.email, "role": body.role })),
    ))
}

async fn overview(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let projects = state
        .db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let payments = state
        .db
        .list_payments(claims.tenant_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "tenant": tenant,
        "projectCount": projects.len(),
        "recentPaymentCount": payments.len(),
        "cloud": state.cloud.probe().await,
        "defaultFeeModel": "$1.00 USDT/USDC + 1.0% (salt-committed)"
    })))
}

/// GET /api/escrow (issue #122, C18.E1): pendingEscrow[beneficiary] per
/// configured chain/factory for tenant beneficiary wallets. Read-only
/// eth_call via node-configured RPC; pending is null (never invented)
/// when no RPC is configured or the read fails.
async fn escrow_rows(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "tenant not found"))?;
    let projects = state
        .db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut beneficiaries: Vec<(String, String)> = Vec::new();
    for proj in &projects {
        let addr = proj.recipient_address.to_lowercase();
        if !beneficiaries.iter().any(|(a, _)| *a == addr) {
            beneficiaries.push((addr, format!("Project {}", proj.name)));
        }
    }
    let op = tenant.operator_collector.to_lowercase();
    if op != "0x0000000000000000000000000000000000000000"
        && !beneficiaries.iter().any(|(a, _)| *a == op)
    {
        beneficiaries.push((op, "Operator collector".to_string()));
    }
    beneficiaries.truncate(20);
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut chains: Vec<u64> = state.factories.keys().copied().collect();
    chains.sort_unstable();
    let mut rows = Vec::new();
    for chain_id in chains {
        let factory = state.factories[&chain_id];
        let (symbol, decimals) = match resolve_chain_token(&state, chain_id) {
            Ok((_, sym, dec)) => (sym, dec),
            Err(_) => ("USDT", 18),
        };
        for (addr, label) in &beneficiaries {
            let beneficiary = parse_address(addr)
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            let (pending, rpc_configured, read_error) = match state.chain_rpcs.get(&chain_id) {
                Some(cfg) => {
                    match fetch_pending_escrow(&http, &cfg.rpc_url, &factory, &beneficiary).await {
                        Ok(v) => (Some(v), true, None),
                        Err(e) => (None, true, Some(e)),
                    }
                }
                None => (None, false, None),
            };
            rows.push(json!({
                "chainId": chain_id,
                "factory": format_eip55(&factory),
                "beneficiary": format_eip55(&beneficiary),
                "label": label,
                "tokenSymbol": symbol,
                "tokenDecimals": decimals,
                "pending": pending,
                "rpcConfigured": rpc_configured,
                "readError": read_error,
            }));
        }
    }
    Ok(Json(json!({ "rows": rows })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateProjectReq {
    name: String,
    recipient_address: String,
    #[serde(default = "default_fee_payer")]
    fee_payer_mode: String,
    #[serde(default)]
    webhook_url: Option<String>,
    #[serde(default)]
    operator_fee_bps: i16,
}
fn default_fee_payer() -> String {
    "merchant_absorbs".to_string()
}

async fn create_project(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreateProjectReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    if !matches!(
        body.fee_payer_mode.as_str(),
        "merchant_absorbs" | "customer_pays"
    ) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "feePayerMode must be merchant_absorbs or customer_pays",
        ));
    }
    if !(0..=1500).contains(&body.operator_fee_bps) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "operatorFeeBps must be 0..=1500",
        ));
    }
    if let Some(url) = body.webhook_url.as_deref().filter(|s| !s.trim().is_empty()) {
        if !is_safe_webhook_url(url) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "webhookUrl rejected by SSRF policy",
            ));
        }
    }
    let tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "tenant not found"))?;
    let op_zero =
        tenant.operator_collector.to_lowercase() == "0x0000000000000000000000000000000000000000";
    if op_zero && body.operator_fee_bps != 0 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "cannot set operatorFeeBps without a tenant operatorCollector",
        ));
    }
    let recipient = format_eip55(
        &parse_address(&body.recipient_address)
            .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?,
    );
    if recipient.to_lowercase() == "0x0000000000000000000000000000000000000000" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "recipientAddress cannot be zero",
        ));
    }
    let api_key = format!("sr_live_{}", random_hex(24));
    let webhook_secret = secrecy::SecretString::from(format!("whsec_{}", random_hex(24)));
    let (webhook_ref, webhook_fingerprint) = state
        .secrets
        .put(&format!("webhook-{}", Uuid::new_v4()), &webhook_secret)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let proj = match state
        .db
        .create_project(
            claims.tenant_id,
            body.name.trim(),
            &recipient,
            &body.fee_payer_mode,
            body.webhook_url.as_deref(),
            webhook_ref.as_str(),
            &webhook_fingerprint,
            &sha256_hex(&api_key),
            body.operator_fee_bps,
        )
        .await
    {
        Ok(proj) => proj,
        Err(e) => {
            // Do not leave an orphan secret file for a project that was
            // never created.
            delete_secret_ref(&state, webhook_ref.as_str());
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
        }
    };

    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "project.created",
            json!({ "projectId": proj.id }),
        )
        .await;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "project": proj,
            "apiKey": api_key,
            "webhookSecret": secrecy::ExposeSecret::expose_secret(&webhook_secret)
        })),
    ))
}

async fn list_projects(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let list = state
        .db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "projects": list })))
}

async fn list_sweep_settings(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if state
        .db
        .get_project(claims.tenant_id, project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .is_none()
    {
        return Err(err(StatusCode::NOT_FOUND, "project not found"));
    }
    let settings = state
        .db
        .list_sweep_settings(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "settings": settings })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpsertSweepSettingReq {
    chain_id: u64,
    #[serde(default = "default_zero")]
    address_activation_balance: String,
    #[serde(default = "default_zero")]
    min_sweep_amount: String,
    #[serde(default = "default_wait")]
    max_sweep_wait_secs: i32,
    #[serde(default = "default_status")]
    fee_status: String,
    #[serde(default = "default_rate")]
    contract_rate_bps: i16,
}
fn default_zero() -> String {
    "0".to_string()
}
fn default_wait() -> i32 {
    21600
}
fn default_status() -> String {
    "planned".to_string()
}
fn default_rate() -> i16 {
    100
}

async fn upsert_sweep_setting(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<UpsertSweepSettingReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    if !matches!(body.fee_status.trim(), "planned" | "pending" | "live") {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "feeStatus must be planned, pending, or live",
        ));
    }
    if state
        .db
        .get_project(claims.tenant_id, project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .is_none()
    {
        return Err(err(StatusCode::NOT_FOUND, "project not found"));
    }
    let (token_addr, token_sym, token_dec) = resolve_chain_token(&state, body.chain_id)?;
    let rec = state
        .db
        .upsert_sweep_setting(
            project_id,
            body.chain_id as i64,
            &token_addr,
            token_sym,
            i16::from(token_dec),
            body.address_activation_balance.trim(),
            body.min_sweep_amount.trim(),
            body.max_sweep_wait_secs,
            body.fee_status.trim(),
            body.contract_rate_bps,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "setting": rec })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatePaymentReq {
    project_id: Uuid,
    chain_id: u64,
    order_id: String,
    base_amount: String,
    #[serde(default = "default_exp")]
    expires_minutes: i64,
}
fn default_exp() -> i64 {
    30
}

async fn create_payment_inner(
    state: &NodeState,
    tenant_id: Uuid,
    proj: crate::db::ProjectRecord,
    chain_id: u64,
    order_id: &str,
    base_amount_str: &str,
    expires_minutes: i64,
) -> Result<Value, (StatusCode, Json<Value>)> {
    let tenant = state
        .db
        .get_tenant(tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "tenant not found"))?;
    let factory = state.factories.get(&chain_id).ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            format!("no SweepFactory configured for chainId {chain_id}"),
        )
    })?;
    if !state.allow_dev_defaults {
        crate::integrity::is_chain_proven(&state.chain_integrity, chain_id)
            .map_err(|e| err(StatusCode::SERVICE_UNAVAILABLE, e))?;
    }
    let (token_addr, token_sym, token_dec) = resolve_chain_token(state, chain_id)?;

    let recipient = parse_address(&proj.recipient_address)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let tenant_collector = parse_address(&tenant.operator_collector)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let token_bytes =
        parse_address(&token_addr).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    // Core vocabulary is merchant/invoice/operator (C21); the stored
    // tenant/project ids bind the order id with the identical byte layout.
    let order_b32 = derive_invoice_order_id(tenant_id.as_bytes(), proj.id.as_bytes(), order_id)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let base_amt: u128 = base_amount_str
        .trim()
        .parse()
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid baseAmount"))?;
    let customer_pays = proj.fee_payer_mode == "customer_pays";
    let op_bps = proj.operator_fee_bps.max(0) as u16;
    // Core CORE-1 (C21.E4): an operator collector committed with 0
    // operator bps makes the terms unsweepable on-chain, so commit the
    // zero collector when no operator fee is charged.
    let op_collector = effective_operator_collector(tenant_collector, op_bps);
    let split = quote_split(&SplitRequest {
        amount: base_amt,
        token_decimals: token_dec,
        flat_fee_usd_micros: MAX_PLATFORM_FLAT_USD_MICROS,
        platform_fee_bps: MAX_PLATFORM_FEE_BPS,
        operator_fee_bps: op_bps,
        has_operator: op_collector != ZERO_ADDRESS,
        customer_pays,
    })
    .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    if !split.sweepable {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "invoice amount is too small to cover fees (merchant net must be > 0)",
        ));
    }

    let terms = DepositTerms {
        recipient,
        operator_collector: op_collector,
        order_id: order_b32,
        token: token_bytes,
        expected_decimals: token_dec,
        flat_fee_usd_micros: MAX_PLATFORM_FLAT_USD_MICROS,
        platform_fee_bps: MAX_PLATFORM_FEE_BPS,
        operator_fee_bps: op_bps,
        min_gross_amount: split.gross_amount,
    };
    let (salt, deposit) = derive_deposit_address(chain_id, factory, &state.init_code_hash, &terms);

    let payment = state
        .db
        .create_payment_with_deposit(
            proj.id,
            chain_id as i64,
            order_id.trim(),
            &format_bytes32(&order_b32),
            &format_bytes32(&salt),
            &format_eip55(&recipient),
            &format_eip55(&op_collector),
            &format_eip55(&deposit),
            &token_addr,
            token_sym,
            i16::from(token_dec),
            MAX_PLATFORM_FLAT_USD_MICROS as i32,
            MAX_PLATFORM_FEE_BPS as i16,
            op_bps as i16,
            &base_amt.to_string(),
            &split.gross_amount.to_string(),
            &split.platform_fee.to_string(),
            &split.operator_fee.to_string(),
            &split.net_amount.to_string(),
            &proj.fee_payer_mode,
            expires_minutes,
        )
        .await
        .map_err(|e| {
            err(
                StatusCode::CONFLICT,
                format!("order creation failed (duplicate orderId?): {e}"),
            )
        })?;

    Ok(json!({ "payment": payment, "checkoutUrl": format!("/#checkout/{}", payment.id) }))
}

async fn create_payment(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreatePaymentReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_create_invoices(&claims.role) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "viewer role cannot create invoices",
        ));
    }
    let proj = state
        .db
        .get_project(claims.tenant_id, body.project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "project not found"))?;
    let res = create_payment_inner(
        &state,
        claims.tenant_id,
        proj,
        body.chain_id,
        &body.order_id,
        &body.base_amount,
        body.expires_minutes,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(res)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiInvoiceReq {
    chain_id: u64,
    order_id: String,
    base_amount: String,
    #[serde(default = "default_exp")]
    expires_minutes: i64,
}

async fn create_payment_via_api_key(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<ApiInvoiceReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "missing X-API-Key header"))?;
    check_rate_limit(&state, &format!("apikey:{}", &sha256_hex(key)[..12]))?;
    let proj = state
        .db
        .find_project_by_api_key_hash(&sha256_hex(key))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid API key"))?;
    let res = create_payment_inner(
        &state,
        proj.tenant_id,
        proj,
        body.chain_id,
        &body.order_id,
        &body.base_amount,
        body.expires_minutes,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(res)))
}

async fn list_payments(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let list = state
        .db
        .list_payments(claims.tenant_id, 100)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "payments": list })))
}

async fn public_checkout(
    State(state): State<Arc<NodeState>>,
    Path(payment_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let payment = state
        .db
        .get_public_checkout(payment_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found"))?;
    Ok(Json(json!({ "payment": payment })))
}

#[derive(Deserialize)]
struct QrQuery {
    #[serde(default)]
    mode: Option<String>,
}

async fn public_checkout_qr_svg(
    State(state): State<Arc<NodeState>>,
    Path(payment_id): Path<Uuid>,
    axum::extract::Query(q): axum::extract::Query<QrQuery>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    let payment = state
        .db
        .get_public_checkout(payment_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found"))?;
    let mode = crate::qr::QrMode::from_query(q.mode.as_deref());
    let svg_body =
        crate::qr::render_checkout_qr_svg(&payment, mode, time::OffsetDateTime::now_utc())
            .map_err(|(kind, msg)| {
                let status = match kind {
                    crate::qr::QrRenderError::NotPayable => StatusCode::CONFLICT,
                    crate::qr::QrRenderError::InvalidInput => StatusCode::BAD_REQUEST,
                    crate::qr::QrRenderError::EncodeFailed => StatusCode::INTERNAL_SERVER_ERROR,
                };
                err(status, msg)
            })?;
    let resp = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(svg_body))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(resp)
}

async fn watcher_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;
    let mut chains = Vec::new();
    for &chain_id in &[8453u64, 84532u64, 56u64, 97u64] {
        let (last_block, last_error) = state
            .db
            .get_chain_sync_row(chain_id as i64)
            .await
            .unwrap_or((0, None));
        let rpc_cfg = state.chain_rpcs.get(&chain_id);
        let integrity = state.chain_integrity.get(&chain_id);
        chains.push(crate::watcher::WatcherChainStatus {
            chain_id,
            rpc_configured: rpc_cfg.is_some(),
            confirmations_required: rpc_cfg.map_or(0, |c| c.confirmations),
            last_processed_block: last_block,
            last_error,
            integrity_verified: integrity.is_some_and(|i| i.verified),
            integrity_error: integrity.and_then(|i| i.error.clone()),
        });
    }
    Ok(Json(json!({ "chains": chains })))
}

async fn list_sweeps(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let batches = state
        .db
        .list_sweep_batches(claims.tenant_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "batches": batches })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TriggerSweepReq {
    chain_id: u64,
}

async fn trigger_sweep(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TriggerSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let factory = state
        .factories
        .get(&body.chain_id)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "no factory for chainId"))?;
    let batch = state
        .db
        .queue_due_sweep_batch(
            body.chain_id as i64,
            &format_eip55(factory),
            claims.tenant_id,
            true,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "queued": batch.is_some(), "batch": batch })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmitSweepReq {
    tx_hash: String,
}

async fn mark_sweep_submitted(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(batch_id): Path<Uuid>,
    Json(body): Json<SubmitSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    parse_bytes32(&body.tx_hash).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let ok = state
        .db
        .mark_batch_submitted(claims.tenant_id, batch_id, body.tx_hash.trim())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !ok {
        return Err(err(
            StatusCode::NOT_FOUND,
            "batch not found or invalid state",
        ));
    }
    Ok(Json(
        json!({ "status": "submitted", "batchId": batch_id, "txHash": body.tx_hash }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfirmSweepReq {
    #[serde(default)]
    tx_hash: Option<String>,
}

async fn mark_sweep_confirmed(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(batch_id): Path<Uuid>,
    Json(body): Json<ConfirmSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let tx_hash_raw = body
        .tx_hash
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            err(
                StatusCode::BAD_REQUEST,
                "txHash is required (confirm-without-tx is forbidden)",
            )
        })?;
    parse_bytes32(tx_hash_raw).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let batches = state
        .db
        .list_sweep_batches(claims.tenant_id, 100)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let batch = batches
        .into_iter()
        .find(|b| b.id == batch_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "batch not found"))?;
    if batch.status != "submitted" {
        return Err(err(
            StatusCode::CONFLICT,
            format!(
                "batch must be in submitted state to confirm (current: {})",
                batch.status
            ),
        ));
    }
    let stored_tx = batch
        .tx_hash
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            err(
                StatusCode::CONFLICT,
                "batch has no recorded submitted txHash",
            )
        })?;
    if !stored_tx.eq_ignore_ascii_case(tx_hash_raw) {
        return Err(err(
            StatusCode::CONFLICT,
            "txHash does not match batch's recorded submitted txHash",
        ));
    }
    let expected_factory = batch
        .factory_address
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            err(
                StatusCode::CONFLICT,
                "batch missing recorded factory_address",
            )
        })?;
    let expected_calldata = batch
        .calldata
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| err(StatusCode::CONFLICT, "batch missing recorded calldata"))?;

    let rpc_cfg = state
        .chain_rpcs
        .get(&(batch.chain_id as u64))
        .ok_or_else(|| {
            err(
                StatusCode::SERVICE_UNAVAILABLE,
                "chain RPC required to verify on-chain sweep receipt",
            )
        })?;

    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let verified_tx = crate::sweeper::verify_sweep_tx_on_chain(
        &http,
        &rpc_cfg.rpc_url,
        batch.chain_id as u64,
        expected_factory,
        expected_calldata,
        stored_tx,
        rpc_cfg.confirmations,
    )
    .await
    .map_err(|e| err(StatusCode::CONFLICT, e))?;

    let ok = state
        .db
        .mark_batch_confirmed(claims.tenant_id, batch_id, Some(&verified_tx))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !ok {
        return Err(err(
            StatusCode::CONFLICT,
            "batch not found or invalid state",
        ));
    }
    Ok(Json(
        json!({ "status": "confirmed", "batchId": batch_id, "txHash": verified_tx, "receiptVerified": true }),
    ))
}

#[derive(Deserialize)]
struct RequeueSweepReq {
    #[serde(default)]
    reason: Option<String>,
}

async fn requeue_sweep(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(batch_id): Path<Uuid>,
    Json(body): Json<RequeueSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let ok = state
        .db
        .requeue_failed_batch(claims.tenant_id, batch_id, body.reason.as_deref())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !ok {
        let exists = state
            .db
            .sweep_batch_exists_for_tenant(claims.tenant_id, batch_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if exists {
            return Err(err(
                StatusCode::CONFLICT,
                "batch cannot be manually requeued after broadcast",
            ));
        }
        return Err(err(StatusCode::NOT_FOUND, "batch not found"));
    }
    Ok(Json(
        json!({ "status": "failed_requeued", "batchId": batch_id }),
    ))
}

async fn list_webhook_deliveries(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let list = state
        .db
        .list_webhook_deliveries(claims.tenant_id, 100)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "deliveries": list })))
}

async fn retry_webhook_delivery(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(webhook_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    match state
        .db
        .retry_webhook(claims.tenant_id, webhook_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        crate::db::RetryWebhookOutcome::Requeued => {
            Ok(Json(json!({ "requeued": true, "id": webhook_id })))
        }
        crate::db::RetryWebhookOutcome::NotFound => {
            Err(err(StatusCode::NOT_FOUND, "webhook delivery not found"))
        }
        crate::db::RetryWebhookOutcome::NotRetryable => Err(err(
            StatusCode::CONFLICT,
            "only a dead-lettered (failed) webhook delivery can be retried",
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProjectWebhookReq {
    /// Present (string or null) sets/clears the URL; absent leaves it unchanged.
    #[serde(default, deserialize_with = "double_option")]
    #[allow(clippy::option_option)] // absent vs null vs value
    webhook_url: Option<Option<String>>,
    /// Caller-chosen secret (stored in the secret provider, never echoed back).
    #[serde(default)]
    webhook_secret: Option<String>,
    /// Generate a fresh secret and return it once.
    #[serde(default)]
    rotate_secret: bool,
}

#[allow(clippy::option_option)] // absent vs null vs value
fn double_option<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

/// Merchant webhook configuration after project creation (P0-5): set/clear
/// the delivery URL and set/rotate the signing secret, tenant-scoped,
/// SSRF-validated; the secret value goes to the file provider, only a
/// `secret://` reference + fingerprint reach the database (C13).
async fn update_project_webhook(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<UpdateProjectWebhookReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    if body.webhook_url.is_none() && body.webhook_secret.is_none() && !body.rotate_secret {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "nothing to update: provide webhookUrl, webhookSecret, or rotateSecret",
        ));
    }
    if body.webhook_secret.is_some() && body.rotate_secret {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "provide webhookSecret or rotateSecret, not both",
        ));
    }
    let webhook_url: Option<Option<&str>> = match &body.webhook_url {
        None => None,
        Some(None) => Some(None),
        Some(Some(url)) => {
            let url = url.trim();
            if url.is_empty() {
                Some(None)
            } else if !is_safe_webhook_url(url) {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "webhookUrl rejected by SSRF policy",
                ));
            } else {
                Some(Some(url))
            }
        }
    };
    let return_secret = body.rotate_secret;
    let new_secret = if body.rotate_secret {
        Some(secrecy::SecretString::from(format!(
            "whsec_{}",
            random_hex(24)
        )))
    } else if let Some(secret) = body.webhook_secret {
        if !(16..=256).contains(&secret.len()) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "webhookSecret must be 16..=256 characters",
            ));
        }
        Some(secrecy::SecretString::from(secret))
    } else {
        None
    };
    // Random provider name: never overwrite another project's secret file
    // before the tenant-scoped update proves ownership.
    let stored_ref = match &new_secret {
        Some(secret) => Some(
            state
                .secrets
                .put(&format!("webhook-{}", Uuid::new_v4()), secret)
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?,
        ),
        None => None,
    };
    let secret_arg = stored_ref
        .as_ref()
        .map(|(reference, fingerprint)| (reference.as_str(), fingerprint.as_str()));
    let (project, previous_secret_ref) = match state
        .db
        .update_project_webhook(claims.tenant_id, project_id, webhook_url, secret_arg)
        .await
    {
        Ok(Some(updated)) => updated,
        Ok(None) => {
            if let Some((reference, _)) = &stored_ref {
                delete_secret_ref(&state, reference.as_str());
            }
            return Err(err(StatusCode::NOT_FOUND, "project not found"));
        }
        Err(e) => {
            if let Some((reference, _)) = &stored_ref {
                delete_secret_ref(&state, reference.as_str());
            }
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
        }
    };
    if stored_ref.is_some() {
        if let Some(previous_ref) = previous_secret_ref.as_deref() {
            match SecretRef::parse(previous_ref) {
                Ok(reference) => {
                    if let Err(error) = state.secrets.delete(&reference) {
                        tracing::warn!(
                            reference = %reference.as_str(),
                            error = %error,
                            "unable to remove secret file"
                        );
                    }
                }
                Err(error) => tracing::warn!(
                    error = %error,
                    "unable to parse replaced webhook secret reference"
                ),
            }
        }
    }
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "project.webhook_updated",
            json!({
                "projectId": project_id,
                "urlChanged": body.webhook_url.is_some(),
                "secretChanged": stored_ref.is_some(),
            }),
        )
        .await;
    let mut resp = json!({ "project": project });
    if return_secret {
        if let Some(secret) = new_secret.as_ref() {
            resp["webhookSecret"] = json!(secrecy::ExposeSecret::expose_secret(secret));
        }
    }
    Ok(Json(resp))
}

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

/// Operator collector committed in the deposit terms (C21.E4): zero when
/// no operator fee is charged, because core/Solidity quote a collector
/// present with 0 operator bps as unsweepable.
fn effective_operator_collector(collector: Address, operator_fee_bps: u16) -> Address {
    if operator_fee_bps == 0 {
        ZERO_ADDRESS
    } else {
        collector
    }
}

#[cfg(test)]
mod core_consumption_tests {
    use super::*;

    #[test]
    fn c_core_zero_operator_bps_zeroes_collector() {
        let collector = parse_address("0x00000000000000000000000000000000000009E2").unwrap();
        assert_eq!(effective_operator_collector(collector, 0), ZERO_ADDRESS);
        assert_eq!(effective_operator_collector(collector, 200), collector);
        assert_eq!(
            effective_operator_collector(ZERO_ADDRESS, 200),
            ZERO_ADDRESS
        );
    }
}

#[cfg(test)]
mod tests;
