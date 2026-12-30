//! Whop fiat-gateway routes (feature `fiat-whop`, CONTRACTS
//! C39). Design:
//! `~/workspace/sweeproute-whop-adapter-20261230/DESIGN.md`.
//!
//! A merchant connects his OWN Whop account to his project
//! (Casbin project scope, resource `whop`); his customers pay
//! by card through Whop inside the unified checkout; a
//! verified `payment.succeeded` webhook confirms the fiat
//! invoice through the same confirm path as every other rail.
//! The operator's only route is a tenant-wide read-only list.
//!
//! Rules that hold on every route here:
//! - The category pre-check runs before any provider call: a
//!   merchant in a category on Whop's published prohibited
//!   list is refused with the reason, and no connection row
//!   is created. Never onboard a merchant into a ban.
//! - Credentials arrive only as `secret://` references and
//!   are resolved through the secret manager at call time.
//! - A webhook is verified BEFORE it is parsed or recorded;
//!   an unverified delivery changes nothing and stores
//!   nothing.
//! - Whop's fees are Whop's, shown separately from
//!   SweepRoute's fee; Whop settles to the merchant's bank.
//!   Nothing here markets a stablecoin settlement.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::session::{err, require_auth};
use crate::api::NodeState;
use crate::auth::SessionClaims;
use crate::db::{connection_json, ledger_json, session_json, WhopLedgerInsert, WhopSessionRecord};
use crate::rbac::{authorize_project_merchant_only, authorize_tenant, Action, Resource};
use crate::secrets::resolve_config_secret;
use crate::whop_gateway::verify::verify_whop_webhook;
use crate::whop_gateway::{
    category_verdict, minor_to_major, CategoryVerdict, CreateCheckoutRequest, WhopError,
    WhopProvider, DISCLOSURE, DISCLOSURE_VERSION, FEE_NOTE, PUBLISHED_FEES,
};

#[cfg(test)]
#[path = "whop_tests/tests.rs"]
mod tests;

// Explicit path, like the tests module above: this file is
// itself loaded through a `#[path]` attribute from
// `api/state.rs`, and a bare `mod apply;` mis-resolves for
// rustfmt in that arrangement.
#[path = "whop_gateway/apply.rs"]
mod apply;

#[path = "whop_gateway/payout.rs"]
mod payout;

type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

pub(super) fn mount_whop_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/projects/{projectId}/whop/connect",
            axum::routing::post(connect),
        )
        .route(
            "/api/projects/{projectId}/whop/connection",
            axum::routing::get(get_connection),
        )
        .route(
            "/api/projects/{projectId}/whop/disconnect",
            axum::routing::post(disconnect),
        )
        .route(
            "/api/projects/{projectId}/whop/sessions",
            axum::routing::get(list_sessions),
        )
        .route(
            "/api/projects/{projectId}/whop/ledger",
            axum::routing::get(list_ledger),
        )
        .route(
            "/api/projects/{projectId}/whop/payout-receipts",
            axum::routing::get(payout::list_payout_receipts),
        )
        .route(
            "/api/whop/connections/{connectionId}/payout-receipts",
            axum::routing::get(payout::operator_connection_payout_receipts),
        )
        .route(
            "/api/projects/{projectId}/whop/sessions/{sessionId}/refund",
            axum::routing::post(refund_session),
        )
        .route(
            "/api/checkout/unified/{id}/whop-session",
            axum::routing::post(create_session),
        )
        .route(
            "/api/whop/webhook/{connectionId}",
            axum::routing::post(webhook),
        )
        .route(
            "/api/whop/connections",
            axum::routing::get(operator_connections),
        )
}

