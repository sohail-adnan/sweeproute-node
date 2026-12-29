//! MVP2 fiat HTTP handlers (feature `fiat`, off by
//! default).
//!
//! Wiring for the merged fiat boundary in `crate::fiat`
//! (PR 217). Rules kept from the boundary:
//! - The sandbox routes are operator-level only:
//!   Casbin-gated (`crate::rbac`, resource `fiat`) in the
//!   tenant domain, so only root / `operator_admin`
//!   policies pass. The cloud control plane never touches
//!   fiat; these routes exist only on the operator node.
//! - The native rail routes exist in two scopes that never
//!   mix: the operator's own accounts and invoices (tenant
//!   domain, `/api/fiat/...`) and each merchant's own
//!   accounts and invoices (project domain,
//!   `/api/projects/{projectId}/fiat/...`, Casbin
//!   `authorize_project` with a project membership). A
//!   merchant's checkout shows the merchant's own VPA and
//!   the money lands in the merchant's own bank account.
//! - The sandbox ledger is honest: a collection starts as
//!   `pending`, the only terminal sandbox outcome is a
//!   recorded `simulated_failure`, and an unknown id is a
//!   404. There is no completed state in `SandboxStatus`
//!   and this file adds none: a sandbox status is never a
//!   real settlement.
//! - The webhook route is called by the provider, not by
//!   a session: it is gated by `verify_fiat_webhook`
//!   (HMAC-SHA256, fail-closed on placeholder secrets)
//!   over the raw body, returns 503 while no webhook
//!   secret is configured, and 401 on a bad signature. A
//!   verified `collection.failed` event records a
//!   simulated failure; any other event type is refused.
//!
//! Native UPI rail (migration 0019): the operator registers
//! his own bank account's UPI VPA, and each merchant
//! registers his own VPA inside his project. The account
//! owner attests it is his (the attestation is recorded as
//! such; automated bank proof is a later packet), and
//! creates fiat invoices whose public checkout carries the
//! standard `upi://pay` payload and its QR code for the
//! account owner's VPA. Confirmation states are labelled
//! honestly in every response: a payer-submitted UTR is a
//! claim recorded for matching, never a verification; the
//! only confirmed state is the account owner's own manual
//! confirmation from his bank app, recorded with actor and
//! time in the audit log. Only the owner can confirm: he is
//! the one who can see the payment in his bank account.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::session::{err, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::fiat::{FiatError, Money, SandboxTransaction};
use crate::rbac::{authorize_project, authorize_tenant, Action, Resource};

pub(super) fn mount_fiat_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    let router = router
        .route(
            "/api/fiat/sandbox/quote",
            axum::routing::post(sandbox_quote),
        )
        .route(
            "/api/fiat/sandbox/collections",
            axum::routing::post(create_collection),
        )
        .route(
            "/api/fiat/sandbox/collections/{id}",
            axum::routing::get(get_collection),
        )
        .route(
            "/api/fiat/sandbox/collections/{id}/simulate-failure",
            axum::routing::post(simulate_failure),
        )
        .route("/api/fiat/webhook", axum::routing::post(receive_webhook));
    let router = super::fiat_sepa_emvco::mount_sepa_emvco_routes(router);
    super::fiat_rails::mount_rail_routes(router)
}

pub(super) async fn gate(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
) -> Result<(), (StatusCode, Json<Value>)> {
    if authorize_tenant(&state.db, claims, Resource::Fiat, action).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

/// Merchant-scope gate: Casbin in the project domain, which
/// requires a project membership for project-scoped roles.
/// Tenant-scoped operator roles are refused here even though
/// their tenant policy would pass `authorize_project`: the
/// merchant routes act on the merchant's own bank money, so
/// only the merchant himself writes there. The operator's
/// oversight is read-only, through his tenant-scope list and
/// get views.
pub(super) async fn gate_project(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
    project_id: Uuid,
) -> Result<(), (StatusCode, Json<Value>)> {
    let project_scoped = claims
        .role
        .parse::<crate::rbac::Role>()
        .map(|role| role.is_project_scoped())
        .unwrap_or(false);
    if !project_scoped {
        return Err(err(
            StatusCode::FORBIDDEN,
            "merchant scope only: the operator manages merchant rails through his own tenant views"
                .to_string(),
        ));
    }
    if authorize_project(&state.db, claims, Resource::Fiat, action, project_id).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

pub(super) fn route_state(
    state: &NodeState,
) -> Result<std::sync::MutexGuard<'_, crate::fiat::FiatRouteState>, (StatusCode, Json<Value>)> {
    state.fiat.lock().map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "fiat route state unavailable",
        )
    })
}

