//! Europe pack HTTP handlers (feature `fiat`, off by
//! default): the four transfer-QR rails from
//! `src/europe_rails.rs`, wired with the same shapes as the
//! KHQR handlers in `super::khqr_rails`. Confirmation states
//! match every other native rail: a payer reference is a
//! claim (never proof), and only the account owner confirms,
//! from his own bank app.

use std::sync::Arc;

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
use crate::europe_rails::{
    fee_reality, EuropeRailKind, EuropeRegistration, PayBySquareRegistration, SpaydRegistration,
    UpnRegistration, ZbpRegistration,
};
use crate::rbac::Action;
use crate::sepa_rail::RailAccountScope;

/// Mount the Europe routes (operator scope and merchant
/// scope) onto the fiat router.
pub(super) fn mount_europe_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/fiat/europe/info", get(europe_info))
        .route(
            "/api/fiat/europe/{rail}/accounts",
            post(register_europe_account),
        )
        .route("/api/fiat/europe/{rail}/qr", post(europe_qr))
        .route(
            "/api/fiat/europe/{rail}/payments/{invoice_id}/claim",
            post(europe_claim),
        )
        .route(
            "/api/fiat/europe/{rail}/payments/{invoice_id}/confirm",
            post(europe_confirm),
        )
        .route(
            "/api/fiat/merchant/europe/{rail}/accounts",
            post(register_merchant_europe_account),
        )
        .route(
            "/api/fiat/merchant/europe/{rail}/qr",
            post(merchant_europe_qr),
        )
        .route(
            "/api/fiat/merchant/europe/{rail}/payments/{invoice_id}/confirm",
            post(merchant_europe_confirm),
        )
}

fn bad(message: String) -> (StatusCode, Json<Value>) {
    err(StatusCode::BAD_REQUEST, message)
}

fn parse_rail(rail: &str) -> Result<EuropeRailKind, (StatusCode, Json<Value>)> {
    EuropeRailKind::from_wire_name(rail).map_err(bad)
}

fn registration_json(registration: &EuropeRegistration) -> Value {
    json!({
        "rail": registration.kind().wire_name(),
        "account": registration.account_label(),
        "currency": registration.currency(),
        "scope": registration.scope().as_str(),
        "verification": registration.verification().as_str(),
        "feeReality": fee_reality(registration.kind()),
    })
}

fn payment_json(invoice_id: &str, record: &crate::fiat::europe::EuropePaymentRecord) -> Value {
    json!({
        "invoiceId": invoice_id,
        "rail": record.kind.wire_name(),
        "merchantId": record.merchant_id,
        "accountScope": record.account_scope.as_str(),
        "payload": record.payload,
        "reference": record.reference,
        "amountMinor": record.amount_minor,
        "currency": record.currency,
        "fxRateRef": record.fx_rate_ref,
        "state": record.state.as_str(),
        "confirmationSource": record.state.source_label(),
    })
}

