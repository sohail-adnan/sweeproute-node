//! Merchant off-ramp connection handlers (feature
//! `offramp`): the exchange connection record — create,
//! read, and the maker-checker proposal path for bank or
//! key changes. Split out of `super::offramp` for the line
//! cap; the scope rules live there and in the design.

use std::str::FromStr;
use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::fiat::gate_project;
use super::offramp::{merchant_scope, now_unix, offramp_error, ApiError};
use super::session::{err, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::db::OfframpConnectionRecord;
use crate::offramp::OfframpStore;
use crate::rbac::Action;
use crate::wallet_registry::WalletKind;

fn connection_json(record: &OfframpConnectionRecord) -> Value {
    json!({
        "id": record.id.to_string(),
        "exchangeProfile": record.exchange_profile,
        "baseUrl": record.base_url,
        "apiKeyRef": record.api_key_ref,
        "bankWalletEntryId": record.bank_wallet_entry_id,
        "exchangeBankId": record.exchange_bank_id,
        "fiatCurrency": record.fiat_currency,
        "sellRule": record.sell_rule,
        "limitFloorRate": record.limit_floor_rate,
        "dailyCapMinor": record.daily_cap_minor,
        "status": record.status,
        "pendingChange": if record.pending_proposed_at.is_some() {
            json!({
                "bankWalletEntryId": record.pending_bank_wallet_entry_id,
                "exchangeBankId": record.pending_exchange_bank_id,
                "apiKeyRef": record.pending_api_key_ref,
                "proposedBy": record.pending_proposed_by,
                "effectiveAt": record.pending_effective_at.map(|t| t.unix_timestamp()),
            })
        } else {
            Value::Null
        },
    })
}

pub(super) async fn load_connection(
    state: &NodeState,
    project_id: Uuid,
) -> Result<OfframpConnectionRecord, ApiError> {
    let mut record = state
        .db
        .offramp_connection_by_project(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "no exchange connection is set up for this merchant yet",
            )
        })?;
    apply_cooled_change(state, &mut record).await?;
    Ok(record)
}

/// Apply a pending bank or key change whose cooling period
/// has passed: the pending values become current, the
/// proposal clears, and the application is audited. Called
/// on every connection load, so a change takes effect at
/// the first use after its effective time — never before.
async fn apply_cooled_change(
    state: &NodeState,
    record: &mut OfframpConnectionRecord,
) -> Result<(), ApiError> {
    let Some(effective_at) = record.pending_effective_at else {
        return Ok(());
    };
    if effective_at.unix_timestamp() > now_unix() {
        return Ok(());
    }
    let (Some(bank_entry), Some(bank_id), Some(key_ref)) = (
        record.pending_bank_wallet_entry_id.take(),
        record.pending_exchange_bank_id.take(),
        record.pending_api_key_ref.take(),
    ) else {
        return Ok(());
    };
    record.bank_wallet_entry_id = bank_entry;
    record.exchange_bank_id = bank_id;
    record.api_key_ref = key_ref;
    record.pending_proposed_by = None;
    record.pending_proposed_at = None;
    record.pending_effective_at = None;
    state
        .db
        .upsert_offramp_connection(record)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .db
        .offramp_store()
        .audit(
            record.tenant_id,
            "offramp.connection.change_applied",
            json!({ "projectId": record.project_id.to_string(), "actor": "system:cooling-complete" }),
        )
        .await
        .map_err(offramp_error)?;
    Ok(())
}

