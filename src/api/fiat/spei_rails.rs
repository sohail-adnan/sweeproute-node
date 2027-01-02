//! SPEI HTTP handlers (feature `fiat`, off by default):
//! the Mexico rail from `src/spei_rail.rs`, wired with the
//! same shapes as the KHQR handlers in `super::khqr_rails`.
//! This rail returns a payment instruction (bank details
//! plus a unique reference), never a QR code: CoDi's format
//! is confidential and no SweepRoute code may be labelled a
//! CoDi QR. Confirmation states match every other native
//! rail: a payer reference is a claim (never proof), and
//! only the account owner confirms.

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
use super::{bad, region_gate, route_state, CreatedResult, CreateAuth, JsonResult, NodeArc, St, ReadAuth, UpdateAuth};
use crate::sepa_rail::RailAccountScope;
use crate::spei_rail::{
    SpeiRegistration, SPEI_FEE_REALITY, SPEI_NAME_CHECK_NOTE, SPEI_TRACKING_KEY_NOTE,
};

/// Mount the SPEI routes (operator scope and merchant
/// scope) onto the fiat router.
pub(super) fn mount_spei_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    super::mount_simple_rail(
        router,
        "spei",
        spei_info,
        register_spei_account,
        spei_instruction,
        spei_claim,
        spei_confirm,
        register_merchant_spei_account,
        merchant_spei_instruction,
        merchant_spei_confirm,
    )
}

fn registration_json(registration: &SpeiRegistration) -> Value {
    super::rail_registration_json(
        "spei",
        json!({ "clabe": registration.clabe() }),
        registration.beneficiary_name(),
        "MXN",
        registration.scope().as_str(),
        registration.verification().as_str(),
        SPEI_FEE_REALITY,
    )
}

fn payment_json(invoice_id: &str, record: &crate::fiat::spei::SpeiPaymentRecord) -> Value {
    super::rail_payment_json(
        invoice_id,
        "spei",
        record.merchant_id.as_deref(),
        record.account_scope.as_str(),
        json!({
            "clabe": record.clabe,
            "numericReference": record.numeric_reference,
        }),
        record.amount_minor,
        "MXN",
        record.fx_rate_ref.as_deref(),
        &record.state,
    )
}

