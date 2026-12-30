//! Account handlers: first-run setup, login, TOTP enrolment and user
//! invites (split from `api.rs` for SR-QUAL-04; behaviour unchanged,
//! routes and wire shapes identical).

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use subtle::ConstantTimeEq;

use super::session::{
    auth_response, check_rate_limit, check_sensitive_auth_rate_limit, check_totp_rate_limit,
    delete_secret_ref, err, extract_cookie, issue_auth_pair, require_auth, resolve_secret_ref,
    resolve_totp_secret,
};
use super::{
    hash_password, random_hex, totp_enrollment, verify_password, verify_totp_disable,
    verify_totp_hex_step, NodeState,
};
use secrecy::ExposeSecret;
use sweeproute_core::evm::{format_eip55, parse_address, ZERO_ADDRESS};

use crate::secrets::{resolve_config_secret, SecretRef};

/// The setup token may be a `secret://` reference (SETUP_TOKEN_REF, or a
/// reference value in SETUP_TOKEN) resolved through the encrypted
/// provider, or a legacy plain import value.
fn setup_token_reference(state: &NodeState) -> Option<SecretRef> {
    state
        .setup_token
        .as_deref()
        .and_then(|raw| SecretRef::parse(raw.trim()).ok())
}

/// Burns the one-time setup token: deletes it from the secret provider
/// so it cannot be presented again, even after a restart. A legacy
/// plain token has no provider copy; the existing root account blocks
/// reuse in that case. Burn failure is logged, never silent.
fn burn_setup_token(state: &NodeState) {
    if let Some(reference) = setup_token_reference(state)
        && let Err(error) = state.secrets.delete(&reference)
    {
        tracing::warn!(error = %error, "setup token burn failed; root account still blocks reuse");
    }
}

