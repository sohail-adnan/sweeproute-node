//! Payout-target view model and payout-receipt reads for
//! the Whop adapter (feature `fiat-whop`, CONTRACTS C44).
//! Split from `whop_gateway.rs` for the file-size gate, like
//! `apply`.
//!
//! The payout target is a display, never a money path: it
//! shows the merchant the address of the wallet SweepRoute
//! provisioned for his project — read from the wallet
//! registry, the same main Base wallet the node's watcher
//! watches — with the steps to register it as a crypto
//! payout method inside his own Whop account. No address is
//! constructed, derived or stored here. Receipts are the
//! watcher-recorded arrivals against that wallet: read-only
//! on every route, informational only.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::session::{err, require_auth};
use crate::api::NodeState;
use crate::db::payout_receipt_json;
use crate::rbac::{authorize_tenant, Action, Resource};
use crate::wallet_registry::{ChainKind, WalletRegistryView};
use crate::whop_gateway::{
    PAYOUT_TARGET_ASSET, PAYOUT_TARGET_NETWORK, PAYOUT_TARGET_STEPS, PAYOUT_TARGET_WARNINGS,
};

use super::{db_error, project_gate};

type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

/// The `payoutTarget` field of the connect response and the
/// connection view: the project's provisioned wallet
/// address with the Base USDC target copy, or JSON `null`
/// when the project has no provisioned wallet yet — never
/// a placeholder, example or zero address.
pub(super) fn payout_target_json(
    state: &NodeState,
    project_id: Uuid,
) -> Result<Value, (StatusCode, Json<Value>)> {
    let registry = state.wallet_registry.lock().map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "wallet registry lock".to_string(),
        )
    })?;
    let Some(entry) = registry.main_wallet(Some(&project_id.to_string()), ChainKind::Base) else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "address": entry.identifier,
        "asset": PAYOUT_TARGET_ASSET,
        "network": PAYOUT_TARGET_NETWORK,
        "steps": PAYOUT_TARGET_STEPS,
        "warnings": PAYOUT_TARGET_WARNINGS,
    }))
}

/// The merchant's payout receipts for his project's
/// connection, newest first. A project with no connection
/// yet has an empty list, not an error: receipts belong to
/// the connection, and there is none to belong to.
pub(super) async fn list_payout_receipts(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    project_gate(&state, &claims, Action::Read, project_id).await?;
    let connection = state
        .db
        .get_whop_connection_for_project(project_id)
        .await
        .map_err(|_| db_error())?;
    let receipts = match &connection {
        Some(connection) => state
            .db
            .list_payout_receipts(connection.id, 100)
            .await
            .map_err(|_| db_error())?,
        None => Vec::new(),
    };
    Ok(Json(json!({
        "receipts": receipts.iter().map(payout_receipt_json).collect::<Vec<_>>(),
    })))
}

/// The operator's read-only per-connection receipt list
/// (tenant scope, like the connection list). A connection
/// outside the caller's tenant answers 404, exactly like a
/// missing one: the operator's oversight never reaches
/// across tenants, and its shape does not confirm that a
/// foreign connection exists.
pub(super) async fn operator_connection_payout_receipts(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(connection_id): Path<Uuid>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Whop, Action::Read).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let connection = state
        .db
        .get_whop_connection(connection_id)
        .await
        .map_err(|_| db_error())?
        .filter(|connection| connection.tenant_id == claims.tenant_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "connection not found"))?;
    let receipts = state
        .db
        .list_payout_receipts(connection.id, 100)
        .await
        .map_err(|_| db_error())?;
    Ok(Json(json!({
        "receipts": receipts.iter().map(payout_receipt_json).collect::<Vec<_>>(),
    })))
}
