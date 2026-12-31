//! Whop refund handler, split from `whop_gateway.rs` for the
//! 800-line module cap.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::super::super::super::super::{err, require_auth};
use super::super::super::super::NodeState;
use super::{db_error, project_gate, provider_error, ApiResult};
use crate::db::{session_json, WhopLedgerInsert};
use crate::rbac::Action;
use crate::whop_gateway::WhopProvider;

#[derive(Deserialize, Default)]
pub(super) struct RefundBody {
    #[serde(rename = "amountMinor", default)]
    amount_minor: Option<i64>,
}

/// Refund one session's payment, fully or partially. The
/// merchant acts inside his own project scope; the click is
/// recorded in the ledger BEFORE the provider call, with one
/// idempotency key the provider call carries, so a retried
/// click cannot refund twice. The session's refunded state is
/// set from Whop's own cumulative report, never from our sum.
pub(super) async fn refund_session(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, session_id)): Path<(Uuid, Uuid)>,
    body: Option<Json<RefundBody>>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    project_gate(&state, &claims, Action::Update, project_id).await?;
    if let Some(reason) = &state.whop.unconfigured_reason {
        return Err(err(StatusCode::SERVICE_UNAVAILABLE, reason.clone()));
    }
    let requested = body.and_then(|Json(parsed)| parsed.amount_minor);
    if requested.is_some_and(|amount| amount <= 0) {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "amountMinor must be positive when given",
        ));
    }
    let session = state
        .db
        .get_whop_session_for_project(project_id, session_id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "session not found"))?;
    if !matches!(session.status.as_str(), "paid" | "dispute_won") {
        return Err(err(
            StatusCode::CONFLICT,
            "only a paid session can be refunded",
        ));
    }
    let Some(payment_id) = session.whop_payment_id.clone() else {
        return Err(err(
            StatusCode::CONFLICT,
            "no Whop payment has been recorded for this session yet",
        ));
    };
    if let Some(amount) = requested
        && amount > session.amount_minor
    {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "amountMinor ({amount}) exceeds the session's paid amount ({})",
                session.amount_minor
            ),
        ));
    }
    let connection = state
        .db
        .get_whop_connection(session.connection_id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "connection not found"))?;
    let idempotency_key = Uuid::new_v4().to_string();
    state
        .db
        .insert_whop_ledger_event(&WhopLedgerInsert {
            tenant_id: session.tenant_id,
            project_id,
            session_id: Some(session.id),
            kind: "refund",
            provider_object_id: Some(payment_id.clone()),
            // The request is recorded without an amount: the
            // ledger's refund amounts come only from Whop's
            // own reports (webhook rows), so the two paths can
            // never double-count one refund.
            amount_minor: None,
            currency: Some(session.currency.clone()),
            dispute_status: None,
            origin: "merchant",
            idempotency_key: Some(idempotency_key.clone()),
            detail: Some(match requested {
                Some(amount) => format!("merchant requested a partial refund of {amount}"),
                None => "merchant requested a full refund".to_string(),
            }),
        })
        .await
        .map_err(|_| db_error())?;
    let client = state
        .whop
        .client_for(&connection.api_key_ref)
        .map_err(provider_error)?;
    let outcome = client
        .refund_payment(&payment_id, requested, &idempotency_key)
        .await
        .map_err(provider_error)?;
    // Whop's cumulative report is the truth for the state:
    // fully refunded means the session is refunded.
    let mut refunded_fully = false;
    if let Some(total) = outcome.refunded_amount_minor
        && total >= session.amount_minor
    {
        refunded_fully = state
            .db
            .update_whop_session_status(session.id, &["paid", "dispute_won"], "refunded")
            .await
            .map_err(|_| db_error())?;
    }
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "whop.refund_requested",
            json!({
                "projectId": project_id,
                "sessionId": session.id,
                "paymentId": payment_id,
                "requestedAmountMinor": requested,
                "providerRefundedTotalMinor": outcome.refunded_amount_minor,
                "refundedFully": refunded_fully,
            }),
        )
        .await
        .map_err(|_| db_error())?;
    let session = state
        .db
        .get_whop_session(session.id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(db_error)?;
    Ok(Json(json!({
        "session": session_json(&session),
        "providerRefundedTotalMinor": outcome.refunded_amount_minor,
    })))
}