/// The four Europe fee labels verbatim, plus the two
/// confirmation-source labels these rails use.
async fn europe_info(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let rails: Vec<Value> = [
        EuropeRailKind::Spayd,
        EuropeRailKind::PayBySquare,
        EuropeRailKind::Upn,
        EuropeRailKind::Zbp,
    ]
    .iter()
    .map(|kind| json!({ "rail": kind.wire_name(), "feeReality": fee_reality(*kind) }))
    .collect();
    Ok(Json(json!({
        "rails": rails,
        "claimSource": crate::emvco_rails::CONFIRMATION_SOURCE_PAYER_CLAIM,
        "confirmationSource": crate::emvco_rails::CONFIRMATION_SOURCE_OPERATOR,
        "automaticConfirmation": false,
        "parked": [{
            "rail": "mnb-qvik",
            "country": "Hungary",
            "reason": "the documented 2019 MNB QR format was retired (bank apps stopped reading it on 1 September 2024) and today's qvik-QR has no public generation spec, so there is nothing lawful and working to build",
        }],
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterEuropeBody {
    iban: Option<String>,
    bic: Option<String>,
    recipient_name: Option<String>,
    beneficiary_name: Option<String>,
    currency: Option<String>,
    recipient_id: Option<String>,
    account_nrb: Option<String>,
    recipient_street: Option<String>,
    recipient_city: Option<String>,
    purpose_code: Option<String>,
}

fn build_registration(
    kind: EuropeRailKind,
    body: &RegisterEuropeBody,
    scope: RailAccountScope,
) -> Result<EuropeRegistration, (StatusCode, Json<Value>)> {
    let registration = match kind {
        EuropeRailKind::Spayd => EuropeRegistration::Spayd(
            SpaydRegistration::register_scoped(
                body.iban.as_deref().unwrap_or_default(),
                body.bic.as_deref(),
                body.recipient_name.as_deref(),
                body.currency.as_deref().unwrap_or("CZK"),
                scope,
            )
            .map_err(bad)?,
        ),
        EuropeRailKind::PayBySquare => EuropeRegistration::PayBySquare(
            PayBySquareRegistration::register_scoped(
                body.iban.as_deref().unwrap_or_default(),
                body.bic.as_deref(),
                body.beneficiary_name.as_deref().unwrap_or_default(),
                body.currency.as_deref().unwrap_or("EUR"),
                scope,
            )
            .map_err(bad)?,
        ),
        EuropeRailKind::Upn => EuropeRegistration::Upn(
            UpnRegistration::register_scoped(
                body.iban.as_deref().unwrap_or_default(),
                body.recipient_name.as_deref().unwrap_or_default(),
                body.recipient_street.as_deref(),
                body.recipient_city.as_deref(),
                body.purpose_code.as_deref().unwrap_or("OTHR"),
                scope,
            )
            .map_err(bad)?,
        ),
        EuropeRailKind::Zbp => EuropeRegistration::Zbp(
            ZbpRegistration::register_scoped(
                body.recipient_id.as_deref(),
                body.account_nrb.as_deref().unwrap_or_default(),
                body.recipient_name.as_deref().unwrap_or_default(),
                scope,
            )
            .map_err(bad)?,
        ),
    };
    Ok(registration)
}

/// Register an operator Europe account. This records an
/// identity the operator already holds at his bank; it
/// issues nothing.
async fn register_europe_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(rail): Path<String>,
    Json(body): Json<RegisterEuropeBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let kind = parse_rail(&rail)?;
    let registration = build_registration(kind, &body, RailAccountScope::Operator)?;
    let mut guard = route_state(&state)?;
    let stored = guard.add_europe_registration(registration);
    Ok((StatusCode::CREATED, Json(registration_json(stored))))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EuropeQrBody {
    invoice_id: String,
    amount_text: Option<String>,
    reference: String,
    fx_rate_ref: Option<String>,
}

fn build_qr_response(
    registration: &EuropeRegistration,
    body: &EuropeQrBody,
    account_scope: RailAccountScope,
) -> Result<(Value, String, Option<i64>), (StatusCode, Json<Value>)> {
    let payload = registration
        .payload_for(body.amount_text.as_deref(), &body.reference)
        .map_err(bad)?;
    let svg = crate::sepa_rail::payload_qr_svg(&payload).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            crate::sepa_rail::SepaError::Qr(e.to_string()).to_string(),
        )
    })?;
    let amount_minor = body
        .amount_text
        .as_deref()
        .map(crate::europe_rails::amount_text_to_minor)
        .transpose()
        .map_err(bad)?
        .map(|minor| i64::try_from(minor).unwrap_or(i64::MAX));
    let response = json!({
        "rail": registration.kind().wire_name(),
        "payload": payload,
        "qrSvg": svg,
        "feeReality": fee_reality(registration.kind()),
        "currency": registration.currency(),
        "accountScope": account_scope.as_str(),
        "state": "awaiting",
    });
    Ok((response, payload, amount_minor))
}

/// Build the payload and QR SVG for one invoice against the
/// operator's registered account on this rail.
async fn europe_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(rail): Path<String>,
    Json(body): Json<EuropeQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Europe)?;
    let kind = parse_rail(&rail)?;
    let mut guard = route_state(&state)?;
    let registration = guard
        .europe_registration(kind)
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                format!("{} account not registered", kind.wire_name()),
            )
        })?
        .clone();
    let (response, payload, amount_minor) =
        build_qr_response(&registration, &body, RailAccountScope::Operator)?;
    guard.start_europe_payment(
        &body.invoice_id,
        kind,
        None,
        RailAccountScope::Operator,
        payload,
        body.reference.clone(),
        amount_minor,
        registration.currency().to_string(),
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EuropeClaimBody {
    payer_reference: String,
}

/// Record a payer-submitted reference. The response state
/// is `claimed` with the claim label — never `confirmed`.
async fn europe_claim(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((rail, invoice_id)): Path<(String, String)>,
    Json(body): Json<EuropeClaimBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let kind = parse_rail(&rail)?;
    let mut guard = route_state(&state)?;
    let record = guard
        .europe_payment_mut(&invoice_id)
        .filter(|r| r.kind == kind)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "europe payment not found"))?;
    record
        .state
        .submit_payer_reference(&body.payer_reference)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let record = guard
        .europe_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "europe payment not found"))?;
    Ok(Json(payment_json(&invoice_id, record)))
}

