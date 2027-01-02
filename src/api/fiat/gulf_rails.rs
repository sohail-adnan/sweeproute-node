//! Gulf alias pack HTTP handlers (feature `fiat`, off
//! by default): the four Gulf rails from
//! `src/gulf_rail.rs`, wired on the shared data-driven
//! skeleton in `super::shared`. Every rail returns a
//! payment instruction (details plus reference), never a
//! QR code: no public QR generation specification exists
//! for any of the four. A rail serves instructions for an
//! account only after that account holder's bank merchant
//! terms are recorded on file (the bank-terms gate).
//! Confirmation states match every other native rail: a
//! payer reference is a claim (never proof), and only the
//! account owner confirms.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::session::err;
use super::super::NodeState;
use super::{
    bad, region_gate, route_state, ApiResult, CreateAuth, CreatedResult, JsonResult, ReadAuth, St,
    UpdateAuth,
};
use crate::gulf_rail::{GulfAddress, GulfRail, GulfRegistration};
use crate::sepa_rail::RailAccountScope;

/// Mount the Gulf routes (operator scope and merchant
/// scope) onto the fiat router. The pack carries two
/// extra bank-terms routes the simple-rail mount does not
/// have, so it mounts explicitly on the same route shapes.
pub(super) fn mount_gulf_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    router
        .route("/api/fiat/gulf/info", get(gulf_info))
        .route("/api/fiat/gulf/accounts", post(register_gulf_account))
        .route(
            "/api/fiat/gulf/accounts/bank-terms",
            post(record_operator_bank_terms),
        )
        .route("/api/fiat/gulf/instructions", post(gulf_instruction))
        .route(
            "/api/fiat/gulf/payments/{invoice_id}/claim",
            post(gulf_claim),
        )
        .route(
            "/api/fiat/gulf/payments/{invoice_id}/confirm",
            post(gulf_confirm),
        )
        .route(
            "/api/fiat/merchant/gulf/accounts",
            post(register_merchant_gulf_account),
        )
        .route(
            "/api/fiat/merchant/gulf/accounts/bank-terms",
            post(record_merchant_bank_terms),
        )
        .route(
            "/api/fiat/merchant/gulf/instructions",
            post(merchant_gulf_instruction),
        )
        .route(
            "/api/fiat/merchant/gulf/payments/{invoice_id}/confirm",
            post(merchant_gulf_confirm),
        )
}

fn parse_rail(name: &str) -> ApiResult<GulfRail> {
    GulfRail::from_wire(name).ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            format!("unknown gulf rail '{name}' (accepted: aani, fawran, wamd, sarie)"),
        )
    })
}

fn registration_json(registration: &GulfRegistration) -> Value {
    json!({
        "rail": registration.rail().wire_name(),
        "displayName": registration.rail().display_name(),
        "addressForm": registration.address().form_name(),
        "address": registration.address().value(),
        "beneficiaryName": registration.beneficiary_name(),
        "currency": registration.rail().currency(),
        "scope": registration.scope().as_str(),
        "verification": registration.verification().as_str(),
        "bankTermsOnFile": registration.bank_terms_on_file(),
        "feeReality": registration.rail().fee_reality(),
        "priceStatus": registration.rail().price_status(),
    })
}

fn payment_json(invoice_id: &str, record: &crate::fiat::gulf::GulfPaymentRecord) -> Value {
    json!({
        "invoiceId": invoice_id,
        "rail": record.rail,
        "merchantId": record.merchant_id,
        "accountScope": record.account_scope.as_str(),
        "addressForm": record.address_form,
        "address": record.address_value,
        "amountMinor": record.amount_minor,
        "currency": record.currency,
        "fxRateRef": record.fx_rate_ref,
        "state": record.state.as_str(),
        "confirmationSource": record.state.source_label(),
    })
}

