//! Central-configuration HTTP endpoints (story N9).
//!
//! The read surface reports the node's effective central
//! configuration through `crate::config` only — values, sources,
//! and set state, never a secret value — and the write surface
//! changes one non-secret key through the same module's own
//! write path (persisted to the configuration file, validated by
//! the merged load, effective at restart). Both routes are gated
//! through Casbin to the operator-admin `settings` permission,
//! and every successful write is audit-logged with the key and
//! the actor, never the value.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::session::{err, require_auth};
use crate::api::NodeState;
use crate::auth::SessionClaims;
use crate::config::{apply_config_write, config_surface_report, WriteErrorKind};
use crate::rbac::{authorize_tenant, Action, Resource};

#[cfg(test)]
#[path = "config_surface_tests/tests.rs"]
mod tests;

pub(super) fn mount_config_surface_routes(
    router: Router<Arc<NodeState>>,
) -> Router<Arc<NodeState>> {
    router
        .route("/api/settings/config", get(get_config_surface))
        .route("/api/settings/config/{key}", put(put_config_value))
}

#[derive(Deserialize)]
struct UpdateBody {
    value: String,
}

async fn require_settings_permission(
    state: &NodeState,
    headers: &HeaderMap,
    action: Action,
) -> Result<SessionClaims, (StatusCode, Json<Value>)> {
    let claims = require_auth(state, headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Settings, action).await {
        return Err(err(
            StatusCode::FORBIDDEN,
            "operator_admin permission required for node settings",
        ));
    }
    Ok(claims)
}

async fn get_config_surface(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_settings_permission(&state, &headers, Action::Read).await?;
    let report = config_surface_report().map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let body = serde_json::to_value(&report)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(body))
}

async fn put_config_value(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_settings_permission(&state, &headers, Action::Update).await?;
    let outcome = apply_config_write(&key, &body.value).map_err(|e| {
        let status = match e.kind {
            WriteErrorKind::UnknownKey => StatusCode::NOT_FOUND,
            WriteErrorKind::Refused => StatusCode::CONFLICT,
            WriteErrorKind::InvalidValue => StatusCode::BAD_REQUEST,
            WriteErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        err(status, e.message)
    })?;

    // Audit record writes actor and key — NEVER the value.
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "config.updated",
            json!({
                "key": outcome.entry.key,
                "actor": claims.email,
                "appliesAt": outcome.entry.applies_at,
            }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let body = serde_json::to_value(&outcome.entry)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(body))
}