/// The SPEI fee reality verbatim, plus the confirmation
/// labels and the CoDi park.
async fn spei_info(
    State(state): St,
    ReadAuth(_claims): ReadAuth,
) -> JsonResult {
    Ok(Json(json!({
        "rails": [{ "rail": "spei", "feeReality": SPEI_FEE_REALITY }],
        "claimSource": crate::emvco_rails::CONFIRMATION_SOURCE_PAYER_CLAIM,
        "confirmationSource": crate::emvco_rails::CONFIRMATION_SOURCE_OPERATOR,
        "automaticConfirmation": false,
        "parked": [{
            "rail": "codi",
            "country": "Mexico",
            "reason": "the CoDi QR format is confidential: Banxico releases its documentation only under a confidentiality agreement, for certified charging software, so no CoDi QR is generated or approximated",
        }],
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterSpeiBody {
    clabe: String,
    beneficiary_name: String,
}

/// Register an operator SPEI account. This records a CLABE
/// the operator already holds at his bank; it issues
/// nothing.
async fn register_spei_account(
    State(state): St,
    CreateAuth(_claims): CreateAuth,
    Json(body): Json<RegisterSpeiBody>,
) -> CreatedResult {
    let registration =
        SpeiRegistration::register(&body.clabe, &body.beneficiary_name).map_err(bad)?;
    let mut guard = route_state(&state)?;
    let stored = guard.add_spei_registration(registration);
    Ok((StatusCode::CREATED, Json(registration_json(stored))))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SpeiInstructionBody {
    invoice_id: String,
    amount_text: String,
    fx_rate_ref: Option<String>,
}

fn build_instruction_response(
    registration: &SpeiRegistration,
    body: &SpeiInstructionBody,
    account_scope: RailAccountScope,
) -> Result<(Value, crate::spei_rail::SpeiInstruction, Option<i64>), (StatusCode, Json<Value>)> {
    let instruction = registration
        .instruction_for(&body.invoice_id, &body.amount_text)
        .map_err(bad)?;
    let amount_minor = crate::europe_rails::amount_text_to_minor_for(&body.amount_text, 2)
        .map(|minor| i64::try_from(minor).unwrap_or(i64::MAX))
        .map_err(bad)?;
    let response = json!({
        "rail": "spei",
        "instruction": {
            "clabe": instruction.clabe,
            "beneficiaryName": instruction.beneficiary_name,
            "amountText": instruction.amount_text,
            "currency": "MXN",
            "numericReference": instruction.numeric_reference,
            "concept": instruction.concept,
        },
        "feeReality": SPEI_FEE_REALITY,
        "accountScope": account_scope.as_str(),
        "state": "awaiting",
        "nameCheckNote": SPEI_NAME_CHECK_NOTE,
        "trackingKeyNote": SPEI_TRACKING_KEY_NOTE,
    });
    Ok((response, instruction, Some(amount_minor)))
}

/// Build the SPEI instruction for one invoice against the
/// operator's registered CLABE.
async fn spei_instruction(
    State(state): St,
    CreateAuth(_claims): CreateAuth,
    Json(body): Json<SpeiInstructionBody>,
) -> JsonResult {
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Spei)?;
    let mut guard = route_state(&state)?;
    let registration = guard
        .spei_registration()
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "spei account not registered"))?
        .clone();
    let (response, instruction, amount_minor) =
        build_instruction_response(&registration, &body, RailAccountScope::Operator)?;
    guard.start_spei_payment(
        &body.invoice_id,
        None,
        RailAccountScope::Operator,
        instruction.clabe.clone(),
        instruction.numeric_reference.clone(),
        amount_minor,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SpeiClaimBody {
    payer_reference: String,
}

/// Record a payer-submitted reference. The response state
/// is `claimed` with the claim label — never `confirmed`.
async fn spei_claim(
    State(state): St,
    UpdateAuth(_claims): UpdateAuth,
    Path(invoice_id): Path<String>,
    Json(body): Json<SpeiClaimBody>,
) -> JsonResult {
    let mut guard = route_state(&state)?;
    let record = guard
        .spei_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "spei payment not found"))?;
    record
        .state
        .submit_payer_reference(&body.payer_reference)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let record = guard
        .spei_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "spei payment not found"))?;
    Ok(Json(payment_json(&invoice_id, record)))
}

/// This rail's confirm wiring for the shared fee gate
/// (`rail_fee_gate::ConfirmOps`): the operator and
/// merchant confirm handlers below are one-line calls
/// into it.
const CONFIRM_OPS: super::rail_fee_gate::ConfirmOps<crate::fiat::spei::SpeiPaymentRecord> =
    super::rail_fee_gate::ConfirmOps {
        view: super::rail_fee_gate::RailView {
            not_found: "spei payment not found",
            render: payment_json,
        },
        get_mut: crate::fiat::FiatRouteState::spei_payment_mut,
        get: crate::fiat::FiatRouteState::spei_payment,
    };

/// Confirm a payment as the operator, from the operator's
/// own bank app or statement. Merchant-scope payments are
/// refused here: the merchant confirms those himself.
async fn spei_confirm(
    State(state): St,
    UpdateAuth(claims): UpdateAuth,
    Path(invoice_id): Path<String>,
) -> JsonResult {
    CONFIRM_OPS.operator(&state, &claims, &invoice_id).await
}

// ── SPEI merchant scope ─────────────────────────────────────────────
//
// A merchant registers his OWN CLABE, keyed by his tenant id
// from the session claims (never a body field). A merchant
// invoice pays the merchant's own account when he registered
// one, otherwise the operator's; for a merchant-scope
// account the MERCHANT confirms.

/// Register the caller's own merchant SPEI account.
async fn register_merchant_spei_account(
    State(state): St,
    CreateAuth(claims): CreateAuth,
    Json(body): Json<RegisterSpeiBody>,
) -> CreatedResult {
    let merchant_id = claims.tenant_id.to_string();
    let registration = SpeiRegistration::register_scoped(
        &body.clabe,
        &body.beneficiary_name,
        RailAccountScope::Merchant(merchant_id),
    )
    .map_err(bad)?;
    let mut guard = route_state(&state)?;
    let stored = guard.add_spei_registration(registration);
    Ok((StatusCode::CREATED, Json(registration_json(stored))))
}

/// Build a merchant invoice instruction: the merchant's own
/// CLABE if he registered one, otherwise the operator's.
async fn merchant_spei_instruction(
    State(state): St,
    CreateAuth(claims): CreateAuth,
    Json(body): Json<SpeiInstructionBody>,
) -> JsonResult {
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Spei)?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let registration =
        crate::spei_rail::select_registration(guard.spei_registrations(), Some(&merchant_id))
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "no spei account registered"))?
            .clone();
    let account_scope = registration.scope().clone();
    let (response, instruction, amount_minor) =
        build_instruction_response(&registration, &body, account_scope.clone())?;
    guard.start_spei_payment(
        &body.invoice_id,
        Some(merchant_id),
        account_scope,
        instruction.clabe.clone(),
        instruction.numeric_reference.clone(),
        amount_minor,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

/// Confirm a merchant-scope payment as the merchant himself.
async fn merchant_spei_confirm(
    State(state): St,
    UpdateAuth(claims): UpdateAuth,
    Path(invoice_id): Path<String>,
) -> JsonResult {
    CONFIRM_OPS.merchant(&state, &claims, &invoice_id).await
}
