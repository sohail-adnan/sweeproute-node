//! Session/auth helpers split from `api.rs` (CONTRACTS.md C16 module-size
//! ratchet). Behaviour unchanged; items are `pub(super)` for `api` only.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sweeproute_core::constants::pinned_token_for_chain;
use sweeproute_core::evm::{format_eip55, parse_address};
use uuid::Uuid;

use crate::{
    auth::{issue_session_token, random_hex, sha256_hex, verify_session_token, SessionClaims},
    db::RefreshRotate,
    secrets::SecretRef,
};

use super::NodeState;

pub(super) fn err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

pub const SENSITIVE_AUTH_MAX_ATTEMPTS: u32 = 5;
pub const SENSITIVE_AUTH_WINDOW_SECS: u64 = 60;

fn check_rate_limit_with(
    limiter: &Arc<std::sync::Mutex<sweeproute_core::ratelimit::RateLimiter>>,
    key: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let ok = limiter.lock().is_ok_and(|mut rl| rl.allow(key, now));
    if !ok {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "rate limit exceeded"));
    }
    Ok(())
}

pub(super) fn check_rate_limit(
    state: &NodeState,
    key: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    check_rate_limit_with(&state.rate_limiter, key)
}

pub(super) fn check_sensitive_auth_rate_limit(
    state: &NodeState,
    key: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    check_rate_limit_with(&state.sensitive_auth_rate_limiter, key)
}

pub(super) fn check_totp_rate_limit(
    state: &NodeState,
    headers: &HeaderMap,
    action: &str,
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
    check_sensitive_auth_rate_limit(state, &format!("auth:totp:{action}:{}", claims.user_id))
}

/// Access tokens are short-lived; the rotating refresh token (issue #30)
/// carries the long session and can revoke the whole family on replay.
const ACCESS_TOKEN_TTL_SECS: u64 = 900;
const REFRESH_TOKEN_TTL_DAYS: i64 = 30;

fn cookie_header(name: &str, value: &str, path: &str, max_age: u64) -> HeaderValue {
    let secure = crate::config::settings().cookie_secure();
    let mut val =
        format!("{name}={value}; HttpOnly; SameSite=Strict; Path={path}; Max-Age={max_age}");
    if secure {
        val.push_str("; Secure");
    }
    HeaderValue::from_str(&val)
        .unwrap_or_else(|_| HeaderValue::from_static("sr_session=; HttpOnly; Path=/; Max-Age=0"))
}

pub(super) fn session_cookie_header(token: &str) -> HeaderValue {
    cookie_header("sr_session", token, "/", ACCESS_TOKEN_TTL_SECS)
}

pub(super) fn refresh_cookie_header(token: &str) -> HeaderValue {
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

pub(super) fn new_refresh_token() -> String {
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
pub(super) async fn issue_auth_pair(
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

pub(super) fn auth_response(
    status: StatusCode,
    mut body: Value,
    access: &str,
    refresh: &str,
) -> Response {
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

pub(super) fn extract_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=')
            && k.trim() == name
            && !v.trim().is_empty()
        {
            return Some(v.trim());
        }
    }
    None
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct RefreshReq {
    #[serde(default)]
    pub(super) refresh_token: Option<String>,
}

pub(super) fn presented_refresh_token(
    headers: &HeaderMap,
    body: Option<&Json<RefreshReq>>,
) -> Option<String> {
    body.and_then(|Json(b)| b.refresh_token.as_deref())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .or_else(|| extract_cookie(headers, "sr_refresh").map(str::to_string))
}

/// Rotates the refresh token (issue #30). Replaying an already-rotated token
/// revokes the whole session family in the DB layer; the response stays a
/// generic 401 so an attacker learns nothing beyond "invalid".
pub(super) async fn refresh_session(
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

pub(super) async fn logout(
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
    } else if let Some(raw) = extract_cookie(&headers, "sr_session")
        && let Some(claims) = verify_session_token(&state.session_secret, raw)
        && let Some(family_id) = claims.family_id
    {
        state.db.revoke_refresh_family(family_id, "logout").await;
    }
    let mut resp = Json(json!({ "ok": true })).into_response();
    clear_auth_cookies(&mut resp);
    resp
}

/// Lock a state mutex, answering with the caller's own
/// "unavailable" message when the lock is poisoned: the shared body
/// of the per-module store accessors (`store`, `book`,
/// `route_state`, the wallet-registry accessor).
#[cfg(any(
    feature = "card-onramp",
    feature = "fiat",
    feature = "wallet-registry",
    feature = "remote-patch"
))]
pub(super) fn lock_or_unavailable<'a, T>(
    mutex: &'a std::sync::Mutex<T>,
    msg: &'a str,
) -> Result<std::sync::MutexGuard<'a, T>, (StatusCode, Json<Value>)> {
    mutex
        .lock()
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, msg))
}