fn provider_error(error: WhopError) -> (StatusCode, Json<Value>) {
    match error {
        WhopError::Config(message) => err(StatusCode::SERVICE_UNAVAILABLE, message),
        WhopError::SecretUnavailable => err(
            StatusCode::SERVICE_UNAVAILABLE,
            "the Whop credential reference did not resolve in the secret manager",
        ),
        WhopError::Transport(message) => err(StatusCode::BAD_GATEWAY, message),
        WhopError::BadPayload(_) => err(
            StatusCode::BAD_GATEWAY,
            "Whop answered with an unreadable response",
        ),
        WhopError::InvalidRequest(message) | WhopError::CategoryRefused(message) => {
            err(StatusCode::UNPROCESSABLE_ENTITY, message)
        }
        WhopError::TermsNotAcknowledged => err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the current Whop terms disclosure must be acknowledged first",
        ),
        WhopError::InvalidTransition(message) => err(StatusCode::CONFLICT, message),
    }
}

pub(super) fn db_error() -> (StatusCode, Json<Value>) {
    err(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

async fn project_gate(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
    project_id: Uuid,
) -> Result<(), (StatusCode, Json<Value>)> {
    if authorize_project_merchant_only(&state.db, claims, Resource::Whop, action, project_id).await
    {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

fn published_fees_json() -> Value {
    json!({
        "cardDomestic": PUBLISHED_FEES.card_domestic,
        "cardInternationalExtra": PUBLISHED_FEES.card_international_extra,
        "currencyConversionExtra": PUBLISHED_FEES.currency_conversion_extra,
        "disputeFee": PUBLISHED_FEES.dispute_fee,
        "settlement": PUBLISHED_FEES.settlement,
        "note": "Whop's published fee schedule (2026-12-30). Whop's fees are charged by Whop and are separate from SweepRoute's fee.",
    })
}

fn session_response(session: &WhopSessionRecord) -> Value {
    json!({
        "session": session_json(session),
        "purchaseUrl": session.purchase_url,
        "providerFees": published_fees_json(),
        "feeNote": FEE_NOTE,
    })
}

#[derive(Deserialize)]
struct ConnectBody {
    #[serde(rename = "accountId")]
    account_id: String,
    #[serde(rename = "apiKeyRef")]
    api_key_ref: String,
    #[serde(rename = "webhookSecretRef")]
    webhook_secret_ref: String,
    category: String,
    #[serde(rename = "termsAcknowledged", default)]
    terms_acknowledged: bool,
}

/// Connect a project to the merchant's own Whop account. The
/// category pre-check runs first; the terms acknowledgement
/// and the `secret://` shape are checked before any provider
/// call; the account binding is proven with Whop's documented
/// account-scoped read before the row is stored.
async fn connect(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<ConnectBody>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    project_gate(&state, &claims, Action::Update, project_id).await?;
    if let Some(reason) = &state.whop.unconfigured_reason {
        return Err(err(StatusCode::SERVICE_UNAVAILABLE, reason.clone()));
    }
    // 1. The category pre-check. A refused category creates no
    // row and makes no provider call.
    let category_note = match category_verdict(&body.category).map_err(provider_error)? {
        CategoryVerdict::Refused(reason) => {
            return Err(err(StatusCode::UNPROCESSABLE_ENTITY, reason));
        }
        CategoryVerdict::Accepted => None,
        CategoryVerdict::AcceptedWithWarning(warning) => Some(warning.to_string()),
    };
    // 2. The current disclosure must be acknowledged.
    if !body.terms_acknowledged {
        return Err(provider_error(WhopError::TermsNotAcknowledged));
    }
    // 3. Credentials are references, never values.
    for reference in [&body.api_key_ref, &body.webhook_secret_ref] {
        if !reference.starts_with("secret://") {
            return Err(err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Whop credentials must be secret:// references into the node secret manager",
            ));
        }
    }
    if !body.account_id.starts_with("biz_") {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "accountId must be the merchant's Whop account id (biz_…)",
        ));
    }
    // 4. Prove the key belongs to the named account.
    let client = state
        .whop
        .client_for(&body.api_key_ref)
        .map_err(provider_error)?;
    client.verify_account(&body.account_id).await.map_err(|_| {
        err(
            StatusCode::BAD_GATEWAY,
            "Whop did not accept this API key for this account",
        )
    })?;
    // 5. Store the connection (references only) and audit it.
    let record = state
        .db
        .upsert_whop_connection(
            claims.tenant_id,
            project_id,
            &body.account_id,
            &body.api_key_ref,
            &body.webhook_secret_ref,
            &body.category,
            category_note.as_deref(),
            DISCLOSURE_VERSION,
        )
        .await
        .map_err(|_| db_error())?;
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "whop.connected",
            json!({
                "projectId": project_id,
                "accountId": body.account_id,
                "category": body.category,
                "termsVersion": DISCLOSURE_VERSION,
            }),
        )
        .await
        .map_err(|_| db_error())?;
    Ok(Json(json!({
        "connection": connection_json(&record),
        "disclosure": DISCLOSURE,
        "disclosureVersion": DISCLOSURE_VERSION,
        "publishedFees": published_fees_json(),
        "payoutTarget": payout::payout_target_json(&state, project_id)?,
    })))
}