/// Shared approval step for both approval routes (merchant
/// second member, or the operator fallback for a
/// single-member project): the approver must not be the
/// proposer, and approval starts the cooling period from
/// central config — it does not apply the change.
async fn approve_pending(
    state: &NodeState,
    record: &mut OfframpConnectionRecord,
    claims: &SessionClaims,
    via: &str,
) -> Result<(), ApiError> {
    let Some(proposed_by) = record.pending_proposed_by.clone() else {
        return Err(err(
            StatusCode::NOT_FOUND,
            "there is no pending bank or key change to approve",
        ));
    };
    if record.pending_effective_at.is_some() {
        return Err(err(
            StatusCode::CONFLICT,
            "this change is already approved and is cooling; it applies when the cooling period ends",
        ));
    }
    if proposed_by == claims.user_id.to_string() {
        return Err(err(
            StatusCode::FORBIDDEN,
            "the member who proposed a bank or key change cannot approve it; a second member must approve",
        ));
    }
    let cooling = crate::config::settings().offramp_change_cooling_secs();
    let now = time::OffsetDateTime::from_unix_timestamp(now_unix())
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    record.pending_effective_at =
        Some(now + time::Duration::seconds(i64::try_from(cooling).unwrap_or(86_400)));
    state
        .db
        .upsert_offramp_connection(record)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .db
        .offramp_store()
        .audit(
            record.tenant_id,
            "offramp.connection.change_approved",
            json!({
                "projectId": record.project_id.to_string(),
                "actor": claims.email,
                "proposedBy": proposed_by,
                "via": via,
                "coolingSecs": cooling,
            }),
        )
        .await
        .map_err(offramp_error)?;
    Ok(())
}

/// Merchant route: a SECOND member of the project approves
/// the pending bank or key change.
pub(super) async fn approve_change(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    let mut record = load_connection(&state, project_id).await?;
    approve_pending(&state, &mut record, &claims, "project_member").await?;
    Ok(Json(json!({ "connection": connection_json(&record) })))
}

/// Operator fallback route: a project with a single member
/// cannot self-approve, so the operator (tenant gate, a
/// different person from the proposer) gives the second
/// approval. The operator approves a CHANGE here; he still
/// cannot create or run a conversion.
pub(super) async fn operator_approve_change(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(connection_id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    super::fiat::gate(&state, &claims, Action::Update).await?;
    let mut record = state
        .db
        .offramp_connection_by_id(connection_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "exchange connection not found"))?;
    if record.tenant_id != claims.tenant_id {
        return Err(err(StatusCode::NOT_FOUND, "exchange connection not found"));
    }
    apply_cooled_change(&state, &mut record).await?;
    approve_pending(&state, &mut record, &claims, "operator").await?;
    Ok(Json(json!({ "connection": connection_json(&record) })))
}

/// Merchant route: cancel the pending change. The current
/// bank and key stay in force.
pub(super) async fn cancel_change(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    let mut record = load_connection(&state, project_id).await?;
    if record.pending_proposed_at.is_none() {
        return Err(err(
            StatusCode::NOT_FOUND,
            "there is no pending bank or key change to cancel",
        ));
    }
    record.pending_bank_wallet_entry_id = None;
    record.pending_exchange_bank_id = None;
    record.pending_api_key_ref = None;
    record.pending_proposed_by = None;
    record.pending_proposed_at = None;
    record.pending_effective_at = None;
    state
        .db
        .upsert_offramp_connection(&record)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .db
        .offramp_store()
        .audit(
            claims.tenant_id,
            "offramp.connection.change_cancelled",
            json!({ "projectId": project_id.to_string(), "actor": claims.email }),
        )
        .await
        .map_err(offramp_error)?;
    Ok(Json(json!({ "connection": connection_json(&record) })))
}

