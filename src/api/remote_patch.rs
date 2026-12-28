//! Remote patch API routes for operator approval/reject
//!
//! Operator admin (with TOTP) can approve/reject patches via dashboard
//! Auto-approved patches bypass this step

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use secrecy::ExposeSecret;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

use super::{NodeState, err, require_auth};
use crate::auth::SessionClaims;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ApprovePatchRequest {
    totp_code: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RejectPatchRequest {
    reason: String,
    totp_code: String,
}

/// GET /api/remote-patches/pending
/// List patches waiting for operator approval
pub(super) async fn list_pending_patches(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;

    // Check operator_admin role
    if !matches!(_claims.role.as_str(), "root" | "operator_admin") {
        return Err(err(
            StatusCode::FORBIDDEN,
            "remote patch approval requires operator_admin role",
        ));
    }

    let Some(patch_gate) = &state.remote_patch_gate else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "remote patch gate not configured",
        ));
    };

    let patches = patch_gate.list_pending_patches().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("failed to list pending patches: {e}"),
        )
    })?;

    Ok(Json(json!({ "patches": patches })))
}

/// POST /api/remote-patches/{id}/approve
/// Operator approves a patch (requires operator_admin + TOTP)
pub(super) async fn approve_patch(
    State(state): State<Arc<NodeState>>,
    Path(patch_id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<ApprovePatchRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;

    // Check operator_admin role
    if !matches!(claims.role.as_str(), "root" | "operator_admin") {
        return Err(err(
            StatusCode::FORBIDDEN,
            "remote patch approval requires operator_admin role",
        ));
    }

    // Verify TOTP
    verify_totp_for_patch(&state, &claims, &req.totp_code).await?;

    let Some(patch_gate) = &state.remote_patch_gate else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "remote patch gate not configured",
        ));
    };

    patch_gate
        .approve_patch(patch_id, claims.user_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({ "status": "approved" })))
}

/// POST /api/remote-patches/{id}/reject
/// Operator rejects a patch
pub(super) async fn reject_patch(
    State(state): State<Arc<NodeState>>,
    Path(patch_id): Path<i64>,
    headers: HeaderMap,
    Json(req): Json<RejectPatchRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;

    // Check operator_admin role
    if !matches!(claims.role.as_str(), "root" | "operator_admin") {
        return Err(err(
            StatusCode::FORBIDDEN,
            "remote patch rejection requires operator_admin role",
        ));
    }

    // Verify TOTP
    verify_totp_for_patch(&state, &claims, &req.totp_code).await?;

    let Some(patch_gate) = &state.remote_patch_gate else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "remote patch gate not configured",
        ));
    };

    patch_gate
        .reject_patch(patch_id, claims.user_id, &req.reason)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({ "status": "rejected" })))
}

/// POST /api/remote-patches/{id}/apply
/// Apply an approved patch with health gate and automatic rollback on failure
pub(super) async fn apply_patch(
    State(state): State<Arc<NodeState>>,
    Path(patch_id): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;

    // Check operator_admin role
    if !matches!(_claims.role.as_str(), "root" | "operator_admin") {
        return Err(err(
            StatusCode::FORBIDDEN,
            "remote patch apply requires operator_admin role",
        ));
    }

    let Some(patch_gate) = &state.remote_patch_gate else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "remote patch gate not configured",
        ));
    };

    patch_gate
        .apply_patch(patch_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({ "status": "applied" })))
}

/// GET /api/remote-patches
/// List all patches (with status filter support)
pub(super) async fn list_patches(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;

    let Some(patch_gate) = &state.remote_patch_gate else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "remote patch gate not configured",
        ));
    };

    // For now, just return pending patches. In production, would support status filtering
    let patches = patch_gate.list_pending_patches().await.map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("failed to list patches: {e}"),
        )
    })?;

    Ok(Json(json!({ "patches": patches })))
}

/// Verify TOTP code for patch approval/rejection
async fn verify_totp_for_patch(
    state: &Arc<NodeState>,
    claims: &SessionClaims,
    totp_code: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
    use crate::auth::verify_totp_hex_step;

    let user = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "user not found"))?;

    if !user.totp_enabled {
        return Err(err(
            StatusCode::FORBIDDEN,
            "TOTP must be enabled for patch operations",
        ));
    }

    let secret = crate::api::session::resolve_totp_secret(state, &user).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to resolve TOTP secret",
        )
    })?;

    let step = verify_totp_hex_step(secret.expose_secret(), totp_code, user.last_totp_step)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid TOTP code"))?;

    state
        .db
        .update_last_totp_step(user.id, step)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tests would require full setup with database, etc.
    // For now, compile-only check
}
