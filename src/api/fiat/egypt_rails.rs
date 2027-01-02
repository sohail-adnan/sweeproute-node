//! Egypt IPN HTTP handlers (feature `fiat`, off by
//! default): the Egypt rail from `src/egypt_rail.rs`, wired
//! on the shared data-driven skeleton in `super::shared`.
//! This rail returns a payment instruction (details plus
//! reference), never a QR code: there is no InstaPay
//! merchant QR standard. Confirmation states match every
//! other native rail: a payer reference is a claim (never
//! proof), and only the account owner confirms.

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
use crate::egypt_rail::{
    EgyptAddress, EgyptRegistration, EGYPT_FEE_REALITY, EGYPT_IPA_NOTE, EGYPT_LIMIT_NOTE,
};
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
        (
            invoice_id,
            "egypt",
            record.merchant_id.as_deref(),
            record.account_scope.as_str(),
        ),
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
    let _ = state;
    Ok(Json(super::simple_info_json("egypt", EGYPT_FEE_REALITY)))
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
) -> ApiResult<EgyptRegistration> {
    let address = EgyptAddress::from_form(&body.address_form, &body.address_value).map_err(bad)?;
    EgyptRegistration::register_scoped(address, &body.beneficiary_name, scope).map_err(bad)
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
) -> ApiResult<(Value, crate::egypt_rail::EgyptInstruction, Option<i64>)> {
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

/// The Egypt payment start, as a function pointer for the
/// shared instruction handlers in `super::shared`.
fn start_payment(
    guard: &mut crate::fiat::FiatRouteState,
    body: &EgyptInstructionBody,
    merchant_id: Option<String>,
    account_scope: RailAccountScope,
    instruction: &crate::egypt_rail::EgyptInstruction,
    amount_minor: Option<i64>,
) {
    guard.start_egypt_payment(
        &body.invoice_id,
        merchant_id,
        account_scope,
        instruction.address.form_name().to_string(),
        instruction.address.value().to_string(),
        amount_minor,
        body.fx_rate_ref.clone(),
    );
}

// ── Egypt merchant scope ────────────────────────────────────────────
//
// A merchant registers his OWN IPN address, keyed by his
// tenant id from the session claims (never a body field). A
// merchant invoice pays the merchant's own account when he
// registered one, otherwise the operator's; for a
// merchant-scope account the MERCHANT confirms.

/// The operator registration resolution for the shared
/// instruction handler: the operator-scope registration.
fn resolve_operator<'a>(
    guard: &'a crate::fiat::FiatRouteState,
    _merchant_id: Option<&'a str>,
) -> Option<&'a EgyptRegistration> {
    guard.egypt_registration()
}

/// The merchant registration resolution for the shared
/// instruction handler: the merchant's own registration
/// when he has one, otherwise the operator's.
fn resolve_merchant<'a>(
    guard: &'a crate::fiat::FiatRouteState,
    merchant_id: Option<&'a str>,
) -> Option<&'a EgyptRegistration> {
    crate::egypt_rail::select_registration(guard.egypt_registrations(), merchant_id)
}

/// The scope reader for the shared instruction handler.
fn registration_scope(registration: &EgyptRegistration) -> RailAccountScope {
    registration.scope().clone()
}

super::simple_rail_handlers!(
    register: register_egypt_account,
    merchant_register: register_merchant_egypt_account,
    instruction: egypt_instruction,
    merchant_instruction: merchant_egypt_instruction,
    register_body: RegisterEgyptBody,
    instruction_body: EgyptInstructionBody,
    parse_operator: parse_registration,
    parse_merchant: parse_registration,
    add: crate::fiat::FiatRouteState::add_egypt_registration,
    render: registration_json,
    region: sweeproute_core::signedconfig::RailRegion::Egypt,
    resolve_operator: resolve_operator,
    resolve_merchant: resolve_merchant,
    scope_of: registration_scope,
    operator_not_found: "egypt account not registered",
    merchant_not_found: "no egypt account registered",
    build: build_instruction_response,
    start: start_payment,
);

super::rail_fee_gate::confirm_ops!(
    ops: CONFIRM_OPS,
    claim_body: EgyptClaimBody,
    claim: egypt_claim,
    confirm: egypt_confirm,
    merchant_confirm: merchant_egypt_confirm,
    record: crate::fiat::egypt::EgyptPaymentRecord,
    not_found: "egypt payment not found",
    render: payment_json,
    get_mut: crate::fiat::FiatRouteState::egypt_payment_mut,
    get: crate::fiat::FiatRouteState::egypt_payment,
);