pub(super) async fn setup_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let initialized = state
        .db
        .has_root_user()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    // After setup the token is burned: a reference that no longer
    // resolves, or an initialized root, means no token is required.
    let requires_setup_token = !initialized
        && match setup_token_reference(&state) {
            Some(reference) => state.secrets.exists(&reference),
            None => state
                .setup_token
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
        };
    // Boot probe for the dashboard shell: the browser stores no user or
    // signed-in flag, so the current user is derived here from the
    // HttpOnly session cookie when it is still valid. `canRefresh` only
    // says a refresh cookie was presented (its path covers this route);
    // validity is decided by the refresh call itself. Signed-out calls
    // stay 200 with user null, so first paint has no 401 console noise.
    let user = match require_auth(&state, &headers).await {
        Ok(claims) => {
            let totp_enabled = state
                .db
                .find_user_by_email(&claims.email)
                .await
                .ok()
                .flatten()
                .is_some_and(|u| u.totp_enabled);
            json!({ "id": claims.user_id, "email": claims.email, "role": claims.role, "totpEnabled": totp_enabled })
        }
        Err(_) => Value::Null,
    };
    let can_refresh = extract_cookie(&headers, "sr_refresh").is_some();
    Ok(Json(json!({
        "initialized": initialized,
        "requiresSetupToken": requires_setup_token,
        "user": user,
        "canRefresh": can_refresh,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetupReq {
    setup_token: String,
    tenant_name: String,
    mode: String,
    #[serde(default)]
    operator_collector: Option<String>,
    email: String,
    password: String,
}

pub(super) async fn setup_root(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<SetupReq>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    check_rate_limit(&state, "auth:setup")?;
    let configured = state
        .setup_token
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            err(
                StatusCode::FORBIDDEN,
                "SETUP_TOKEN not configured on server",
            )
        })?;
    let expected = resolve_config_secret(state.secrets.as_ref(), configured).map_err(|_| {
        err(
            StatusCode::FORBIDDEN,
            "SETUP_TOKEN not configured on server",
        )
    })?;
    if !bool::from(
        body.setup_token
            .trim()
            .as_bytes()
            .ct_eq(expected.expose_secret().as_bytes()),
    ) {
        return Err(err(StatusCode::FORBIDDEN, "invalid setup token"));
    }
    if state
        .db
        .has_root_user()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        // Valid token, root already exists: burn it so a leftover
        // one-time token cannot linger in the provider.
        burn_setup_token(&state);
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

    burn_setup_token(&state);
    state
        .db
        .write_audit(
            tenant.id,
            Some(user.id),
            "root.initialized",
            json!({ "mode": body.mode }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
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
pub(super) struct LoginReq {
    email: String,
    password: String,
    #[serde(default)]
    totp_code: Option<String>,
}

/// OWASP LOW-7 (2026-12-29): record a failed login for a known
/// user in the existing audit pattern (tenant + user + action +
/// outcome; the row timestamp is the attempt time). A failed
/// audit write is logged, never hidden, and the caller still
/// answers the generic 401.
async fn audit_failed_login(
    state: &NodeState,
    user: &crate::db::UserRow,
    attempted_email: &str,
    outcome: &str,
) {
    if let Err(e) = state
        .db
        .write_audit(
            user.tenant_id,
            Some(user.id),
            "auth.login.failed",
            json!({ "email": attempted_email, "outcome": outcome }),
        )
        .await
    {
        tracing::error!(error = %e, "failed-login audit write failed");
    }
}

pub(super) async fn login(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<LoginReq>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    check_sensitive_auth_rate_limit(
        &state,
        &format!("auth:login:{}", body.email.trim().to_lowercase()),
    )?;
    let attempted_email = body.email.trim().to_lowercase();
    let user = state
        .db
        .find_user_by_email(body.email.trim())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let Some(user) = user else {
        // OWASP LOW-7 (2026-12-29): every failed login writes an
        // audit row — attempted actor, time (row timestamp) and
        // outcome — even when the email is unknown and there is
        // no tenant/user to attach. Audit failure is logged, and
        // the client still gets the same generic 401.
        if let Err(e) = state
            .db
            .write_audit_detached(
                None,
                "auth.login.failed",
                json!({ "email": attempted_email, "outcome": "unknown_user" }),
            )
            .await
        {
            tracing::error!(error = %e, "failed-login audit write failed");
        }
        return Err(err(StatusCode::UNAUTHORIZED, "invalid credentials"));
    };

    if !verify_password(&body.password, &user.password_hash) {
        audit_failed_login(&state, &user, &attempted_email, "invalid_password").await;
        return Err(err(StatusCode::UNAUTHORIZED, "invalid credentials"));
    }
    if user.totp_enabled {
        let code = body.totp_code.as_deref().unwrap_or("");
        let secret = resolve_totp_secret(&state, &user)?;
        let matched_step = verify_totp_hex_step(
            secrecy::ExposeSecret::expose_secret(&secret),
            code,
            user.last_totp_step,
        );
        let Some(matched_step) = matched_step else {
            audit_failed_login(&state, &user, &attempted_email, "invalid_totp").await;
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "valid fresh 6-digit TOTP code required",
            ));
        };
        // Atomic step claim: concurrent replay of the same code loses here.
        if !state
            .db
            .update_last_totp_step(user.id, matched_step)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        {
            audit_failed_login(&state, &user, &attempted_email, "totp_replay").await;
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

/// Shared TOTP setup/disable prologue: rate limit, session, user row and
/// current-password proof. Behaviour identical to the two inline copies
/// it replaces; only the rate-limit bucket and password error differ.
async fn require_totp_password_user(
    state: &Arc<NodeState>,
    headers: &HeaderMap,
    bucket: &str,
    password: &str,
    password_error: &str,
) -> Result<(crate::auth::SessionClaims, crate::db::UserRow), (StatusCode, Json<Value>)> {
    check_totp_rate_limit(state, headers, bucket)?;
    let claims = require_auth(state, headers).await?;
    let user = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "user not found"))?;
    if !verify_password(password, &user.password_hash) {
        return Err(err(StatusCode::UNAUTHORIZED, password_error));
    }
    Ok((claims, user))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TotpSetupReq {
    password: String,
    #[serde(default)]
    current_code: Option<String>,
}

pub(super) async fn totp_setup(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TotpSetupReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (claims, user) = require_totp_password_user(
        &state,
        &headers,
        "setup",
        &body.password,
        "current password required to configure 2FA",
    )
    .await?;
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
    let (base32, otpauth) = totp_enrollment(
        &hex::decode(&secret_hex)
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
        &claims.email,
    );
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
pub(super) struct TotpVerifyReq {
    code: String,
}

pub(super) async fn totp_verify(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TotpVerifyReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    check_totp_rate_limit(&state, &headers, "verify")?;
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
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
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
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "totpEnabled": true })))
}

#[derive(Deserialize)]
pub(super) struct TotpDisableReq {
    password: String,
    code: String,
}

pub(super) async fn totp_disable(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TotpDisableReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (claims, user) = require_totp_password_user(
        &state,
        &headers,
        "disable",
        &body.password,
        "current password required to disable 2FA",
    )
    .await?;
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
    if let Some(pending_ref) = user.totp_pending_secret_ref.as_deref() {
        delete_secret_ref(&state, pending_ref);
    }
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "totp.disabled",
            json!({}),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "totpEnabled": false })))
}

