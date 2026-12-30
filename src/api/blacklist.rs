//! Issuer blacklist status and pause routes (feature
//! `blacklist-monitor`, CONTRACTS C33).
//!
//! The operator's view of the monitor: the stored blacklist
//! state of every platform and own-tenant target, the active
//! new-invoice pauses, and the playbook's one-step operator
//! action — pause or resume a party's new invoices by hand,
//! without waiting for (or depending on) the auto-pause
//! switch. Every route is Casbin-gated in the tenant domain
//! (`crate::rbac`, resource `blacklist`): root and
//! `operator_admin` hold it, project-scoped roles do not, and
//! there are no inline role checks here. A pause refuses NEW
//! invoice creation only; nothing on these routes moves
//! funds or touches an existing deposit.

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::session::{err, require_auth};
use crate::api::NodeState;
use crate::auth::SessionClaims;
use crate::rbac::{authorize_tenant, Action, Resource};

#[cfg(test)]
#[path = "blacklist_tests/tests.rs"]
mod tests;

pub(super) fn mount_blacklist_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/blacklist/status",
            axum::routing::get(blacklist_status),
        )
        .route("/api/blacklist/pause", axum::routing::post(pause_party))
        .route("/api/blacklist/resume", axum::routing::post(resume_party))
}

async fn gate(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
) -> Result<(), (StatusCode, Json<Value>)> {
    if authorize_tenant(&state.db, claims, Resource::Blacklist, action).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

async fn blacklist_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let states = state
        .db
        .list_blacklist_states(claims.tenant_id)
        .await
        .map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "blacklist state read failed",
            )
        })?;
    let pauses = state
        .db
        .list_blacklist_pauses(claims.tenant_id)
        .await
        .map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "blacklist pause read failed",
            )
        })?;
    let state_rows: Vec<Value> = states
        .iter()
        .map(|row| {
            json!({
                "chainId": row.chain_id,
                "tokenAddress": row.token_address,
                "address": row.address,
                "targetKind": row.target_kind,
                "tenantId": row.tenant_id,
                "projectId": row.project_id,
                "blacklisted": row.blacklisted,
                "firstDetectedBlock": row.first_detected_block,
                "firstDetectedTx": row.first_detected_tx,
                "lastCheckedBlock": row.last_checked_block,
            })
        })
        .collect();
    let pause_rows: Vec<Value> = pauses
        .iter()
        .map(|row| {
            json!({
                "chainId": row.chain_id,
                "scopeKind": row.scope_kind,
                "scopeId": row.scope_id,
                "source": row.source,
                "reason": row.reason,
            })
        })
        .collect();
    Ok(Json(json!({ "states": state_rows, "pauses": pause_rows })))
}

#[derive(Deserialize)]
struct PauseBody {
    #[serde(rename = "chainId")]
    chain_id: i64,
    #[serde(rename = "scopeKind")]
    scope_kind: String,
    #[serde(rename = "scopeId", default)]
    scope_id: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

/// Resolves the body's scope to the row key, enforcing the
/// tenancy rules: a tenant scope is always the caller's own
/// tenant, and a project scope must name one of the caller's
/// own projects. The platform scope (the zero UUID) is the
/// operator-wide action the playbook names.
async fn resolve_scope(
    state: &NodeState,
    claims: &SessionClaims,
    body: &PauseBody,
) -> Result<(&'static str, Uuid), (StatusCode, Json<Value>)> {
    match body.scope_kind.as_str() {
        "platform" => Ok(("platform", Uuid::nil())),
        "tenant" => {
            if let Some(raw) = &body.scope_id {
                let parsed = Uuid::parse_str(raw)
                    .map_err(|_| err(StatusCode::BAD_REQUEST, "scopeId is not a UUID"))?;
                if parsed != claims.tenant_id {
                    return Err(err(
                        StatusCode::FORBIDDEN,
                        "a tenant pause names the caller's own tenant only",
                    ));
                }
            }
            Ok(("tenant", claims.tenant_id))
        }
        "project" => {
            let raw = body
                .scope_id
                .as_deref()
                .ok_or_else(|| err(StatusCode::BAD_REQUEST, "scopeId is required"))?;
            let project_id = Uuid::parse_str(raw)
                .map_err(|_| err(StatusCode::BAD_REQUEST, "scopeId is not a UUID"))?;
            let owner = state
                .db
                .blacklist_project_tenant(project_id)
                .await
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "project lookup failed"))?;
            if owner != Some(claims.tenant_id) {
                return Err(err(StatusCode::NOT_FOUND, "project not found"));
            }
            Ok(("project", project_id))
        }
        _ => Err(err(
            StatusCode::BAD_REQUEST,
            "scopeKind must be platform, tenant or project",
        )),
    }
}

/// The shared head of the pause and resume routes: session
/// authentication, the Casbin update gate, and the tenancy
/// rules on the named scope.
async fn authorized_scope(
    state: &NodeState,
    headers: &HeaderMap,
    body: &PauseBody,
) -> Result<(SessionClaims, &'static str, Uuid), (StatusCode, Json<Value>)> {
    let claims = require_auth(state, headers).await?;
    gate(state, &claims, Action::Update).await?;
    let (scope_kind, scope_id) = resolve_scope(state, &claims, body).await?;
    Ok((claims, scope_kind, scope_id))
}

async fn pause_party(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<PauseBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (claims, scope_kind, scope_id) = authorized_scope(&state, &headers, &body).await?;
    let reason = body
        .reason
        .as_deref()
        .unwrap_or("operator pause from the blacklist status view");
    state
        .db
        .set_blacklist_pause(body.chain_id, scope_kind, scope_id, "operator", reason)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "pause write failed"))?;
    let details = json!({
        "chainId": body.chain_id,
        "scopeKind": scope_kind,
        "scopeId": scope_id,
        "reason": reason,
    });
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "blacklist.pause_set",
            details,
        )
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "audit write failed"))?;
    Ok(Json(json!({
        "chainId": body.chain_id,
        "scopeKind": scope_kind,
        "scopeId": scope_id,
        "paused": true,
    })))
}

async fn resume_party(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<PauseBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (claims, scope_kind, scope_id) = authorized_scope(&state, &headers, &body).await?;
    let lifted = state
        .db
        .clear_blacklist_pause_any_source(body.chain_id, scope_kind, scope_id)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "pause clear failed"))?;
    let details = json!({
        "chainId": body.chain_id,
        "scopeKind": scope_kind,
        "scopeId": scope_id,
        "lifted": lifted,
    });
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "blacklist.pause_lifted",
            details,
        )
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "audit write failed"))?;
    Ok(Json(json!({
        "chainId": body.chain_id,
        "scopeKind": scope_kind,
        "scopeId": scope_id,
        "paused": false,
        "lifted": lifted,
    })))
}