pub(super) async fn get_connection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let record = load_connection(&state, project_id).await?;
    Ok(Json(json!({ "connection": connection_json(&record) })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PutConnectionBody {
    exchange_profile: String,
    base_url: String,
    api_key_ref: String,
    bank_wallet_entry_id: String,
    exchange_bank_id: String,
    fiat_currency: String,
    sell_rule: String,
    limit_floor_rate: Option<String>,
    daily_cap_minor: Option<i64>,
    status: Option<String>,
}

pub(super) async fn put_connection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<PutConnectionBody>,
) -> Result<Json<Value>, ApiError> {
    let claims: SessionClaims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    if !body.api_key_ref.starts_with("secret://") {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "the exchange key must be given as a secret:// reference, never a key value",
        ));
    }
    if body.sell_rule != "market" && body.sell_rule != "limit" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "sell rule must be market or limit",
        ));
    }
    if body.sell_rule == "limit" {
        let floor = body.limit_floor_rate.as_deref().unwrap_or("");
        if Decimal::from_str(floor).is_err() {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "a limit rule needs a numeric floor rate",
            ));
        }
    }
    // The bank entry must be this project's own registered
    // fiat wallet-registry entry: the connection can only
    // ever name an account the merchant registered himself.
    {
        let registry = state.wallet_registry.lock().map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "wallet registry unavailable",
            )
        })?;
        let scope = merchant_scope(project_id);
        let entry = registry
            .wallet_scoped(&scope, &body.bank_wallet_entry_id)
            .ok_or_else(|| {
                err(
                    StatusCode::BAD_REQUEST,
                    "the bank account must be a wallet-registry entry of this merchant",
                )
            })?;
        if !matches!(entry.kind, WalletKind::Fiat { .. }) {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "the bank account entry must be a fiat account entry",
            ));
        }
    }
    let existing = state
        .db
        .offramp_connection_by_project(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let now = time::OffsetDateTime::from_unix_timestamp(now_unix())
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let store = state.db.offramp_store();
    let record = match existing {
        None => {
            let record = OfframpConnectionRecord {
                id: Uuid::new_v4(),
                tenant_id: claims.tenant_id,
                project_id,
                exchange_profile: body.exchange_profile,
                base_url: body.base_url,
                api_key_ref: body.api_key_ref,
                bank_wallet_entry_id: body.bank_wallet_entry_id,
                exchange_bank_id: body.exchange_bank_id,
                fiat_currency: body.fiat_currency,
                sell_rule: body.sell_rule,
                limit_floor_rate: body.limit_floor_rate,
                daily_cap_minor: body.daily_cap_minor,
                status: "active".to_string(),
                pending_bank_wallet_entry_id: None,
                pending_exchange_bank_id: None,
                pending_api_key_ref: None,
                pending_proposed_by: None,
                pending_proposed_at: None,
                pending_effective_at: None,
                created_at: now,
                updated_at: now,
            };
            state
                .db
                .upsert_offramp_connection(&record)
                .await
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            store
                .audit(
                    claims.tenant_id,
                    "offramp.connection.created",
                    json!({ "projectId": project_id.to_string(), "actor": claims.email }),
                )
                .await
                .map_err(offramp_error)?;
            record
        }
        Some(mut record) => {
            let sensitive_change = record.bank_wallet_entry_id != body.bank_wallet_entry_id
                || record.exchange_bank_id != body.exchange_bank_id
                || record.api_key_ref != body.api_key_ref;
            // Non-sensitive settings apply at once.
            record.exchange_profile = body.exchange_profile;
            record.base_url = body.base_url;
            record.fiat_currency = body.fiat_currency;
            record.sell_rule = body.sell_rule;
            record.limit_floor_rate = body.limit_floor_rate;
            record.daily_cap_minor = body.daily_cap_minor;
            if let Some(status) = body.status {
                if status != "active" && status != "paused" {
                    return Err(err(
                        StatusCode::BAD_REQUEST,
                        "status must be active or paused",
                    ));
                }
                record.status = status;
            }
            if sensitive_change {
                // Bank or key: maker-checker + cooling. The
                // proposal is stored, never applied here. A
                // second member approves it (approve-change),
                // and only then does the cooling period from
                // central config start; the change applies
                // lazily once the cooling time has passed.
                record.pending_bank_wallet_entry_id = Some(body.bank_wallet_entry_id);
                record.pending_exchange_bank_id = Some(body.exchange_bank_id);
                record.pending_api_key_ref = Some(body.api_key_ref);
                record.pending_proposed_by = Some(claims.user_id.to_string());
                record.pending_proposed_at = Some(now);
                record.pending_effective_at = None;
                state
                    .db
                    .upsert_offramp_connection(&record)
                    .await
                    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                store
                    .audit(
                        claims.tenant_id,
                        "offramp.connection.change_proposed",
                        json!({ "projectId": project_id.to_string(), "actor": claims.email }),
                    )
                    .await
                    .map_err(offramp_error)?;
            } else {
                state
                    .db
                    .upsert_offramp_connection(&record)
                    .await
                    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                store
                    .audit(
                        claims.tenant_id,
                        "offramp.connection.updated",
                        json!({ "projectId": project_id.to_string(), "actor": claims.email }),
                    )
                    .await
                    .map_err(offramp_error)?;
            }
            record
        }
    };
    Ok(Json(json!({ "connection": connection_json(&record) })))
}
