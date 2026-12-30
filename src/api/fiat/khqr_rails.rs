//! KHQR HTTP handlers (feature `fiat`, off by default):
//! the Cambodia rail from `src/khqr_rail.rs`, wired with
//! the same shapes as the EMVCo handlers in `super::rails`.
//! Confirmation states match every other native rail: a
//! payer reference is a claim (never proof), and only the
//! account owner confirms, from his own bank app.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::session::{err, require_auth};
use super::super::NodeState;
use super::{gate, region_gate, route_state};
use crate::khqr_rail::{
    KhqrAccountKind, KhqrCurrency, KhqrError, KhqrRegistration, KHQR_FEE_REALITY,
};
use crate::rbac::Action;

/// How long a dynamic (single-use, amount filled in) KHQR
/// code stays valid, in milliseconds. This is a product
/// choice for invoice codes, not a scheme rule: the NBC
/// SDK requires an expiry on dynamic codes but sets no
/// length (its examples use one to two minutes for tests).
const DYNAMIC_EXPIRY_MS: i64 = 1_800_000;

/// Mount the KHQR routes (operator scope and merchant
/// scope) onto the fiat router.
pub(super) fn mount_khqr_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/fiat/khqr/info", get(khqr_info))
        .route("/api/fiat/khqr/accounts", post(register_khqr_account))
        .route("/api/fiat/khqr/qr", post(khqr_qr))
        .route(
            "/api/fiat/khqr/payments/{invoice_id}/claim",
            post(khqr_claim),
        )
        .route(
            "/api/fiat/khqr/payments/{invoice_id}/confirm",
            post(khqr_confirm),
        )
        .route(
            "/api/fiat/merchant/khqr/accounts",
            post(register_merchant_khqr_account),
        )
        .route("/api/fiat/merchant/khqr/qr", post(merchant_khqr_qr))
        .route(
            "/api/fiat/merchant/khqr/payments/{invoice_id}/confirm",
            post(merchant_khqr_confirm),
        )
}

/// Current time in milliseconds since the Unix epoch, the
/// KHQR tag 99 clock. The boundary module owns no clock;
/// this handler edge supplies it.
fn now_ms() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    i64::try_from(millis).unwrap_or(i64::MAX)
}

fn khqr_error(error: &KhqrError) -> (StatusCode, Json<Value>) {
    err(StatusCode::BAD_REQUEST, error.to_string())
}

fn khqr_payment_json(invoice_id: &str, record: &crate::fiat::khqr::KhqrPaymentRecord) -> Value {
    json!({
        "invoiceId": invoice_id,
        "rail": "khqr",
        "merchantId": record.merchant_id,
        "accountScope": record.account_scope.as_str(),
        "amountMinor": record.amount_minor,
        "currency": record.currency,
        "fxRateRef": record.fx_rate_ref,
        "state": record.state.as_str(),
        "confirmationSource": record.state.source_label(),
    })
}

fn registration_json(registration: &KhqrRegistration) -> Value {
    json!({
        "rail": "khqr",
        "accountId": registration.account_id(),
        "kind": registration.kind().as_str(),
        "merchantId": registration.merchant_id(),
        "acquiringBank": registration.acquiring_bank(),
        "currency": registration.currency().as_str(),
        "scope": registration.scope().as_str(),
        "verification": registration.verification().as_str(),
        "feeReality": KHQR_FEE_REALITY,
    })
}

