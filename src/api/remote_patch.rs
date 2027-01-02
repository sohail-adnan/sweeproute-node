//! Remote patch HTTP handlers (feature `remote-patch`,
//! off by default).
//!
//! Every handler follows the same order:
//! 1. authenticate the caller,
//! 2. gate with the Casbin enforcer (`crate::rbac`,
//!    resource `remote_patch`) in the tenant domain —
//!    only root / `operator_admin` policies grant it, so
//!    merchant-scoped roles get 403 before the book is
//!    touched,
//! 3. for approve and apply, verify the operator's TOTP
//!    code (the original design's operator approval),
//! 4. only then touch the patch book.
//!
//! Apply passes the live database health result
//! (`state.db.health()`) into the book, whose health gate
//! uses the real `crate::health` function.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use secrecy::ExposeSecret;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::session::{err, lock_or_unavailable, require_tenant_perm, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::rbac::{Action, Resource};
use crate::remote_patch::{checksum_hex, PatchError, RemotePatchManifest};

pub(super) fn mount_remote_patch_routes(
    router: axum::Router<Arc<NodeState>>,
    modules: sweeproute_modules::ModuleSet,
) -> axum::Router<Arc<NodeState>> {
    if !modules.is_enabled(sweeproute_modules::Module::RemotePatch) {
        return router;
    }
    router
        .route(
            "/api/remote-patches",
            axum::routing::get(list_patches).post(offer_patch),
        )
        .route(
            "/api/remote-patches/{id}/approve",
            axum::routing::post(approve_patch),
        )
        .route(
            "/api/remote-patches/{id}/reject",
            axum::routing::post(reject_patch),
        )
        .route(
            "/api/remote-patches/{id}/apply",
            axum::routing::post(apply_patch),
        )
        .route(
            "/api/remote-patches/kill-switch",
            axum::routing::post(set_kill_switch),
        )
        .route(
            "/api/remote-patches/{id}/rollback",
            axum::routing::post(rollback_patch),
        )
}

async fn verify_totp(
    state: &NodeState,
    claims: &SessionClaims,
    code: &str,
) -> Result<(), (StatusCode, Json<Value>)> {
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
    let secret = super::session::resolve_totp_secret(state, &user).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to resolve TOTP secret",
        )
    })?;
    let step = crate::auth::verify_totp_hex_step(secret.expose_secret(), code, user.last_totp_step)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid TOTP code"))?;
    state
        .db
        .update_last_totp_step(user.id, step)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(())
}

fn patch_error(error: &PatchError) -> (StatusCode, Json<Value>) {
    let status = match error {
        PatchError::BadSignature
        | PatchError::BadChecksum
        | PatchError::BadVersion(_)
        | PatchError::Downgrade { .. } => StatusCode::BAD_REQUEST,
        PatchError::NotFound => StatusCode::NOT_FOUND,
        PatchError::KillSwitchEngaged
        | PatchError::HealthGateFailed
        | PatchError::InvalidTransition { .. } => StatusCode::CONFLICT,
        PatchError::NoVerifyingKey => StatusCode::SERVICE_UNAVAILABLE,
    };
    err(status, error.to_string())
}

fn book(
    state: &NodeState,
) -> Result<std::sync::MutexGuard<'_, crate::remote_patch::PatchBook>, (StatusCode, Json<Value>)> {
    lock_or_unavailable(&state.remote_patch, "remote patch store unavailable")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct KillSwitchBody {
    totp_code: String,
    engaged: bool,
}

/// Engage or release the kill-switch. While engaged, the
/// book refuses every apply before any state changes.
pub(super) async fn set_kill_switch(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<KillSwitchBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(&state, &claims, Resource::RemotePatch, Action::Update, "insufficient role").await?;
    verify_totp(&state, &claims, &body.totp_code).await?;
    let mut guard = book(&state)?;
    if body.engaged {
        guard.engage_kill_switch();
    } else {
        guard.release_kill_switch();
    }
    Ok(Json(
        json!({ "killSwitchEngaged": guard.kill_switch_engaged() }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TotpBody {
    totp_code: String,
}

pub(super) async fn offer_patch(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(manifest): Json<RemotePatchManifest>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(&state, &claims, Resource::RemotePatch, Action::Create, "insufficient role").await?;
    let id = Uuid::new_v4();
    book(&state)?
        .offer(manifest, id)
        .map_err(|e| patch_error(&e))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "status": "offered" })),
    ))
}

pub(super) async fn list_patches(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(&state, &claims, Resource::RemotePatch, Action::Read, "insufficient role").await?;
    let guard = book(&state)?;
    let rows: Vec<Value> = guard
        .list()
        .iter()
        .map(|r| json!({ "id": r.id(), "version": r.version(), "status": r.status().as_str() }))
        .collect();
    Ok(Json(
        json!({ "patches": rows, "currentVersion": guard.current_version(), "currentChecksum": guard.current_payload().map(checksum_hex), "killSwitchEngaged": guard.kill_switch_engaged() }),
    ))
}

pub(super) async fn approve_patch(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<TotpBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(&state, &claims, Resource::RemotePatch, Action::Approve, "insufficient role").await?;
    verify_totp(&state, &claims, &body.totp_code).await?;
    book(&state)?
        .approve(id, claims.user_id)
        .map_err(|e| patch_error(&e))?;
    Ok(Json(json!({ "id": id, "status": "approved" })))
}

pub(super) async fn reject_patch(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<TotpBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(&state, &claims, Resource::RemotePatch, Action::Approve, "insufficient role").await?;
    verify_totp(&state, &claims, &body.totp_code).await?;
    book(&state)?
        .reject(id, claims.user_id)
        .map_err(|e| patch_error(&e))?;
    Ok(Json(json!({ "id": id, "status": "rejected" })))
}

pub(super) async fn apply_patch(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<TotpBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(&state, &claims, Resource::RemotePatch, Action::Update, "insufficient role").await?;
    verify_totp(&state, &claims, &body.totp_code).await?;
    let db_ok = state.db.health().await;
    book(&state)?
        .apply(id, db_ok)
        .map_err(|e| patch_error(&e))?;
    Ok(Json(json!({ "id": id, "status": "applied" })))
}

pub(super) async fn rollback_patch(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<TotpBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(&state, &claims, Resource::RemotePatch, Action::Update, "insufficient role").await?;
    verify_totp(&state, &claims, &body.totp_code).await?;
    let mut guard = book(&state)?;
    guard.rollback(id).map_err(|e| patch_error(&e))?;
    Ok(Json(
        json!({ "id": id, "status": "rolled_back", "currentVersion": guard.current_version() }),
    ))
}
