//! Foundation payout HTTP handlers (feature `payouts`,
//! off by default).
//!
//! Every handler follows the same order, with no
//! exceptions:
//! 1. authenticate the caller,
//! 2. gate with the Casbin enforcer (`crate::rbac`,
//!    resource `payout`) for the caller's project,
//! 3. only then touch the payout store, which is the
//!    database (`crate::db`, `foundation_payouts` table).
//!    The store re-checks tenant and project before it
//!    mutates anything. No payout record is held in
//!    memory by this layer.
//!
//! A caller without a Casbin grant for the project --
//! a viewer, a project lead, a merchant from another
//! project, or anyone from another tenant -- gets 403
//! and the store is never reached, so nothing can be
//! created, approved or changed by them.
//!
//! The submit handler is honest about this packet's
//! scope: no chain submitter is wired, so it returns
//! 501 with `submitted: false` and a null transaction
//! hash, and the payout stays approved.
//!
//! Times in responses are RFC 3339 timestamps, matching
//! the `TIMESTAMPTZ` columns the records are stored in.

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};
use uuid::Uuid;

use super::session::{err, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::foundation_payouts::{CreatePayoutInput, Payout, PayoutActor, PayoutError};
use crate::rbac::{authorize_project, Action, Resource};

/// Mount the payout routes, only while the payouts
/// module is enabled in the module set.
pub(super) fn mount_payout_routes(
    router: axum::Router<Arc<NodeState>>,
    modules: sweeproute_modules::ModuleSet,
) -> axum::Router<Arc<NodeState>> {
    if !modules.is_enabled(sweeproute_modules::Module::Payouts) {
        return router;
    }
    router
        .route(
            "/api/payouts",
            axum::routing::get(list_payouts).post(create_payout),
        )
        .route("/api/payouts/{id}", axum::routing::get(get_payout))
        .route("/api/payouts/{id}/otp", axum::routing::post(issue_otp))
        .route(
            "/api/payouts/{id}/approve",
            axum::routing::post(approve_payout),
        )
        .route(
            "/api/payouts/{id}/submit",
            axum::routing::post(submit_payout),
        )
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

/// Format a stored timestamp for the wire. Formatting an
/// `OffsetDateTime` as RFC 3339 cannot fail for values
/// that came from the database; the fallback is the
/// value's own debug form, never an invented time.
fn rfc3339(value: OffsetDateTime) -> String {
    value.format(&Rfc3339).unwrap_or_else(|_| value.to_string())
}

fn rfc3339_opt(value: Option<OffsetDateTime>) -> Value {
    value.map_or(Value::Null, |ts| json!(rfc3339(ts)))
}

fn actor(claims: &SessionClaims, project_id: Uuid) -> PayoutActor {
    PayoutActor {
        user: claims.user_id,
        tenant: claims.tenant_id,
        project: project_id,
    }
}

/// The Casbin gate. Runs before any store access in every
/// handler below.
async fn gate(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
    project_id: Uuid,
) -> Result<(), (StatusCode, Json<Value>)> {
    if authorize_project(&state.db, claims, Resource::Payout, action, project_id).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

fn payout_json(payout: &Payout) -> Value {
    json!({
        "id": payout.id(),
        "tenantId": payout.tenant_id(),
        "projectId": payout.project_id(),
        "chainId": payout.chain_id(),
        "tokenAddress": payout.token_address(),
        "tokenSymbol": payout.token_symbol(),
        "tokenDecimals": payout.token_decimals(),
        "amount": payout.amount(),
        "recipientAddress": payout.recipient_address(),
        "recipientChecksum": payout.recipient_checksum(),
        "makerUserId": payout.maker_user_id(),
        "approverUserId": payout.approver_user_id(),
        "status": payout.status().as_str(),
        "idempotencyKey": payout.idempotency_key(),
        "txHash": payout.tx_hash(),
        "createdAt": rfc3339(payout.created_at()),
        "approvedAt": rfc3339_opt(payout.approved_at()),
        "updatedAt": rfc3339(payout.updated_at()),
    })
}

fn payout_error(error: &PayoutError) -> (StatusCode, Json<Value>) {
    let status = match error {
        PayoutError::Validation(_) | PayoutError::ChainNotTestnet { .. } => StatusCode::BAD_REQUEST,
        PayoutError::IdempotencyConflict => StatusCode::CONFLICT,
        PayoutError::NotFound => StatusCode::NOT_FOUND,
        PayoutError::CrossTenant | PayoutError::SelfApproval => StatusCode::FORBIDDEN,
        PayoutError::InvalidTransition
        | PayoutError::OtpRequired
        | PayoutError::OtpAlreadyUsed
        | PayoutError::OtpExpired
        | PayoutError::InvalidOtp => StatusCode::UNPROCESSABLE_ENTITY,
        PayoutError::NotSubmitted => StatusCode::NOT_IMPLEMENTED,
        // Store failures are server-side: the detail goes
        // to the server log only, never to the caller.
        PayoutError::Store(detail) => {
            tracing::error!("payout store error: {detail}");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    };
    let message = if matches!(error, PayoutError::Store(_)) {
        "payout store unavailable".to_string()
    } else {
        error.to_string()
    };
    err(status, message)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreatePayoutBody {
    project_id: Uuid,
    chain_id: i64,
    token_address: String,
    token_symbol: String,
    token_decimals: i64,
    amount: String,
    recipient_address: String,
    idempotency_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProjectQuery {
    project_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProjectBody {
    project_id: Uuid,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ApproveBody {
    project_id: Uuid,
    otp_code: String,
}

pub(super) async fn create_payout(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreatePayoutBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create, body.project_id).await?;
    let input = CreatePayoutInput {
        chain_id: body.chain_id,
        token_address: body.token_address,
        token_symbol: body.token_symbol,
        token_decimals: body.token_decimals,
        amount: body.amount,
        recipient_address: body.recipient_address,
        idempotency_key: body.idempotency_key,
    };
    let payout = state
        .db
        .create_payout(
            &actor(&claims, body.project_id),
            &input,
            Uuid::new_v4(),
            now(),
        )
        .await
        .map_err(|e| payout_error(&e))?;
    Ok((StatusCode::CREATED, Json(payout_json(&payout))))
}

pub(super) async fn list_payouts(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read, query.project_id).await?;
    let payouts = state
        .db
        .list_payouts(&actor(&claims, query.project_id))
        .await
        .map_err(|e| payout_error(&e))?;
    let rows: Vec<Value> = payouts.iter().map(payout_json).collect();
    Ok(Json(json!({ "payouts": rows, "count": rows.len() })))
}

pub(super) async fn get_payout(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read, query.project_id).await?;
    let payout = state
        .db
        .get_payout(&actor(&claims, query.project_id), id)
        .await
        .map_err(|e| payout_error(&e))?;
    Ok(Json(payout_json(&payout)))
}

pub(super) async fn issue_otp(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<ProjectBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update, body.project_id).await?;
    let entropy = crate::auth::random_hex(16);
    let issued = state
        .db
        .issue_payout_otp(
            &actor(&claims, body.project_id),
            id,
            entropy.as_bytes(),
            now(),
        )
        .await
        .map_err(|e| payout_error(&e))?;
    // The plaintext code is shown only on a dev/test node
    // (allow_dev_defaults), where it stands in for the
    // out-of-band delivery a production packet must wire.
    // On any other node the code is not returned at all.
    if state.allow_dev_defaults {
        Ok(Json(json!({
            "payoutId": id,
            "otpCode": issued.code,
            "expiresAt": rfc3339(issued.expires_at),
            "delivery": "dev-mode response (testnet only)",
        })))
    } else {
        Ok(Json(json!({
            "payoutId": id,
            "expiresAt": rfc3339(issued.expires_at),
            "delivery": "out-of-band delivery not wired in this packet",
        })))
    }
}

pub(super) async fn approve_payout(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<ApproveBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Approve, body.project_id).await?;
    let payout = state
        .db
        .approve_payout(&actor(&claims, body.project_id), id, &body.otp_code, now())
        .await
        .map_err(|e| payout_error(&e))?;
    Ok(Json(payout_json(&payout)))
}

pub(super) async fn submit_payout(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<ProjectBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update, body.project_id).await?;
    let refused = state
        .db
        .submit_payout(&actor(&claims, body.project_id), id)
        .await;
    match refused {
        Err(PayoutError::NotSubmitted) => Err(err(
            StatusCode::NOT_IMPLEMENTED,
            "not submitted: no chain submitter is wired in this packet; txHash stays null",
        )),
        Err(e) => Err(payout_error(&e)),
        Ok(payout) => Ok(Json(payout_json(&payout))),
    }
}
