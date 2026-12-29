//! Unified checkout HTTP handlers (feature `fiat`, off by
//! default): ONE invoice, ONE payment link, ONE checkout page
//! where the customer picks crypto or fiat.
//!
//! Shape rules, kept honest by construction:
//! - The checkout link is `/api/checkout/unified/{id}` and the
//!   page's single QR encodes that link ONLY. A QR cannot be
//!   both a rail payload and a crypto address, and no field in
//!   this module claims otherwise: the field is named
//!   `checkoutLink` / `qrPayload` and its value is the link.
//! - The rail payloads exist only behind the customer's choice:
//!   `POST .../choose` with `fiat` returns the UPI payload (and
//!   the fiat QR URL), with `crypto` it returns the deposit
//!   address (and the crypto QR URL). The un-chosen view carries
//!   neither payload.
//! - Either rail closing completes the SAME unified checkout
//!   and fires the SAME `checkout.complete` webhook exactly
//!   once; the second completion is recorded as a duplicate by
//!   the database close path (`crate::db::unified_checkout`).
//! - Reads are single calls: the public view is one handler
//!   doing the three keyed lookups it needs (checkout, fiat
//!   invoice, payment). No polling endpoints are added; the
//!   customer page refreshes exactly like the existing
//!   checkouts do.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::fiat::gate_project;
use super::session::{err, require_auth};
use super::NodeState;
use crate::db::{FiatInvoiceRecord, PaymentRecord, UnifiedCheckoutRecord, UnifiedCloseOutcome};
use crate::fiat::upi;
use crate::rbac::Action;

pub(super) fn mount_unified_checkout_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/projects/{projectId}/checkout/unified",
            axum::routing::post(create_unified_checkout),
        )
        .route(
            "/api/checkout/unified/{id}",
            axum::routing::get(public_unified_checkout),
        )
        .route(
            "/api/checkout/unified/{id}/qr.svg",
            axum::routing::get(public_unified_qr),
        )
        .route(
            "/api/checkout/unified/{id}/choose",
            axum::routing::post(choose_rail),
        )
}

/// The one payment link for a unified checkout. This exact
/// string is what the checkout page's QR encodes — the link,
/// never a rail payload.
#[must_use]
pub(super) fn checkout_link(id: Uuid) -> String {
    format!("/api/checkout/unified/{id}")
}

fn unified_json(record: &UnifiedCheckoutRecord) -> Value {
    json!({
        "id": record.id,
        "projectId": record.project_id,
        "paymentId": record.payment_id,
        "fiatInvoiceId": record.fiat_invoice_id,
        "status": record.status,
        "closedVia": record.closed_via,
        "closedBy": record.closed_by,
        "closedAt": record.closed_at.map(|t| t.to_string()),
        "checkoutLink": checkout_link(record.id),
        "qrPayload": checkout_link(record.id),
        "createdAt": record.created_at.to_string(),
    })
}

fn outcome_json(outcome: &UnifiedCloseOutcome) -> Value {
    match outcome {
        UnifiedCloseOutcome::Closed(record) => json!({
            "outcome": "closed",
            "closedVia": record.closed_via,
            "checkout": unified_json(record),
        }),
        UnifiedCloseOutcome::Duplicate { record, closed_via } => json!({
            "outcome": "duplicate",
            "closedVia": closed_via,
            "checkout": unified_json(record),
        }),
        UnifiedCloseOutcome::NotFound => json!({ "outcome": "not_linked" }),
    }
}

/// Map a close outcome onto the fiat confirmation response so
/// the merchant sees the unified state without a second call.
pub(super) fn close_outcome_json(outcome: &UnifiedCloseOutcome) -> Value {
    outcome_json(outcome)
}

fn db_err(error: sqlx::Error) -> (StatusCode, Json<Value>) {
    if let Some(db) = error.as_database_error() {
        if db.code().as_deref() == Some("23505") {
            return err(
                StatusCode::CONFLICT,
                "a unified checkout already links this payment or fiat invoice".to_string(),
            );
        }
    }
    err(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateUnifiedBody {
    payment_id: Uuid,
    fiat_invoice_id: Uuid,
}

/// Merchant creates the unified checkout over one of his own
/// crypto payments and one fiat invoice (his own project's, or
/// an operator-scope invoice). Casbin project gate, as every
/// merchant write in this API.
pub(super) async fn create_unified_checkout(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<CreateUnifiedBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Create, project_id).await?;
    let payment = state
        .db
        .get_public_checkout(body.payment_id)
        .await
        .map_err(db_err)?
        .filter(|payment| payment.project_id == project_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found in this project"))?;
    let _ = payment;
    let record = state
        .db
        .create_unified_checkout(claims.tenant_id, body.payment_id, body.fiat_invoice_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "payment and fiat invoice do not belong to the same tenant and project",
            )
        })?;
    Ok((StatusCode::CREATED, Json(unified_json(&record))))
}