#[derive(Deserialize)]
pub(super) struct InviteUserReq {
    email: String,
    password: String,
    role: String,
}

pub(super) async fn invite_user(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<InviteUserReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_tenant(
        &state.db,
        &claims,
        crate::rbac::Resource::User,
        crate::rbac::Action::Invite,
    )
    .await
    {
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
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "userId": uid, "email": body.email, "role": body.role })),
    ))
}

/// New-password rules, kept pure so they are unit tested without a DB.
pub(super) fn validate_new_password(current: &str, new: &str) -> Result<(), &'static str> {
    if new.len() < 12 {
        return Err("new password must be at least 12 characters");
    }
    if new == current {
        return Err("new password must be different from the current password");
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChangePasswordReq {
    current_password: String,
    new_password: String,
}

/// Change your own password. Current password is required, the new one
/// must pass the same length rule as setup, and every session ends so a
/// stolen session cannot survive the change. Sign in again after.
pub(super) async fn change_password(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    check_sensitive_auth_rate_limit(&state, &format!("auth:change-password:{}", claims.user_id))?;
    validate_new_password(&body.current_password, &body.new_password)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let user = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "user not found"))?;
    if user.id != claims.user_id || !verify_password(&body.current_password, &user.password_hash) {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "current password is wrong. Check it and try again.",
        ));
    }
    let hash =
        hash_password(&body.new_password).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !state
        .db
        .update_user_password(claims.user_id, &hash)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(StatusCode::NOT_FOUND, "user not found"));
    }
    state
        .db
        .revoke_all_refresh_families(claims.user_id, "password_changed")
        .await;
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "password.changed",
            json!({}),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "changed": true,
        "message": "Password changed. Every session ended. Sign in again with the new password."
    })))
}

/// Operator user list. Root and operator admin only, same gate as invite.
pub(super) async fn list_users(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_tenant(
        &state.db,
        &claims,
        crate::rbac::Resource::User,
        crate::rbac::Action::Read,
    )
    .await
    {
        return Err(err(
            StatusCode::FORBIDDEN,
            "only root or operator admin can see the user list",
        ));
    }
    let users = state
        .db
        .list_users(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "users": users })))
}

/// Reset tokens live for one hour: long enough for an operator to
/// reach their mailbox, short enough that a leaked email ages out.
const PASSWORD_RESET_TTL_MINUTES: i64 = 60;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PasswordResetRequestReq {
    email: String,
}

