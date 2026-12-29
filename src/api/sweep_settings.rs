//! Sweep-settings handlers for a project (split from
//! `api/merchant.rs` for the C16 module-size ratchet; behaviour
//! unchanged, routes and wire shapes identical).

#[cfg(feature = "sweeper")]
use std::sync::Arc;

#[cfg(feature = "sweeper")]
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
#[cfg(feature = "sweeper")]
use serde::Deserialize;
#[cfg(feature = "sweeper")]
use serde_json::{json, Value};
#[cfg(feature = "sweeper")]
use uuid::Uuid;

#[cfg(feature = "sweeper")]
use super::session::{err, require_auth, resolve_chain_token};
#[cfg(feature = "sweeper")]
use super::NodeState;

#[cfg(feature = "sweeper")]
pub(super) async fn list_sweep_settings(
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

#[cfg(feature = "sweeper")]
#[derive(Deserialize)]
#[cfg_attr(feature = "validation", derive(garde::Validate))]
#[serde(rename_all = "camelCase")]
pub(super) struct UpsertSweepSettingReq {
    #[cfg_attr(feature = "validation", garde(skip))]
    chain_id: u64,
    #[serde(default = "default_zero")]
    #[cfg_attr(feature = "validation", garde(skip))]
    address_activation_balance: String,
    #[serde(default = "default_zero")]
    #[cfg_attr(feature = "validation", garde(skip))]
    min_sweep_amount: String,
    #[serde(default = "default_wait")]
    #[cfg_attr(feature = "validation", garde(skip))]
    max_sweep_wait_secs: i32,
    #[serde(default = "default_status")]
    #[cfg_attr(
        feature = "validation",
        garde(custom(crate::validation::valid_fee_status))
    )]
    fee_status: String,
    #[serde(default = "default_rate")]
    #[cfg_attr(feature = "validation", garde(skip))]
    contract_rate_bps: i16,
}

pub(super) fn default_zero() -> String {
    "0".to_string()
}
pub(super) fn default_wait() -> i32 {
    21600
}
pub(super) fn default_status() -> String {
    "planned".to_string()
}
pub(super) fn default_rate() -> i16 {
    100
}

#[cfg(feature = "sweeper")]
pub(super) async fn upsert_sweep_setting(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<UpsertSweepSettingReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_project(
        &state.db,
        &claims,
        crate::rbac::Resource::Project,
        crate::rbac::Action::Update,
        project_id,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    #[cfg(feature = "validation")]
    if let Err(report) = garde::Validate::validate(&body) {
        return Err(err(
            StatusCode::BAD_REQUEST,
            crate::validation::first_validation_error(report),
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