async fn get_connection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    project_gate(&state, &claims, Action::Read, project_id).await?;
    // The connect page's view model: with no connection yet,
    // the answer is a null connection WITH the current
    // disclosure and fee schedule, so the page can show the
    // terms before the merchant connects.
    let record = state
        .db
        .get_whop_connection_for_project(project_id)
        .await
        .map_err(|_| db_error())?;
    Ok(Json(json!({
        "connection": record.as_ref().map(connection_json),
        "disclosure": DISCLOSURE,
        "disclosureVersion": DISCLOSURE_VERSION,
        "publishedFees": published_fees_json(),
        "payoutTarget": payout::payout_target_json(&state, project_id)?,
    })))
}

async fn disconnect(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    project_gate(&state, &claims, Action::Update, project_id).await?;
    let disconnected = state
        .db
        .disconnect_whop_connection(claims.tenant_id, project_id)
        .await
        .map_err(|_| db_error())?;
    if disconnected {
        state
            .db
            .write_audit(
                claims.tenant_id,
                Some(claims.user_id),
                "whop.disconnected",
                json!({ "projectId": project_id }),
            )
            .await
            .map_err(|_| db_error())?;
    }
    Ok(Json(json!({ "disconnected": disconnected })))
}

async fn list_sessions(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    project_gate(&state, &claims, Action::Read, project_id).await?;
    let sessions = state
        .db
        .list_whop_sessions_for_project(project_id, 100)
        .await
        .map_err(|_| db_error())?;
    Ok(Json(json!({
        "sessions": sessions.iter().map(session_json).collect::<Vec<_>>(),
    })))
}

async fn list_ledger(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    project_gate(&state, &claims, Action::Read, project_id).await?;
    let events = state
        .db
        .list_whop_ledger_for_project(project_id, 100)
        .await
        .map_err(|_| db_error())?;
    Ok(Json(json!({
        "events": events.iter().map(ledger_json).collect::<Vec<_>>(),
    })))
}

