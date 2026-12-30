//! Account TOTP enrolment, verification, and disable handlers.

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::session::{
    check_totp_rate_limit, delete_secret_ref, err, require_auth, resolve_secret_ref,
    resolve_totp_secret,
};
use crate::api::{
    random_hex, totp_enrollment, verify_password, verify_totp_disable, verify_totp_hex_step,
    NodeState,
};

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