/// The one forbidden-answer shape behind every gate helper below.
fn gate_decision(allowed: bool, msg: impl Into<String>) -> Result<(), (StatusCode, Json<Value>)> {
    if allowed {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, msg))
    }
}

/// Tenant gate with the caller's own forbidden message, preserved
/// exactly: several handlers name the permission they require, and
/// that text is part of their response contract.
pub(super) async fn require_tenant_perm(
    state: &NodeState,
    claims: &SessionClaims,
    resource: crate::rbac::Resource,
    action: crate::rbac::Action,
    msg: impl Into<String>,
) -> Result<(), (StatusCode, Json<Value>)> {
    gate_decision(
        crate::rbac::authorize_tenant(&state.db, claims, resource, action).await,
        msg,
    )
}

/// Project gate with the caller's own forbidden message.
pub(super) async fn require_project_perm(
    state: &NodeState,
    claims: &SessionClaims,
    resource: crate::rbac::Resource,
    action: crate::rbac::Action,
    project_id: Uuid,
    msg: impl Into<String>,
) -> Result<(), (StatusCode, Json<Value>)> {
    let allowed =
        crate::rbac::authorize_project(&state.db, claims, resource, action, project_id).await;
    gate_decision(allowed, msg)
}

/// Merchant-only project gate with the standard forbidden answer
/// (the merchant-only rule itself lives in the RBAC module; this is
/// only its shared response shape).
/// Merchant-only project gate with the standard forbidden answer.
#[cfg(feature = "fiat")]
pub(super) async fn require_project_merchant_gate(
    state: &NodeState,
    claims: &SessionClaims,
    resource: crate::rbac::Resource,
    action: crate::rbac::Action,
    project_id: Uuid,
) -> Result<(), (StatusCode, Json<Value>)> {
    let allowed = crate::rbac::authorize_project_merchant_only(
        &state.db, claims, resource, action, project_id,
    )
    .await;
    gate_decision(allowed, "insufficient role")
}

/// Authenticate, then run the tenant gate, returning the claims: the
/// shared prologue of the permission-helper handlers (secrets,
/// settings). Auth runs first, exactly as in the handlers this
/// replaces; no extractor ordering changes.
pub(super) async fn auth_and_tenant_gate(
    state: &NodeState,
    headers: &HeaderMap,
    resource: crate::rbac::Resource,
    action: crate::rbac::Action,
    msg: impl Into<String>,
) -> Result<SessionClaims, (StatusCode, Json<Value>)> {
    let claims = require_auth(state, headers).await?;
    require_tenant_perm(state, &claims, resource, action, msg).await?;
    Ok(claims)
}

pub(super) async fn require_auth(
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
pub(super) fn resolve_totp_secret(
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

pub(super) fn resolve_secret_ref(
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

pub(super) fn resolve_chain_token(
    state: &NodeState,
    chain_id: u64,
) -> Result<(String, &'static str, u8), (StatusCode, Json<Value>)> {
    if let Some((addr, sym, dec)) = pinned_token_for_chain(chain_id) {
        return Ok((addr.to_string(), sym, dec));
    }
    if chain_id == 97
        && let Some(addr) = state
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
    Err(err(
        StatusCode::BAD_REQUEST,
        format!("chainId {chain_id} has no allowlisted v1 token configured"),
    ))
}

pub(super) fn delete_secret_ref(state: &NodeState, raw: &str) {
    match SecretRef::parse(raw) {
        Ok(reference) => {
            if let Err(error) = state.secrets.delete(&reference) {
                tracing::warn!(error = %error, "unable to remove secret file");
            }
        }
        Err(error) => {
            tracing::warn!(error = %error, "unable to parse replaced secret reference");
        }
    }
}
