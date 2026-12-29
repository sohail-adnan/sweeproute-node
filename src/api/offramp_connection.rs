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

/// Cooling period for a bank or key change before the
/// one-click may use the new values. Packet 3 moves this to
/// central config (`offramp_change_cooling_secs`); the value
/// here is the design's default of 24 hours.
const CHANGE_COOLING_SECS: i64 = 86_400;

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
    state
        .db
        .offramp_connection_by_project(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "no exchange connection is set up for this merchant yet",
            )
        })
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
                // proposal is stored, never applied here; the
                // approval step lands in packet 3.
                record.pending_bank_wallet_entry_id = Some(body.bank_wallet_entry_id);
                record.pending_exchange_bank_id = Some(body.exchange_bank_id);
                record.pending_api_key_ref = Some(body.api_key_ref);
                record.pending_proposed_by = Some(claims.user_id.to_string());
                record.pending_proposed_at = Some(now);
                record.pending_effective_at =
                    Some(now + time::Duration::seconds(CHANGE_COOLING_SECS));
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
