//! Account user invite, listing, password change, and password reset handlers.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::session::{
    check_sensitive_auth_rate_limit, err, require_auth, require_tenant_perm,
};
use crate::api::{hash_password, random_hex, verify_password, NodeState};

/// The one audit-write shape for this module: every account action
/// records tenant, actor, action and details through here, so the
/// write and its error mapping exist exactly once in this file.
async fn write_account_audit(
    state: &NodeState,
    tenant_id: Uuid,
    actor: Option<Uuid>,
    action: &str,
    details: Value,
) -> Result<(), (StatusCode, Json<Value>)> {
    state
        .db
        .write_audit(tenant_id, actor, action, details)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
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
    require_tenant_perm(
        &state,
        &claims,
        crate::rbac::Resource::User,
        crate::rbac::Action::Invite,
        "only root/operator_admin can invite users",
    )
    .await?;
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
    write_account_audit(
        &state,
        claims.tenant_id,
        Some(claims.user_id),
        "user.invited",
        json!({ "userId": uid, "role": body.role }),
    )
    .await?;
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
    write_account_audit(
        &state,
        claims.tenant_id,
        Some(claims.user_id),
        "password.changed",
        json!({}),
    )
    .await?;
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
    require_tenant_perm(
        &state,
        &claims,
        crate::rbac::Resource::User,
        crate::rbac::Action::Read,
        "only root or operator admin can see the user list",
    )
    .await?;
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

/// The one reset-token issuing path, shared by the self-service
/// request below and the operator-initiated reset (N-A1): a fresh
/// token is created (hash only in the database, migration 0033;
/// creating it supersedes any still-unused earlier token for the
/// user) and the raw token is queued through the one email outbox
/// as the `password_reset` template. Returns the raw token: it
/// exists in plain form only in the caller's hands — the outbox
/// params and, for the operator path, the single trigger response —
/// and is never logged.
async fn issue_password_reset(
    state: &NodeState,
    tenant_id: Uuid,
    user_id: Uuid,
    email: &str,
) -> Result<String, (StatusCode, Json<Value>)> {
    let token = random_hex(32);
    state
        .db
        .create_password_reset_token(
            tenant_id,
            user_id,
            &crate::auth::sha256_hex(&token),
            PASSWORD_RESET_TTL_MINUTES,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .db
        .enqueue_email(
            "password_reset",
            email,
            json!({
                "token": token,
                "resetPath": format!("/forgot-password?token={token}"),
                "expiresMinutes": PASSWORD_RESET_TTL_MINUTES.to_string(),
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(token)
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
        issue_password_reset(&state, user.tenant_id, user.id, &user.email).await?;
        write_account_audit(
            &state,
            user.tenant_id,
            Some(user.id),
            "auth.password_reset.requested",
            json!({ "email": user.email }),
        )
        .await?;
    }
    Ok(Json(json!({
        "ok": true,
        "message": "If that email has an account, a reset code is on its way. It works for 60 minutes.",
    })))
}

/// Operator-initiated reset (N-A1, issue 416). An actor holding the
/// tenant user-administration permission (`user:update`, the same
/// Casbin gate as role assignment) triggers a reset for a user in
/// his own tenant. It reuses the one token machinery through
/// `issue_password_reset`: same 60-minute TTL, same outbox delivery
/// when mail is configured, same `/forgot-password` completion path.
///
/// Two delivery paths, one token: the outbox email exactly as the
/// self-service flow queues it, and — so recovery also works on a
/// node with no mail configured, where the outbox send fails
/// `EmailError::NotConfigured` — the reset link returned ONCE in
/// this response for the operator to hand over. Reveal-once is
/// enforced by construction: the database stores only the token
/// hash, the plain token exists only in this response (and the
/// outbox params the mail job consumes), no route reads it back,
/// and triggering again supersedes the earlier token instead of
/// re-revealing it. The token is never logged and never appears in
/// the audit details.
///
/// Triggering ends the target's existing sessions at trigger time
/// (every refresh family revoked, which also kills issued access
/// tokens); `password_reset_complete` revokes again on completion.
/// A target outside the actor's tenant is refused with the same
/// 404 as an unknown user, and the attempt is audit-logged under
/// the actor's tenant as `auth.password_reset.operator_denied`.
pub(super) async fn operator_password_reset(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(user_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    check_sensitive_auth_rate_limit(
        &state,
        &format!("auth:password-reset:operator:{}:{user_id}", claims.user_id),
    )?;
    require_tenant_perm(
        &state,
        &claims,
        crate::rbac::Resource::User,
        crate::rbac::Action::Update,
        "permission user:update required to reset a user's password",
    )
    .await?;
    let users = state
        .db
        .list_users(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let Some(target) = users.iter().find(|u| u.id == user_id) else {
        if let Some(target_tenant_id) = state
            .db
            .find_user_tenant_id(user_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        {
            write_account_audit(
                &state,
                claims.tenant_id,
                Some(claims.user_id),
                "auth.password_reset.operator_denied",
                json!({
                    "targetUserId": user_id,
                    "targetTenantId": target_tenant_id,
                    "reason": "cross_tenant",
                }),
            )
            .await?;
        }
        return Err(err(StatusCode::NOT_FOUND, "user not found"));
    };
    let target_id = target.id;
    let target_email = target.email.clone();
    let token = issue_password_reset(&state, claims.tenant_id, target_id, &target_email).await?;
    state
        .db
        .revoke_all_refresh_families(target_id, "password_reset_operator")
        .await;
    write_account_audit(
        &state,
        claims.tenant_id,
        Some(claims.user_id),
        "auth.password_reset.requested",
        json!({
            "targetUserId": target_id,
            "email": target_email,
            "initiatedBy": "operator",
        }),
    )
    .await?;
    Ok(Json(json!({
        "ok": true,
        "userId": target_id,
        "email": target_email,
        "resetPath": format!("/forgot-password?token={token}"),
        "expiresMinutes": PASSWORD_RESET_TTL_MINUTES,
        "message": "Reset started. This link is shown once only — copy it now and give it to the user in a safe way. It works for 60 minutes. Every existing session for this user has ended.",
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
    write_account_audit(
        &state,
        claim.tenant_id,
        Some(claim.user_id),
        "auth.password_reset.completed",
        json!({ "email": claim.email }),
    )
    .await?;
    Ok(Json(json!({
        "ok": true,
        "message": "Password reset. Every session ended. Sign in with the new password.",
    })))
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
