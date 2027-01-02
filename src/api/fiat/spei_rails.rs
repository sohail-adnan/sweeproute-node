//! SPEI HTTP handlers (feature `fiat`, off by default):
//! the Mexico rail from `src/spei_rail.rs`, wired on the
//! shared data-driven skeleton in `super::shared`. This
//! rail returns a payment instruction (bank details plus a
//! unique reference), never a QR code: CoDi's format is
//! confidential and no SweepRoute code may be labelled a
//! CoDi QR. Confirmation states match every other native
//! rail: a payer reference is a claim (never proof), and
//! only the account owner confirms.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::NodeState;
use super::{bad, ApiResult, CreateAuth, CreatedResult, JsonResult, ReadAuth, St, UpdateAuth};
use crate::sepa_rail::RailAccountScope;
use crate::spei_rail::{
    SpeiRegistration, SPEI_FEE_REALITY, SPEI_NAME_CHECK_NOTE, SPEI_TRACKING_KEY_NOTE,
};

/// Mount the SPEI routes (operator scope and merchant
/// scope) onto the fiat router.
pub(super) fn mount_spei_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/fiat/spei/info", get(spei_info))
        .route("/api/fiat/spei/accounts", post(register_spei_account))
        .route("/api/fiat/spei/instructions", post(spei_instruction))
        .route(
            "/api/fiat/spei/payments/{invoice_id}/claim",
            post(spei_claim),
        )
        .route(
            "/api/fiat/spei/payments/{invoice_id}/confirm",
            post(spei_confirm),
        )
        .route(
            "/api/fiat/merchant/spei/accounts",
            post(register_merchant_spei_account),
        )
        .route(
            "/api/fiat/merchant/spei/instructions",
            post(merchant_spei_instruction),
        )
        .route(
            "/api/fiat/merchant/spei/payments/{invoice_id}/confirm",
            post(merchant_spei_confirm),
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
        (
            invoice_id,
            "spei",
            record.merchant_id.as_deref(),
            record.account_scope.as_str(),
        ),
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
async fn spei_info(State(state): St, ReadAuth(_claims): ReadAuth) -> JsonResult {
    let _ = state;
    let mut info = super::simple_info_json("spei", SPEI_FEE_REALITY);
    if let Value::Object(map) = &mut info {
        map.insert(
            "parked".to_string(),
            json!([{
                "rail": "codi",
                "country": "Mexico",
                "reason": "the CoDi QR format is confidential: Banxico releases its documentation only under a confidentiality agreement, for certified charging software, so no CoDi QR is generated or approximated",
            }]),
        );
    }
    Ok(Json(info))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterSpeiBody {
    clabe: String,
    beneficiary_name: String,
}

/// The SPEI registration parse at operator scope (the
/// unscoped constructor), as a function pointer for the
/// shared register handler in `super::shared`.
fn parse_operator_registration(
    body: &RegisterSpeiBody,
    _scope: RailAccountScope,
) -> ApiResult<SpeiRegistration> {
    SpeiRegistration::register(&body.clabe, &body.beneficiary_name).map_err(bad)
}

/// The SPEI registration parse at a given scope, as a
/// function pointer for the shared register handler.
fn parse_scoped_registration(
    body: &RegisterSpeiBody,
    scope: RailAccountScope,
) -> ApiResult<SpeiRegistration> {
    SpeiRegistration::register_scoped(&body.clabe, &body.beneficiary_name, scope).map_err(bad)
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
) -> ApiResult<(Value, crate::spei_rail::SpeiInstruction, Option<i64>)> {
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

/// The SPEI payment start, as a function pointer for the
/// shared instruction handlers in `super::shared`.
fn start_payment(
    guard: &mut crate::fiat::FiatRouteState,
    body: &SpeiInstructionBody,
    merchant_id: Option<String>,
    account_scope: RailAccountScope,
    instruction: &crate::spei_rail::SpeiInstruction,
    amount_minor: Option<i64>,
) {
    guard.start_spei_payment(
        &body.invoice_id,
        merchant_id,
        account_scope,
        instruction.clabe.clone(),
        instruction.numeric_reference.clone(),
        amount_minor,
        body.fx_rate_ref.clone(),
    );
}

// ── SPEI merchant scope ─────────────────────────────────────────────
//
// A merchant registers his OWN CLABE, keyed by his tenant id
// from the session claims (never a body field). A merchant
// invoice pays the merchant's own account when he registered
// one, otherwise the operator's; for a merchant-scope
// account the MERCHANT confirms.

/// The operator registration resolution for the shared
/// instruction handler: the operator-scope registration.
fn resolve_operator<'a>(
    guard: &'a crate::fiat::FiatRouteState,
    _merchant_id: Option<&'a str>,
) -> Option<&'a SpeiRegistration> {
    guard.spei_registration()
}

/// The merchant registration resolution for the shared
/// instruction handler: the merchant's own registration
/// when he has one, otherwise the operator's.
fn resolve_merchant<'a>(
    guard: &'a crate::fiat::FiatRouteState,
    merchant_id: Option<&'a str>,
) -> Option<&'a SpeiRegistration> {
    crate::spei_rail::select_registration(guard.spei_registrations(), merchant_id)
}

/// The scope reader for the shared instruction handler.
fn registration_scope(registration: &SpeiRegistration) -> RailAccountScope {
    registration.scope().clone()
}

super::simple_rail_handlers!(
    register: register_spei_account,
    merchant_register: register_merchant_spei_account,
    instruction: spei_instruction,
    merchant_instruction: merchant_spei_instruction,
    register_body: RegisterSpeiBody,
    instruction_body: SpeiInstructionBody,
    parse_operator: parse_operator_registration,
    parse_merchant: parse_scoped_registration,
    add: crate::fiat::FiatRouteState::add_spei_registration,
    render: registration_json,
    region: sweeproute_core::signedconfig::RailRegion::Spei,
    resolve_operator: resolve_operator,
    resolve_merchant: resolve_merchant,
    scope_of: registration_scope,
    operator_not_found: "spei account not registered",
    merchant_not_found: "no spei account registered",
    build: build_instruction_response,
    start: start_payment,
);

super::rail_fee_gate::confirm_ops!(
    ops: CONFIRM_OPS,
    claim_body: SpeiClaimBody,
    claim: spei_claim,
    confirm: spei_confirm,
    merchant_confirm: merchant_spei_confirm,
    record: crate::fiat::spei::SpeiPaymentRecord,
    not_found: "spei payment not found",
    render: payment_json,
    get_mut: crate::fiat::FiatRouteState::spei_payment_mut,
    get: crate::fiat::FiatRouteState::spei_payment,
);