async fn load_public(
    state: &NodeState,
    id: Uuid,
) -> Result<(UnifiedCheckoutRecord, FiatInvoiceRecord, PaymentRecord), (StatusCode, Json<Value>)> {
    let record = state
        .db
        .get_unified_checkout(id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "checkout not found"))?;
    let invoice = state
        .db
        .get_fiat_invoice(record.fiat_invoice_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "fiat invoice missing"))?;
    let payment = state
        .db
        .get_public_checkout(record.payment_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "payment missing"))?;
    Ok((record, invoice, payment))
}

/// The public checkout page view. It names both rails and the
/// amounts, and carries NO rail payload: no UPI payload and no
/// deposit address appear until the customer chooses a rail.
pub(super) async fn public_unified_checkout(
    State(state): State<Arc<NodeState>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (record, invoice, payment) = load_public(&state, id).await?;
    let mut view = unified_json(&record);
    if let Some(fields) = view.as_object_mut() {
        fields.insert(
            "options".to_string(),
            json!([
                {
                    "rail": "crypto",
                    "tokenSymbol": payment.token_symbol,
                    "chainId": payment.chain_id,
                    "expectedAmount": payment.expected_amount,
                },
                {
                    "rail": "fiat",
                    "currency": invoice.currency,
                    "amountFiatMinor": invoice.amount_fiat_minor,
                },
            ]),
        );
    }
    Ok(Json(json!({ "checkout": view })))
}

/// The checkout page's single QR: it encodes the checkout
/// link only (see the module documentation).
pub(super) async fn public_unified_qr(
    State(state): State<Arc<NodeState>>,
    Path(id): Path<Uuid>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    let (record, _, _) = load_public(&state, id).await?;
    if record.status != "open" {
        return Err(err(StatusCode::CONFLICT, "checkout is closed"));
    }
    let svg = upi::render_upi_qr_svg(&checkout_link(record.id))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(svg))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ChooseRailBody {
    rail: String,
}

/// The customer's rail choice. Only now is a rail payload
/// revealed: the fiat choice returns the UPI payload for this
/// checkout's fiat invoice; the crypto choice returns the
/// deposit address for this checkout's payment. Each response
/// also names the existing rail QR endpoint for that rail.
pub(super) async fn choose_rail(
    State(state): State<Arc<NodeState>>,
    Path(id): Path<Uuid>,
    Json(body): Json<ChooseRailBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (record, invoice, payment) = load_public(&state, id).await?;
    if record.status != "open" {
        return Err(err(StatusCode::CONFLICT, "checkout is closed"));
    }
    match body.rail.as_str() {
        "fiat" => {
            let account = state
                .db
                .get_fiat_rail_account(invoice.tenant_id, invoice.rail_account_id)
                .await
                .map_err(db_err)?
                .ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "rail account missing"))?;
            let payload = upi::build_upi_payload(
                &account.vpa,
                &account.payee_name,
                invoice.amount_fiat_minor,
                &invoice.txn_ref,
            )
            .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
            Ok(Json(json!({
                "rail": "fiat",
                "upiPayload": payload,
                "qrSvgUrl": format!("/api/fiat/checkout/{}/qr.svg", invoice.id),
            })))
        }
        "crypto" => Ok(Json(json!({
            "rail": "crypto",
            "depositAddress": payment.deposit_address,
            "expectedAmount": payment.expected_amount,
            "tokenSymbol": payment.token_symbol,
            "chainId": payment.chain_id,
            "qrSvgUrl": format!("/api/checkout/{}/qr.svg", payment.id),
        }))),
        _ => Err(err(
            StatusCode::BAD_REQUEST,
            "rail must be crypto or fiat".to_string(),
        )),
    }
}
