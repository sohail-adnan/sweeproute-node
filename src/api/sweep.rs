//! Sweep-confirmation request validation (split from `api.rs` for the
//! Rust quality-gate file-size ratchet; behaviour unchanged).

use axum::{http::StatusCode, Json};
use serde::Deserialize;
use serde_json::Value;
use sweeproute_core::evm::parse_bytes32;

use super::session::err;
use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::HeaderMap,
};
use serde_json::json;
use uuid::Uuid;

use super::{format_eip55, require_auth, NodeState};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConfirmSweepReq {
    #[serde(default)]
    pub(super) tx_hash: Option<String>,
}

pub(super) fn required_confirm_tx_hash(
    body: &ConfirmSweepReq,
) -> Result<&str, (StatusCode, Json<Value>)> {
    let tx_hash = body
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
    parse_bytes32(tx_hash).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(tx_hash)
}

#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub(super) async fn list_sweeps(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_tenant(
        &state.db,
        &claims,
        crate::rbac::Resource::Sweep,
        crate::rbac::Action::Read,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let batches = state
        .db
        .list_sweep_batches(claims.tenant_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "batches": batches })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TriggerSweepReq {
    chain_id: u64,
}

#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub(super) async fn trigger_sweep(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TriggerSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_tenant(
        &state.db,
        &claims,
        crate::rbac::Resource::Sweep,
        crate::rbac::Action::Update,
    )
    .await
    {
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
pub(super) struct SubmitSweepReq {
    tx_hash: String,
}

#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub(super) async fn mark_sweep_submitted(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(batch_id): Path<Uuid>,
    Json(body): Json<SubmitSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_tenant(
        &state.db,
        &claims,
        crate::rbac::Resource::Sweep,
        crate::rbac::Action::Update,
    )
    .await
    {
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

#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub(super) async fn mark_sweep_confirmed(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(batch_id): Path<Uuid>,
    Json(body): Json<ConfirmSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_tenant(
        &state.db,
        &claims,
        crate::rbac::Resource::Sweep,
        crate::rbac::Action::Update,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let tx_hash_raw = required_confirm_tx_hash(&body)?;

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
        &rpc_cfg.rpc_urls,
        batch.chain_id as u64,
        expected_factory,
        expected_calldata,
        stored_tx,
        rpc_cfg.confirmations,
    )
    .await
    .map_err(|e| err(StatusCode::CONFLICT, e.to_string()))?;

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
    // C46: a manually confirmed batch accrues its platform
    // fees into the unified ledger, exactly like the sweeper
    // loop's auto-confirm and reconcile paths.
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    crate::fee_sweep_wiring::FeeSweepHandles::new(
        state.wallet_registry.clone(),
        state.wallet_persist.clone(),
    )
    .accrue_confirmed_batch(&state.db, batch_id, crate::signed_config::unix_now())
    .await;
    Ok(Json(
        json!({ "status": "confirmed", "batchId": batch_id, "txHash": verified_tx, "receiptVerified": true }),
    ))
}

#[derive(Deserialize)]
pub(super) struct RequeueSweepReq {
    #[serde(default)]
    reason: Option<String>,
}

#[cfg_attr(not(feature = "sweeper"), allow(dead_code))]
pub(super) async fn requeue_sweep(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(batch_id): Path<Uuid>,
    Json(body): Json<RequeueSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_tenant(
        &state.db,
        &claims,
        crate::rbac::Resource::Sweep,
        crate::rbac::Action::Update,
    )
    .await
    {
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
