//! Egypt IPN HTTP handlers (feature `fiat`, off by
//! default): the Egypt rail from `src/egypt_rail.rs`, wired
//! with the same shapes as the SPEI handlers in
//! `super::spei_rails`. This rail returns a payment
//! instruction (details plus reference), never a QR code:
//! there is no InstaPay merchant QR standard. Confirmation
//! states match every other native rail: a payer reference
//! is a claim (never proof), and only the account owner
//! confirms.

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
use crate::egypt_rail::{
    EgyptAddress, EgyptRegistration, EGYPT_FEE_REALITY, EGYPT_IPA_NOTE, EGYPT_LIMIT_NOTE,
};
use crate::rbac::Action;
use crate::sepa_rail::RailAccountScope;

/// Mount the Egypt routes (operator scope and merchant
/// scope) onto the fiat router.
pub(super) fn mount_egypt_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/fiat/egypt/info", get(egypt_info))
        .route("/api/fiat/egypt/accounts", post(register_egypt_account))
        .route("/api/fiat/egypt/instructions", post(egypt_instruction))
        .route(
            "/api/fiat/egypt/payments/{invoice_id}/claim",
            post(egypt_claim),
        )
        .route(
            "/api/fiat/egypt/payments/{invoice_id}/confirm",
            post(egypt_confirm),
        )
        .route(
            "/api/fiat/merchant/egypt/accounts",
            post(register_merchant_egypt_account),
        )
        .route(
            "/api/fiat/merchant/egypt/instructions",
            post(merchant_egypt_instruction),
        )
        .route(
            "/api/fiat/merchant/egypt/payments/{invoice_id}/confirm",
            post(merchant_egypt_confirm),
        )
}

fn bad(message: String) -> (StatusCode, Json<Value>) {
    err(StatusCode::BAD_REQUEST, message)
}

fn registration_json(registration: &EgyptRegistration) -> Value {
    json!({
        "rail": "egypt",
        "addressForm": registration.address().form_name(),
        "address": registration.address().value(),
        "beneficiaryName": registration.beneficiary_name(),
        "currency": "EGP",
        "scope": registration.scope().as_str(),
        "verification": registration.verification().as_str(),
        "feeReality": EGYPT_FEE_REALITY,
    })
}

fn payment_json(invoice_id: &str, record: &crate::fiat::egypt::EgyptPaymentRecord) -> Value {
    json!({
        "invoiceId": invoice_id,
        "rail": "egypt",
        "merchantId": record.merchant_id,
        "accountScope": record.account_scope.as_str(),
        "addressForm": record.address_form,
        "address": record.address_value,
        "amountMinor": record.amount_minor,
        "currency": "EGP",
        "fxRateRef": record.fx_rate_ref,
        "state": record.state.as_str(),
        "confirmationSource": record.state.source_label(),
    })
}