fn fiat_error(error: &FiatError) -> (StatusCode, Json<Value>) {
    let status = match error {
        FiatError::InvalidAmount(_) | FiatError::Overflow => StatusCode::BAD_REQUEST,
        FiatError::FeeExceedsAmount => StatusCode::UNPROCESSABLE_ENTITY,
        FiatError::NotFound(_) => StatusCode::NOT_FOUND,
    };
    err(status, error.to_string())
}

fn transaction_json(transaction: &SandboxTransaction) -> Value {
    json!({
        "id": transaction.id,
        "amountMinor": transaction.amount.amount_minor,
        "currency": transaction.amount.currency,
        "status": transaction.status.as_str(),
        "sandbox": true,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct MoneyBody {
    amount_minor: i64,
    currency: String,
}

pub(super) async fn sandbox_quote(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<MoneyBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let amount = Money {
        amount_minor: body.amount_minor,
        currency: body.currency,
    };
    let quote = route_state(&state)?
        .ledger()
        .quote(&amount)
        .map_err(|e| fiat_error(&e))?;
    Ok(Json(json!({
        "amountMinor": quote.amount.amount_minor,
        "currency": quote.amount.currency,
        "feeMinor": quote.fee.amount_minor,
        "sandbox": quote.sandbox,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateCollectionBody {
    id: String,
    amount_minor: i64,
    currency: String,
}

/// Record a sandbox collection as `pending`, priced with
/// the sandbox ledger's own quote so the fee can never
/// exceed the amount.
pub(super) async fn create_collection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreateCollectionBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let amount = Money {
        amount_minor: body.amount_minor,
        currency: body.currency,
    };
    let mut guard = route_state(&state)?;
    let quote = guard.ledger().quote(&amount).map_err(|e| fiat_error(&e))?;
    let transaction = guard
        .ledger()
        .initiate_collection(&body.id, &amount, &quote.fee)
        .map_err(|e| fiat_error(&e))?;
    Ok((StatusCode::CREATED, Json(transaction_json(&transaction))))
}

pub(super) async fn get_collection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let transaction = route_state(&state)?
        .ledger()
        .status(&id)
        .map_err(|e| fiat_error(&e))?;
    Ok(Json(transaction_json(&transaction)))
}

/// Record the only terminal sandbox outcome. This is a
/// simulation control for the operator, not a settlement.
pub(super) async fn simulate_failure(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    guard
        .ledger()
        .record_simulated_failure(&id)
        .map_err(|e| fiat_error(&e))?;
    let transaction = guard.ledger().status(&id).map_err(|e| fiat_error(&e))?;
    Ok(Json(transaction_json(&transaction)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WebhookBody {
    id: String,
    event_type: String,
}

/// Provider webhook. The `x-fiat-signature` header must be
/// `sha256=<hex HMAC-SHA256 of the raw body>` under the
/// operator's configured secret; verification runs on the
/// raw bytes before any JSON parsing or state change.
pub(super) async fn receive_webhook(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let signature = headers
        .get("x-fiat-signature")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let mut guard = route_state(&state)?;
    if !guard.webhook_configured() {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "fiat webhook secret is not configured",
        ));
    }
    if !guard.check_webhook_signature(&body, &signature) {
        return Err(err(StatusCode::UNAUTHORIZED, "invalid webhook signature"));
    }
    let parsed: WebhookBody = serde_json::from_slice(&body)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid webhook payload"))?;
    if parsed.event_type != "collection.failed" {
        return Err(err(StatusCode::BAD_REQUEST, "unknown fiat event type"));
    }
    guard
        .ledger()
        .record_simulated_failure(&parsed.id)
        .map_err(|e| fiat_error(&e))?;
    let transaction = guard
        .ledger()
        .status(&parsed.id)
        .map_err(|e| fiat_error(&e))?;
    Ok(Json(transaction_json(&transaction)))
}