/// The KHQR fee reality verbatim, plus the two
/// confirmation-source labels this rail uses.
async fn khqr_info(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    Ok(Json(json!({
        "rails": [{ "rail": "khqr", "feeReality": KHQR_FEE_REALITY }],
        "claimSource": crate::emvco_rails::CONFIRMATION_SOURCE_PAYER_CLAIM,
        "confirmationSource": crate::emvco_rails::CONFIRMATION_SOURCE_OPERATOR,
        "automaticConfirmation": false,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterKhqrBody {
    account_id: String,
    kind: String,
    merchant_id: Option<String>,
    acquiring_bank: Option<String>,
    currency: String,
}

fn parse_registration_body(
    body: &RegisterKhqrBody,
) -> Result<(KhqrAccountKind, KhqrCurrency), (StatusCode, Json<Value>)> {
    let kind = KhqrAccountKind::from_wire(&body.kind).map_err(|e| khqr_error(&e))?;
    let currency = KhqrCurrency::from_wire(&body.currency).map_err(|e| khqr_error(&e))?;
    Ok((kind, currency))
}

/// Register an operator Bakong identity. This records an
/// identity the operator already holds at a Bakong member
/// institution; it issues nothing.
async fn register_khqr_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterKhqrBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let (kind, currency) = parse_registration_body(&body)?;
    let mut guard = route_state(&state)?;
    let registration = guard
        .register_khqr(
            &body.account_id,
            kind,
            body.merchant_id.as_deref(),
            body.acquiring_bank.as_deref(),
            currency,
        )
        .map_err(|e| khqr_error(&e))?;
    Ok((StatusCode::CREATED, Json(registration_json(registration))))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct KhqrQrBody {
    invoice_id: String,
    merchant_name: String,
    merchant_city: String,
    amount_minor: Option<i64>,
    fx_rate_ref: Option<String>,
}

/// Build the payload and QR SVG from one registration.
/// Dynamic codes (an amount is present) always carry the
/// tag 99 creation and expiry timestamps current SDKs
/// require; static codes carry no tag 99, matching the
/// SDK's own static output.
fn build_qr_response(
    registration: &KhqrRegistration,
    body: &KhqrQrBody,
    account_scope: crate::sepa_rail::RailAccountScope,
) -> Result<Value, (StatusCode, Json<Value>)> {
    let amount_text = body
        .amount_minor
        .map(|minor| crate::khqr_rail::format_amount_minor(registration.currency(), minor))
        .transpose()
        .map_err(|e| khqr_error(&e))?;
    let mut payment = registration.payment_for(
        &body.merchant_name,
        &body.merchant_city,
        amount_text,
        Some(body.invoice_id.clone()),
    );
    let mut expires_at_ms = None;
    if body.amount_minor.is_some() {
        let created = now_ms();
        payment.created_ms = Some(created);
        payment.expires_ms = Some(created + DYNAMIC_EXPIRY_MS);
        expires_at_ms = payment.expires_ms;
    }
    let payload = crate::khqr_rail::build_khqr_payload(&payment).map_err(|e| khqr_error(&e))?;
    let svg = crate::sepa_rail::payload_qr_svg(&payload).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            crate::sepa_rail::SepaError::Qr(e.to_string()).to_string(),
        )
    })?;
    Ok(json!({
        "rail": "khqr",
        "payload": payload,
        "qrSvg": svg,
        "feeReality": KHQR_FEE_REALITY,
        "currency": registration.currency().as_str(),
        "accountScope": account_scope.as_str(),
        "state": "awaiting",
        "expiresAtMs": expires_at_ms,
    }))
}

/// Build the KHQR payload and QR SVG for one invoice
/// against the operator's registered Bakong identity.
async fn khqr_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<KhqrQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Khqr)?;
    let mut guard = route_state(&state)?;
    let (registration, currency) = guard
        .khqr_registration()
        .map(|r| (r.clone(), r.currency()))
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "khqr account not registered"))?;
    let response = build_qr_response(
        &registration,
        &body,
        crate::sepa_rail::RailAccountScope::Operator,
    )?;
    guard.start_khqr_payment(
        &body.invoice_id,
        None,
        crate::sepa_rail::RailAccountScope::Operator,
        body.amount_minor,
        currency,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct KhqrClaimBody {
    payer_reference: String,
}

/// Record a payer-submitted reference. The response state
/// is `claimed` with the claim label — never `confirmed`.
async fn khqr_claim(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
    Json(body): Json<KhqrClaimBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    let record = guard
        .khqr_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "khqr payment not found"))?;
    record
        .state
        .submit_payer_reference(&body.payer_reference)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let record = guard
        .khqr_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "khqr payment not found"))?;
    Ok(Json(khqr_payment_json(&invoice_id, record)))
}

/// Confirm a payment as the operator, from the operator's
/// own bank app or statement. Merchant-scope payments are
/// refused here: the merchant confirms those himself.
async fn khqr_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    let record = guard
        .khqr_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "khqr payment not found"))?;
    if record.account_scope.merchant_id().is_some() {
        return Err(err(
            StatusCode::FORBIDDEN,
            "merchant-scope payment: the merchant confirms, not the operator",
        ));
    }
    record
        .state
        .confirm_by_operator()
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let record = guard
        .khqr_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "khqr payment not found"))?;
    Ok(Json(khqr_payment_json(&invoice_id, record)))
}

// ── KHQR merchant scope ─────────────────────────────────────────────
//
// A merchant registers his OWN Bakong identity, keyed by his
// tenant id from the session claims (never a body field). A
// merchant invoice pays the merchant's own account when he
// registered one, otherwise the operator's; for a
// merchant-scope account the MERCHANT confirms.

/// Register the caller's own merchant Bakong identity.
async fn register_merchant_khqr_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterKhqrBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let (kind, currency) = parse_registration_body(&body)?;
    let merchant_id = claims.tenant_id.to_string();
    let scope = crate::sepa_rail::RailAccountScope::Merchant(merchant_id);
    let mut guard = route_state(&state)?;
    let registration = guard
        .register_khqr_scoped(
            &body.account_id,
            kind,
            body.merchant_id.as_deref(),
            body.acquiring_bank.as_deref(),
            currency,
            scope,
        )
        .map_err(|e| khqr_error(&e))?;
    Ok((StatusCode::CREATED, Json(registration_json(registration))))
}

/// Build a merchant invoice payload: the merchant's own
/// Bakong identity if he registered one, otherwise the
/// operator's. The chosen scope is recorded on the payment
/// record.
async fn merchant_khqr_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<KhqrQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Khqr)?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let (registration, account_scope, currency) = {
        let chosen =
            crate::khqr_rail::select_registration(guard.khqr_registrations(), Some(&merchant_id))
                .ok_or_else(|| err(StatusCode::NOT_FOUND, "no khqr account registered"))?;
        (chosen.clone(), chosen.scope().clone(), chosen.currency())
    };
    let response = build_qr_response(&registration, &body, account_scope.clone())?;
    guard.start_khqr_payment(
        &body.invoice_id,
        Some(merchant_id),
        account_scope,
        body.amount_minor,
        currency,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

/// Confirm a merchant-scope payment as the merchant
/// himself. The payment's account must be merchant-scope
/// and must belong to the caller's tenant.
async fn merchant_khqr_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let record = guard
        .khqr_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "khqr payment not found"))?;
    if record.account_scope.merchant_id() != Some(merchant_id.as_str()) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "not the merchant's own rail payment",
        ));
    }
    record
        .state
        .confirm_by_account_owner(Some(merchant_id))
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let record = guard
        .khqr_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "khqr payment not found"))?;
    Ok(Json(khqr_payment_json(&invoice_id, record)))
}