/// The four Gulf rails with their exact fee labels and
/// price statuses (Aani UNPRICED), plus the confirmation
/// labels.
async fn gulf_info(State(state): St, ReadAuth(_claims): ReadAuth) -> JsonResult {
    let _ = state;
    let rails: Vec<Value> = GulfRail::ALL
        .iter()
        .map(|rail| {
            json!({
                "rail": rail.wire_name(),
                "displayName": rail.display_name(),
                "currency": rail.currency(),
                "feeReality": rail.fee_reality(),
                "priceStatus": rail.price_status(),
            })
        })
        .collect();
    Ok(Json(super::rails_info_json(rails)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterGulfBody {
    rail: String,
    address_form: String,
    address_value: String,
    beneficiary_name: String,
}

fn parse_registration(
    body: &RegisterGulfBody,
    scope: RailAccountScope,
) -> ApiResult<GulfRegistration> {
    let rail = parse_rail(&body.rail)?;
    let address =
        GulfAddress::from_form(rail, &body.address_form, &body.address_value).map_err(bad)?;
    GulfRegistration::register_scoped(rail, address, &body.beneficiary_name, scope).map_err(bad)
}

/// Register an operator Gulf account. This records an
/// address the operator already holds; it issues
/// nothing, and the rail stays off for the account
/// until its bank merchant terms are recorded on file.
async fn register_gulf_account(
    State(state): St,
    CreateAuth(_claims): CreateAuth,
    Json(body): Json<RegisterGulfBody>,
) -> CreatedResult {
    super::register_account(
        &state,
        &body,
        RailAccountScope::Operator,
        parse_registration,
        crate::fiat::FiatRouteState::add_gulf_registration,
        registration_json,
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct GulfBankTermsBody {
    rail: String,
}

/// Record that the operator's bank merchant terms for
/// one rail are on file, switching the rail on for the
/// operator's account on that rail.
async fn record_operator_bank_terms(
    State(state): St,
    UpdateAuth(_claims): UpdateAuth,
    Json(body): Json<GulfBankTermsBody>,
) -> JsonResult {
    record_bank_terms_as(&state, &body, None)
}

/// The one bank-terms body, for either scope: record that
/// the account holder's bank merchant terms for one rail
/// are on file, switching the rail on for his account on
/// that rail — the operator's account (`merchant_id` is
/// `None`) or the calling merchant's own.
fn record_bank_terms_as(
    state: &Arc<NodeState>,
    body: &GulfBankTermsBody,
    merchant_id: Option<String>,
) -> JsonResult {
    let rail = parse_rail(&body.rail)?;
    let mut guard = route_state(state)?;
    let registration = match &merchant_id {
        None => guard.gulf_registration_mut(rail),
        Some(merchant_id) => guard.merchant_gulf_registration_mut(rail, merchant_id),
    }
    .ok_or_else(|| {
        err(
            StatusCode::NOT_FOUND,
            "no gulf account registered for this rail",
        )
    })?;
    registration.record_bank_terms_on_file();
    Ok(Json(registration_json(registration)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct GulfInstructionBody {
    rail: String,
    invoice_id: String,
    amount_text: String,
    purpose: Option<String>,
    fx_rate_ref: Option<String>,
}

/// A built instruction: the response JSON, the domain
/// instruction (for the payment record) and the minor
/// amount.
type InstructionOutcome = (Value, crate::gulf_rail::GulfInstruction, Option<i64>);

fn build_instruction_response(
    registration: &GulfRegistration,
    body: &GulfInstructionBody,
    account_scope: RailAccountScope,
) -> ApiResult<InstructionOutcome> {
    if !registration.bank_terms_on_file() {
        return Err(err(
            StatusCode::FORBIDDEN,
            format!(
                "the bank merchant terms for {} are not on file for this account; the rail is not switched on for it yet",
                registration.rail().display_name()
            ),
        ));
    }
    let instruction = registration
        .instruction_for(&body.invoice_id, &body.amount_text, body.purpose.as_deref())
        .map_err(bad)?;
    let amount_minor = crate::europe_rails::amount_text_to_minor_for(
        &body.amount_text,
        registration.rail().fraction_digits(),
    )
    .map(|minor| i64::try_from(minor).unwrap_or(i64::MAX))
    .map_err(bad)?;
    let address = instruction.address.value();
    let (tag, mobile, alias, national_id, email, unified_number, iban) =
        match instruction.address.form_name() {
            "tag" => (Some(address), None, None, None, None, None, None),
            "mobile" => (None, Some(address), None, None, None, None, None),
            "alias" => (None, None, Some(address), None, None, None, None),
            "national_id" => (None, None, None, Some(address), None, None, None),
            "email" => (None, None, None, None, Some(address), None, None),
            "unified_number" => (None, None, None, None, None, Some(address), None),
            _ => (None, None, None, None, None, None, Some(address)),
        };
    let rail = registration.rail();
    let response = json!({
        "rail": rail.wire_name(),
        "displayName": rail.display_name(),
        "currency": rail.currency(),
        "instruction": {
            "merchantTag": tag,
            "mobileNumber": mobile,
            "alias": alias,
            "nationalId": national_id,
            "email": email,
            "unifiedNumber": unified_number,
            "iban": iban,
            "beneficiaryName": instruction.beneficiary_name,
            "amountText": instruction.amount_text,
            "currency": rail.currency(),
            "reference": instruction.reference,
            "purpose": instruction.purpose,
        },
        "feeReality": rail.fee_reality(),
        "priceStatus": rail.price_status(),
        "accountScope": account_scope.as_str(),
        "state": "awaiting",
        "limitNote": rail.limit_note(),
        "nameCheckNote": rail.name_check_note(),
    });
    Ok((response, instruction, Some(amount_minor)))
}

/// Build the Gulf instruction for one invoice against
/// the operator's registered account on that rail.
async fn gulf_instruction(
    State(state): St,
    CreateAuth(_claims): CreateAuth,
    Json(body): Json<GulfInstructionBody>,
) -> JsonResult {
    gulf_instruction_as(&state, &body, None)
}

/// The one Gulf instruction body, for either scope: with
/// no merchant id the operator's account on the rail and
/// operator scope are used; with one, the merchant's own
/// account if he registered one on that rail, otherwise
/// the operator's, and the chosen scope is recorded on
/// the payment record.
fn gulf_instruction_as(
    state: &Arc<NodeState>,
    body: &GulfInstructionBody,
    merchant_id: Option<String>,
) -> JsonResult {
    region_gate(state, sweeproute_core::signedconfig::RailRegion::Gulf)?;
    let rail = parse_rail(&body.rail)?;
    let mut guard = route_state(state)?;
    let registration = match &merchant_id {
        None => guard
            .gulf_registration(rail)
            .ok_or_else(|| err(StatusCode::NOT_FOUND, "gulf account not registered"))?
            .clone(),
        Some(merchant_id) => crate::gulf_rail::select_registration(
            guard.gulf_registrations(),
            rail,
            Some(merchant_id.as_str()),
        )
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no gulf account registered"))?
        .clone(),
    };
    let account_scope = match &merchant_id {
        None => RailAccountScope::Operator,
        Some(_) => registration.scope().clone(),
    };
    let (response, instruction, amount_minor) =
        build_instruction_response(&registration, body, account_scope.clone())?;
    guard.start_gulf_payment(
        &body.invoice_id,
        merchant_id,
        account_scope,
        rail,
        instruction.address.form_name().to_string(),
        instruction.address.value().to_string(),
        amount_minor,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(response))
}

// ── Gulf merchant scope ─────────────────────────────────────────────
//
// A merchant registers his OWN Gulf account, keyed by
// his tenant id from the session claims (never a body
// field). A merchant invoice pays the merchant's own
// account when he registered one, otherwise the
// operator's; for a merchant-scope account the MERCHANT
// confirms. The bank-terms gate applies per account:
// the merchant records his own bank's merchant terms
// for his account.

/// Register the caller's own merchant Gulf account.
async fn register_merchant_gulf_account(
    State(state): St,
    CreateAuth(claims): CreateAuth,
    Json(body): Json<RegisterGulfBody>,
) -> CreatedResult {
    let merchant_id = claims.tenant_id.to_string();
    super::register_account(
        &state,
        &body,
        RailAccountScope::Merchant(merchant_id),
        parse_registration,
        crate::fiat::FiatRouteState::add_gulf_registration,
        registration_json,
    )
}

/// Record that the caller's own bank merchant terms
/// for one rail are on file for his merchant account.
async fn record_merchant_bank_terms(
    State(state): St,
    UpdateAuth(claims): UpdateAuth,
    Json(body): Json<GulfBankTermsBody>,
) -> JsonResult {
    record_bank_terms_as(&state, &body, Some(claims.tenant_id.to_string()))
}

/// Build a merchant invoice instruction: the merchant's
/// own account if he registered one on that rail,
/// otherwise the operator's.
async fn merchant_gulf_instruction(
    State(state): St,
    CreateAuth(claims): CreateAuth,
    Json(body): Json<GulfInstructionBody>,
) -> JsonResult {
    gulf_instruction_as(&state, &body, Some(claims.tenant_id.to_string()))
}

super::rail_fee_gate::confirm_ops!(
    ops: CONFIRM_OPS,
    claim_body: GulfClaimBody,
    claim: gulf_claim,
    confirm: gulf_confirm,
    merchant_confirm: merchant_gulf_confirm,
    record: crate::fiat::gulf::GulfPaymentRecord,
    not_found: "gulf payment not found",
    render: payment_json,
    get_mut: crate::fiat::FiatRouteState::gulf_payment_mut,
    get: crate::fiat::FiatRouteState::gulf_payment,
);