/// The operator's read-only oversight: every Whop connection
/// in the caller's tenant. Tenant scope only — an operator
/// cannot connect, disconnect or refund for a merchant.
async fn operator_connections(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> ApiResult {
    let claims = require_auth(&state, &headers).await?;
    if !authorize_tenant(&state.db, &claims, Resource::Whop, Action::Read).await {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let connections = state
        .db
        .list_whop_connections_for_tenant(claims.tenant_id, 100)
        .await
        .map_err(|_| db_error())?;
    Ok(Json(json!({
        "connections": connections.iter().map(connection_json).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize, Default)]
struct CreateSessionBody {
    #[serde(rename = "redirectUrl", default)]
    redirect_url: Option<String>,
}

/// Create (or return) the Whop session for one unified
/// checkout. Public by design: the checkout id is the
/// capability, as on the other checkout rails. The price is
/// taken from the checkout's fiat invoice — never from the
/// request — and converted to major units exactly.
async fn create_session(
    State(state): State<Arc<NodeState>>,
    Path(checkout_id): Path<Uuid>,
    body: Option<Json<CreateSessionBody>>,
) -> ApiResult {
    if let Some(reason) = &state.whop.unconfigured_reason {
        return Err(err(StatusCode::SERVICE_UNAVAILABLE, reason.clone()));
    }
    let redirect_url = body.and_then(|Json(parsed)| parsed.redirect_url);
    let checkout = state
        .db
        .get_unified_checkout(checkout_id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "checkout not found"))?;
    if let Some(live) = state
        .db
        .get_live_whop_session_for_checkout(checkout_id)
        .await
        .map_err(|_| db_error())?
    {
        return Ok(Json(session_response(&live)));
    }
    if checkout.status == "closed" {
        return Err(err(StatusCode::CONFLICT, "checkout is already closed"));
    }
    let invoice = state
        .db
        .get_fiat_invoice(checkout.fiat_invoice_id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "fiat invoice not found"))?;
    let Some(project_id) = invoice.project_id else {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "this checkout's invoice is not a merchant invoice",
        ));
    };
    if !matches!(invoice.status.as_str(), "awaiting_payment" | "utr_reported") {
        return Err(err(StatusCode::CONFLICT, "fiat invoice is not payable"));
    }
    let connection = state
        .db
        .get_whop_connection_for_project(project_id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(|| {
            err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "this merchant has not connected a Whop account",
            )
        })?;
    if connection.status != "active" {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the merchant's Whop connection is disconnected",
        ));
    }
    if connection.terms_version != DISCLOSURE_VERSION {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the merchant must re-acknowledge the current Whop terms disclosure",
        ));
    }
    let amount = minor_to_major(invoice.amount_fiat_minor).ok_or_else(|| {
        err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the invoice amount cannot be priced exactly",
        )
    })?;
    let Some(session) = state
        .db
        .create_whop_session(
            invoice.tenant_id,
            project_id,
            connection.id,
            checkout_id,
            invoice.id,
            invoice.amount_fiat_minor,
            &invoice.currency,
        )
        .await
        .map_err(|_| db_error())?
    else {
        // Lost the create race: the live session is the answer.
        let live = state
            .db
            .get_live_whop_session_for_checkout(checkout_id)
            .await
            .map_err(|_| db_error())?
            .ok_or_else(|| err(StatusCode::CONFLICT, "a Whop session already exists"))?;
        return Ok(Json(session_response(&live)));
    };
    let client = state
        .whop
        .client_for(&connection.api_key_ref)
        .map_err(provider_error)?;
    let created = client
        .create_checkout(&CreateCheckoutRequest {
            account_id: connection.account_id.clone(),
            session_id: session.id.to_string(),
            checkout_id: checkout_id.to_string(),
            invoice_id: invoice.id.to_string(),
            amount,
            currency: invoice.currency.to_lowercase(),
            redirect_url,
        })
        .await;
    let created = match created {
        Ok(created) => created,
        Err(error) => {
            // The session row stays as the failed attempt's
            // record; no purchase URL was ever handed out.
            let _ = state
                .db
                .update_whop_session_status(session.id, &["created"], "failed")
                .await;
            return Err(provider_error(error));
        }
    };
    state
        .db
        .set_whop_session_checkout(session.id, &created.configuration_id, &created.purchase_url)
        .await
        .map_err(|_| db_error())?;
    let session = state
        .db
        .get_whop_session(session.id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(db_error)?;
    Ok(Json(session_response(&session)))
}

#[derive(Deserialize, Default)]
struct RefundBody {
    #[serde(rename = "amountMinor", default)]
    amount_minor: Option<i64>,
}