/// Confirm a payment as the operator, from the operator's
/// own bank app or statement. Merchant-scope payments are
/// refused here: the merchant confirms those himself.
async fn europe_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((rail, invoice_id)): Path<(String, String)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let kind = parse_rail(&rail)?;
    let mut guard = route_state(&state)?;
    let record = guard
        .europe_payment_mut(&invoice_id)
        .filter(|r| r.kind == kind)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "europe payment not found"))?;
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
        .europe_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "europe payment not found"))?;
    Ok(Json(payment_json(&invoice_id, record)))
}

// ── Europe merchant scope ───────────────────────────────────────────
//
// A merchant registers his OWN bank identity, keyed by his
// tenant id from the session claims (never a body field). A
// merchant invoice pays the merchant's own account when he
// registered one, otherwise the operator's; for a
// merchant-scope account the MERCHANT confirms.

/// Register the caller's own merchant Europe account.
async fn register_merchant_europe_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(rail): Path<String>,
    Json(body): Json<RegisterEuropeBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let kind = parse_rail(&rail)?;
    let merchant_id = claims.tenant_id.to_string();
    let registration = build_registration(kind, &body, RailAccountScope::Merchant(merchant_id))?;
    let mut guard = route_state(&state)?;
    let stored = guard.add_europe_registration(registration);
    Ok((StatusCode::CREATED, Json(registration_json(stored))))
}

/// Build a merchant invoice payload: the merchant's own
/// account if he registered one on this rail, otherwise the
/// operator's. The chosen scope is recorded on the payment
/// record.
async fn merchant_europe_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(rail): Path<String>,
    Json(body): Json<EuropeQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Europe)?;
    let kind = parse_rail(&rail)?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let candidates: Vec<EuropeRegistration> = guard
        .europe_registrations(kind)
        .into_iter()
        .cloned()
        .collect();
    let registration = crate::europe_rails::select_registration(&candidates, Some(&merchant_id))
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                format!("no {} account registered", kind.wire_name()),
            )
        })?
        .clone();
    let account_scope = registration.scope().clone();
    let (response, payload, amount_minor) =
        build_qr_response(&registration, &body, account_scope.clone())?;
    guard.start_europe_payment(
        &body.invoice_id,
        kind,
        Some(merchant_id),
        account_scope,
        payload,
        body.reference.clone(),
        amount_minor,
        registration.currency().to_string(),
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

/// Confirm a merchant-scope payment as the merchant himself.
/// The payment's account must be merchant-scope and must
/// belong to the caller's tenant.
async fn merchant_europe_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((rail, invoice_id)): Path<(String, String)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let kind = parse_rail(&rail)?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let record = guard
        .europe_payment_mut(&invoice_id)
        .filter(|r| r.kind == kind)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "europe payment not found"))?;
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
        .europe_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "europe payment not found"))?;
    Ok(Json(payment_json(&invoice_id, record)))
}
