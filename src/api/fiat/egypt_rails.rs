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
    http::StatusCode,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::session::err;
use super::super::NodeState;
use super::{
    bad, region_gate, route_state, CreateAuth, CreatedResult, JsonResult, NodeArc, ReadAuth, St,
    UpdateAuth,
};
use crate::egypt_rail::{
    EgyptAddress, EgyptRegistration, EGYPT_FEE_REALITY, EGYPT_IPA_NOTE, EGYPT_LIMIT_NOTE,
};
use crate::sepa_rail::RailAccountScope;

/// Mount the Egypt routes (operator scope and merchant
/// scope) onto the fiat router.
pub(super) fn mount_egypt_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    super::mount_simple_rail(
        router,
        "egypt",
        egypt_info,
        register_egypt_account,
        egypt_instruction,
        egypt_claim,
        egypt_confirm,
        register_merchant_egypt_account,
        merchant_egypt_instruction,
        merchant_egypt_confirm,
    )
}

fn registration_json(registration: &EgyptRegistration) -> Value {
    super::rail_registration_json(
        "egypt",
        json!({
            "addressForm": registration.address().form_name(),
            "address": registration.address().value(),
        }),
        registration.beneficiary_name(),
        "EGP",
        registration.scope().as_str(),
        registration.verification().as_str(),
        EGYPT_FEE_REALITY,
    )
}

fn payment_json(invoice_id: &str, record: &crate::fiat::egypt::EgyptPaymentRecord) -> Value {
    super::rail_payment_json(
        invoice_id,
        "egypt",
        record.merchant_id.as_deref(),
        record.account_scope.as_str(),
        json!({
            "addressForm": record.address_form,
            "address": record.address_value,
        }),
        record.amount_minor,
        "EGP",
        record.fx_rate_ref.as_deref(),
        &record.state,
    )
}

/// The Egypt fee reality verbatim, plus the confirmation
/// labels.
async fn egypt_info(State(state): St, ReadAuth(_claims): ReadAuth) -> JsonResult {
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
    State(state): St,
    CreateAuth(_claims): CreateAuth,
    Json(body): Json<RegisterEgyptBody>,
) -> CreatedResult {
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
    let amount_minor = crate::europe_rails::amount_text_to_minor_for(&body.amount_text, 2)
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
    State(state): St,
    CreateAuth(_claims): CreateAuth,
    Json(body): Json<EgyptInstructionBody>,
) -> JsonResult {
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
    State(state): St,
    UpdateAuth(_claims): UpdateAuth,
    Path(invoice_id): Path<String>,
    Json(body): Json<EgyptClaimBody>,
) -> JsonResult {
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

/// This rail's confirm wiring for the shared fee gate
/// (`rail_fee_gate::ConfirmOps`): the operator and
/// merchant confirm handlers below are one-line calls
/// into it.
const CONFIRM_OPS: super::rail_fee_gate::ConfirmOps<crate::fiat::egypt::EgyptPaymentRecord> =
    super::rail_fee_gate::ConfirmOps {
        view: super::rail_fee_gate::RailView {
            not_found: "egypt payment not found",
            render: payment_json,
        },
        get_mut: crate::fiat::FiatRouteState::egypt_payment_mut,
        get: crate::fiat::FiatRouteState::egypt_payment,
    };

/// Confirm a payment as the operator, from the operator's
/// own bank app or statement. Merchant-scope payments are
/// refused here: the merchant confirms those himself.
async fn egypt_confirm(
    State(state): St,
    UpdateAuth(claims): UpdateAuth,
    Path(invoice_id): Path<String>,
) -> JsonResult {
    CONFIRM_OPS.operator(&state, &claims, &invoice_id).await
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
    State(state): St,
    CreateAuth(claims): CreateAuth,
    Json(body): Json<RegisterEgyptBody>,
) -> CreatedResult {
    let merchant_id = claims.tenant_id.to_string();
    let registration = parse_registration(&body, RailAccountScope::Merchant(merchant_id))?;
    let mut guard = route_state(&state)?;
    let stored = guard.add_egypt_registration(registration);
    Ok((StatusCode::CREATED, Json(registration_json(stored))))
}

/// Build a merchant invoice instruction: the merchant's own
/// address if he registered one, otherwise the operator's.
async fn merchant_egypt_instruction(
    State(state): St,
    CreateAuth(claims): CreateAuth,
    Json(body): Json<EgyptInstructionBody>,
) -> JsonResult {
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
    State(state): St,
    UpdateAuth(claims): UpdateAuth,
    Path(invoice_id): Path<String>,
) -> JsonResult {
    CONFIRM_OPS.merchant(&state, &claims, &invoice_id).await
}