/// The Egypt fee reality verbatim, plus the confirmation
/// labels.
async fn egypt_info(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    Ok(Json(json!({
        "rails": [{ "rail": "egypt", "feeReality": EGYPT_FEE_REALITY }],
        "claimSource": crate::emvco_rails::CONFIRMATION_SOURCE_PAYER_CLAIM,
        "confirmationSource": crate::emvco_rails::CONFIRMATION_SOURCE_OPERATOR,
        "automaticConfirmation": false,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterEgyptBody {
    address_form: String,
    address_value: String,
    beneficiary_name: String,
}

fn parse_registration(
    body: &RegisterEgyptBody,
    scope: RailAccountScope,
) -> Result<EgyptRegistration, (StatusCode, Json<Value>)> {
    let address = EgyptAddress::from_form(&body.address_form, &body.address_value).map_err(bad)?;
    EgyptRegistration::register_scoped(address, &body.beneficiary_name, scope).map_err(bad)
}

/// Register an operator IPN account. This records an
/// address the operator already holds; it issues nothing.
async fn register_egypt_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterEgyptBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let registration = parse_registration(&body, RailAccountScope::Operator)?;
    let mut guard = route_state(&state)?;
    let stored = guard.add_egypt_registration(registration);
    Ok((StatusCode::CREATED, Json(registration_json(stored))))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EgyptInstructionBody {
    invoice_id: String,
    amount_text: String,
    fx_rate_ref: Option<String>,
}

fn build_instruction_response(
    registration: &EgyptRegistration,
    body: &EgyptInstructionBody,
    account_scope: RailAccountScope,
) -> Result<(Value, crate::egypt_rail::EgyptInstruction, Option<i64>), (StatusCode, Json<Value>)> {
    let instruction = registration
        .instruction_for(&body.invoice_id, &body.amount_text)
        .map_err(bad)?;
    let amount_minor = crate::europe_rails::amount_text_to_minor(&body.amount_text)
        .map(|minor| i64::try_from(minor).unwrap_or(i64::MAX))
        .map_err(bad)?;
    let address = instruction.address.value();
    let (ipa, mobile, account, iban) = match instruction.address.form_name() {
        "ipa" => (Some(address), None, None, None),
        "mobile" => (None, Some(address), None, None),
        "account" => (None, None, Some(address), None),
        _ => (None, None, None, Some(address)),
    };
    let response = json!({
        "rail": "egypt",
        "instruction": {
            "ipa": ipa,
            "mobileNumber": mobile,
            "accountNumber": account,
            "iban": iban,
            "beneficiaryName": instruction.beneficiary_name,
            "amountText": instruction.amount_text,
            "currency": "EGP",
            "reference": instruction.reference,
        },
        "feeReality": EGYPT_FEE_REALITY,
        "accountScope": account_scope.as_str(),
        "state": "awaiting",
        "limitNote": EGYPT_LIMIT_NOTE,
        "addressNote": if ipa.is_some() { Some(EGYPT_IPA_NOTE) } else { None },
    });
    Ok((response, instruction, Some(amount_minor)))
}

/// Build the IPN instruction for one invoice against the
/// operator's registered address.
async fn egypt_instruction(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<EgyptInstructionBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Egypt)?;
    let mut guard = route_state(&state)?;
    let registration = guard
        .egypt_registration()
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "egypt account not registered"))?
        .clone();
    let (response, instruction, amount_minor) =
        build_instruction_response(&registration, &body, RailAccountScope::Operator)?;
    guard.start_egypt_payment(
        &body.invoice_id,
        None,
        RailAccountScope::Operator,
        instruction.address.form_name().to_string(),
        instruction.address.value().to_string(),
        amount_minor,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EgyptClaimBody {
    payer_reference: String,
}

/// Record a payer-submitted reference. The response state
/// is `claimed` with the claim label — never `confirmed`.
async fn egypt_claim(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
    Json(body): Json<EgyptClaimBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    let record = guard
        .egypt_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "egypt payment not found"))?;
    record
        .state
        .submit_payer_reference(&body.payer_reference)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let record = guard
        .egypt_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "egypt payment not found"))?;
    Ok(Json(payment_json(&invoice_id, record)))
}

/// Confirm a payment as the operator, from the operator's
/// own bank app or statement. Merchant-scope payments are
/// refused here: the merchant confirms those himself.
async fn egypt_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    let record = guard
        .egypt_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "egypt payment not found"))?;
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
        .egypt_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "egypt payment not found"))?;
    Ok(Json(payment_json(&invoice_id, record)))
}

// ── Egypt merchant scope ────────────────────────────────────────────
//
// A merchant registers his OWN IPN address, keyed by his
// tenant id from the session claims (never a body field). A
// merchant invoice pays the merchant's own account when he
// registered one, otherwise the operator's; for a
// merchant-scope account the MERCHANT confirms.

/// Register the caller's own merchant IPN account.
async fn register_merchant_egypt_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterEgyptBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let merchant_id = claims.tenant_id.to_string();
    let registration = parse_registration(&body, RailAccountScope::Merchant(merchant_id))?;
    let mut guard = route_state(&state)?;
    let stored = guard.add_egypt_registration(registration);
    Ok((StatusCode::CREATED, Json(registration_json(stored))))
}

/// Build a merchant invoice instruction: the merchant's own
/// address if he registered one, otherwise the operator's.
async fn merchant_egypt_instruction(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<EgyptInstructionBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Egypt)?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let registration =
        crate::egypt_rail::select_registration(guard.egypt_registrations(), Some(&merchant_id))
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no egypt account registered"))?
            .clone();
    let account_scope = registration.scope().clone();
    let (response, instruction, amount_minor) =
        build_instruction_response(&registration, &body, account_scope.clone())?;
    guard.start_egypt_payment(
        &body.invoice_id,
        Some(merchant_id),
        account_scope,
        instruction.address.form_name().to_string(),
        instruction.address.value().to_string(),
        amount_minor,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

/// Confirm a merchant-scope payment as the merchant himself.
async fn merchant_egypt_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let record = guard
        .egypt_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "egypt payment not found"))?;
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
        .egypt_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "egypt payment not found"))?;
    Ok(Json(payment_json(&invoice_id, record)))
}