/// Forgot password, step 1 (story U1). The answer is identical
/// whether or not the email names an account, so the route cannot be
/// used to enumerate operators. For a real account a fresh reset
/// token is issued (hash only in the database, migration 0033) and
/// the raw token is queued through the one email outbox as the
/// `password_reset` template — the token is never logged and never
/// appears in this response. Delivery is the outbox job's work; with
/// no mail provider configured the row waits in the outbox, which
/// the response does not hide behind a fake "sent" claim: it says
/// the same generic line either way.
pub(super) async fn password_reset_request(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<PasswordResetRequestReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let email = body.email.trim().to_lowercase();
    check_sensitive_auth_rate_limit(&state, &format!("auth:password-reset:request:{email}"))?;
    if let Some(user) = state
        .db
        .find_user_by_email(&email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        let token = random_hex(32);
        state
            .db
            .create_password_reset_token(
                user.tenant_id,
                user.id,
                &crate::auth::sha256_hex(&token),
                PASSWORD_RESET_TTL_MINUTES,
            )
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        state
            .db
            .enqueue_email(
                "password_reset",
                &user.email,
                json!({
                    "token": token,
                    "resetPath": format!("/forgot-password?token={token}"),
                    "expiresMinutes": PASSWORD_RESET_TTL_MINUTES.to_string(),
                }),
            )
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        state
            .db
            .write_audit(
                user.tenant_id,
                Some(user.id),
                "auth.password_reset.requested",
                json!({ "email": user.email }),
            )
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    Ok(Json(json!({
        "ok": true,
        "message": "If that email has an account, a reset code is on its way. It works for 60 minutes.",
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PasswordResetCompleteReq {
    token: String,
    new_password: String,
}

/// Forgot password, step 2 (story U1). The token is claimed
/// atomically in the database (unused and unexpired, or nothing
/// happens), the new password must pass the same length rule as
/// setup, and every existing session family ends — a reset proves
/// mailbox control, so sessions the old password protected must not
/// survive it. The claim runs before the password rule check burns
/// nothing: an invalid new password is refused BEFORE the claim, so
/// the operator can fix the form and resubmit the same code.
pub(super) async fn password_reset_complete(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<PasswordResetCompleteReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let token_hash = crate::auth::sha256_hex(body.token.trim());
    check_sensitive_auth_rate_limit(
        &state,
        &format!("auth:password-reset:complete:{}", &token_hash[..12]),
    )?;
    if body.new_password.len() < 12 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "new password must be at least 12 characters",
        ));
    }
    let Some(claim) = state
        .db
        .claim_password_reset_token(&token_hash)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    else {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "that reset code is wrong, already used, or expired. Request a new one.",
        ));
    };
    let hash =
        hash_password(&body.new_password).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !state
        .db
        .update_user_password(claim.user_id, &hash)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(StatusCode::NOT_FOUND, "user not found"));
    }
    state
        .db
        .revoke_all_refresh_families(claim.user_id, "password_reset")
        .await;
    state
        .db
        .write_audit(
            claim.tenant_id,
            Some(claim.user_id),
            "auth.password_reset.completed",
            json!({ "email": claim.email }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "ok": true,
        "message": "Password reset. Every session ended. Sign in with the new password.",
    })))
}

/// Core account routes (setup, login, TOTP, change-password and the
/// user list/invite), mounted by `build_router` in `api.rs`.
pub(super) fn mount_account_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    use axum::routing::{get, post};
    router
        .route("/api/auth/setup-status", get(setup_status))
        .route("/api/auth/setup", post(setup_root))
        .route("/api/auth/login", post(login))
        .route("/api/auth/totp/setup", post(totp_setup))
        .route("/api/auth/totp/verify", post(totp_verify))
        .route("/api/auth/totp/disable", post(totp_disable))
        .route("/api/auth/change-password", post(change_password))
        .route(
            "/api/auth/password-reset/request",
            post(password_reset_request),
        )
        .route(
            "/api/auth/password-reset/complete",
            post(password_reset_complete),
        )
        .route("/api/users", get(list_users).post(invite_user))
}

#[cfg(test)]
mod password_tests {
    use super::validate_new_password;

    #[test]
    fn new_password_rules() {
        assert!(validate_new_password("old-password-1", "short").is_err());
        assert!(validate_new_password("same-password-1", "same-password-1").is_err());
        assert!(validate_new_password("old-password-1", "new-password-22").is_ok());
    }
}