/// Refund one session's payment, fully or partially. The
/// merchant acts inside his own project scope; the click is
/// recorded in the ledger BEFORE the provider call, with one
/// idempotency key the provider call carries, so a retried
/// click cannot refund twice. The session's refunded state is
/// set from Whop's own cumulative report, never from our sum.
async fn refund_session(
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

/// The Whop webhook endpoint, one per connection. Order is
/// the security property: verify the signature over the raw
/// body FIRST (an unverified delivery is a 401 and leaves no
/// trace), then claim the delivery id, then check the event
/// belongs to this connection and one of our sessions, then
/// apply it. Only a verified `payment.succeeded` confirms an
/// invoice — through the same confirm path as every rail.
async fn webhook(
    State(state): State<Arc<NodeState>>,
    Path(connection_id): Path<Uuid>,
    headers: HeaderMap,
    body: String,
) -> ApiResult {
    let connection = state
        .db
        .get_whop_connection(connection_id)
        .await
        .map_err(|_| db_error())?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "connection not found"))?;
    let secret = {
        use secrecy::ExposeSecret;
        resolve_config_secret(state.secrets.as_ref(), &connection.webhook_secret_ref)
            .map(|resolved| resolved.expose_secret().to_string())
            .map_err(|_| {
                err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "the webhook secret reference did not resolve",
                )
            })?
    };
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let (Some(webhook_id), Some(timestamp), Some(signature)) = (
        header("webhook-id"),
        header("webhook-timestamp"),
        header("webhook-signature"),
    ) else {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "missing webhook signature headers",
        ));
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    if !verify_whop_webhook(
        &secret,
        webhook_id,
        timestamp,
        signature,
        body.as_bytes(),
        now,
    ) {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "webhook signature verification failed",
        ));
    }
    // Verified. Only now is the body parsed or recorded.
    let envelope: Value = serde_json::from_str(&body)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "webhook body did not parse"))?;
    let event_type = envelope
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let body_sha256 = format!("{:x}", Sha256::digest(body.as_bytes()));
    let claim = |outcome: &'static str| {
        apply::claim_event(
            &state,
            connection_id,
            webhook_id,
            &event_type,
            &body_sha256,
            outcome,
        )
    };
    // Belonging, part 1: the envelope must name this
    // connection's account (older pins say company_id).
    let envelope_account = envelope
        .get("account_id")
        .or_else(|| envelope.get("company_id"))
        .and_then(Value::as_str);
    if envelope_account != Some(connection.account_id.as_str()) {
        claim("ignored_not_ours").await?;
        return Ok(Json(json!({ "received": true, "applied": false })));
    }
    // Belonging, part 2: the payment's metadata must name one
    // of our sessions on THIS connection. A webhook receives
    // every event on the merchant's account, including sales
    // that never went through SweepRoute.
    let data = envelope.get("data").cloned().unwrap_or(Value::Null);
    let session_id = data
        .get("metadata")
        .and_then(|metadata| metadata.get("sweeproute_session_id"))
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let Some(session_id) = session_id else {
        claim("unmatched").await?;
        return Ok(Json(json!({ "received": true, "applied": false })));
    };
    let Some(session) = state
        .db
        .get_whop_session(session_id)
        .await
        .map_err(|_| db_error())?
    else {
        claim("unmatched").await?;
        return Ok(Json(json!({ "received": true, "applied": false })));
    };
    if session.connection_id != connection_id {
        claim("unmatched").await?;
        return Ok(Json(json!({ "received": true, "applied": false })));
    }
    // Claim the delivery before applying: a redelivery of the
    // same webhook-id is acknowledged without re-applying.
    if !claim("applied").await? {
        return Ok(Json(json!({ "received": true, "duplicate": true })));
    }
    let applied = apply::apply_event(&state, &session, &event_type, &data).await;
    if let Err(failure) = applied {
        // Release the claim so Whop's retry can re-apply; every
        // apply step is conditional, so a retry is safe.
        let _ = state
            .db
            .delete_whop_webhook_event(connection_id, webhook_id)
            .await;
        return Err(failure);
    }
    Ok(Json(json!({ "received": true, "applied": true })))
}
