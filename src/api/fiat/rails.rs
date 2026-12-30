//! Native-rail HTTP handlers for the EMVCo rails and for the
//! merchant scope of both rails (feature `fiat`, off by
//! default). Split out of `super` (the fiat API module) for
//! the 800-line file cap; the sandbox, webhook and operator
//! SEPA handlers stay in `super`, whose helpers (`gate`,
//! `route_state`, error mappers and shared body types) this
//! module reuses.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::session::{err, require_auth};
use super::super::NodeState;
use super::{gate, region_gate, route_state, RegisterSepaAccountBody, SepaMatchBody, SepaQrBody};
use crate::rbac::Action;

// ── EMVCo native rails (src/emvco_rails.rs) ─────────────────────────
//
// One shared TLV module for PromptPay, VietQR, PayNow/SGQR,
// DuitNow QR, QR Ph and QRIS. The fee-reality labels are exposed
// verbatim from the boundary module: QRIS, DuitNow QR and QR Ph
// are NOT free and the API says so. Confirmation states match
// UPI: a payer reference is a claim (never proof), and only the
// operator confirms, from his own bank app.

fn emvco_error(error: &crate::emvco_rails::EmvcoError) -> (StatusCode, Json<Value>) {
    err(StatusCode::BAD_REQUEST, error.to_string())
}

/// C42: the EMVCo rail's switch region, one per scheme.
fn emvco_region(
    rail: crate::emvco_rails::EmvcoRail,
) -> sweeproute_core::signedconfig::RailRegion {
    use crate::emvco_rails::EmvcoRail;
    use sweeproute_core::signedconfig::RailRegion;
    match rail {
        EmvcoRail::PromptPay => RailRegion::PromptPay,
        EmvcoRail::VietQr => RailRegion::VietQr,
        EmvcoRail::PayNow => RailRegion::PayNow,
        EmvcoRail::DuitNow => RailRegion::DuitNow,
        EmvcoRail::QrPh => RailRegion::QrPh,
        EmvcoRail::Qris => RailRegion::Qris,
    }
}

fn emvco_payment_json(invoice_id: &str, record: &crate::fiat::EmvcoPaymentRecord) -> Value {
    json!({
        "invoiceId": invoice_id,
        "rail": record.rail.as_str(),
        "merchantId": record.merchant_id,
        "accountScope": record.account_scope.as_str(),
        "amountMinor": record.amount_minor,
        "currency": record.currency,
        "fxRateRef": record.fx_rate_ref,
        "state": record.state.as_str(),
        "confirmationSource": record.state.source_label(),
    })
}

/// Per-rail fee reality, verbatim from the rails report, plus
/// the two confirmation-source labels these rails use.
pub(super) async fn emvco_info(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let rails: Vec<Value> = crate::emvco_rails::EmvcoRail::all()
        .iter()
        .map(|rail| json!({ "rail": rail.as_str(), "feeReality": rail.fee_reality() }))
        .collect();
    Ok(Json(json!({
        "rails": rails,
        "claimSource": crate::emvco_rails::CONFIRMATION_SOURCE_PAYER_CLAIM,
        "confirmationSource": crate::emvco_rails::CONFIRMATION_SOURCE_OPERATOR,
        "automaticConfirmation": false,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterEmvcoBody {
    rail: String,
    account_id: String,
}

/// Register an operator identifier on one EMVCo rail. For
/// acquirer-ID rails (DuitNow, QR Ph, QRIS) this records an ID
/// the operator already holds; it issues nothing.
pub(super) async fn register_emvco_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterEmvcoBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let rail = crate::emvco_rails::EmvcoRail::from_wire(&body.rail).map_err(|e| emvco_error(&e))?;
    let mut guard = route_state(&state)?;
    let registration = guard
        .register_emvco(rail, &body.account_id)
        .map_err(|e| emvco_error(&e))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "rail": registration.rail().as_str(),
            "accountId": registration.account_id(),
            "verification": registration.verification().as_str(),
            "feeReality": registration.rail().fee_reality(),
        })),
    ))
}

fn emvco_payment_from_body(
    body: &EmvcoQrBody,
    rail: crate::emvco_rails::EmvcoRail,
    account_id: String,
) -> crate::emvco_rails::EmvcoPayment {
    crate::emvco_rails::EmvcoPayment {
        rail,
        account_id,
        bank_bin: body.bank_bin.clone(),
        merchant_name: body.merchant_name.clone(),
        merchant_city: body.merchant_city.clone(),
        amount_minor: body.amount_minor,
        reference: body.invoice_id.clone(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EmvcoQrBody {
    rail: String,
    invoice_id: String,
    merchant_name: String,
    merchant_city: String,
    amount_minor: Option<i64>,
    bank_bin: Option<String>,
    fx_rate_ref: Option<String>,
}

/// Build the EMVCo payload and QR SVG for one invoice against
/// the operator's registered identifier on that rail.
pub(super) async fn emvco_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<EmvcoQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let rail = crate::emvco_rails::EmvcoRail::from_wire(&body.rail).map_err(|e| emvco_error(&e))?;
    region_gate(&state, emvco_region(rail))?;
    let mut guard = route_state(&state)?;
    let account_id = guard
        .emvco_registration(rail)
        .map(|registration| registration.account_id().to_string())
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "emvco account not registered"))?;
    let payment = emvco_payment_from_body(&body, rail, account_id);
    let payload = crate::emvco_rails::build_payload(&payment).map_err(|e| emvco_error(&e))?;
    let svg = crate::sepa_rail::payload_qr_svg(&payload).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            crate::sepa_rail::SepaError::Qr(e.to_string()).to_string(),
        )
    })?;
    guard.start_emvco_payment(
        &body.invoice_id,
        rail,
        None,
        crate::sepa_rail::RailAccountScope::Operator,
        body.amount_minor,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(json!({
        "rail": rail.as_str(),
        "payload": payload,
        "qrSvg": svg,
        "feeReality": rail.fee_reality(),
        "state": "awaiting",
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EmvcoClaimBody {
    payer_reference: String,
}

/// Record a payer-submitted reference. The response state is
/// `claimed` with the claim label — never `confirmed`.
pub(super) async fn emvco_claim(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
    Json(body): Json<EmvcoClaimBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    let record = guard
        .emvco_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "emvco payment not found"))?;
    record
        .state
        .submit_payer_reference(&body.payer_reference)
        .map_err(|e| emvco_error(&e))?;
    let record = guard
        .emvco_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "emvco payment not found"))?;
    Ok(Json(emvco_payment_json(&invoice_id, record)))
}

/// Confirm a payment as the operator, from the operator's own
/// bank app or statement. This is the only route that can put
/// an EMVCo payment into the `confirmed` state.
pub(super) async fn emvco_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    let record = guard
        .emvco_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "emvco payment not found"))?;
    if record.account_scope.merchant_id().is_some() {
        return Err(err(
            StatusCode::FORBIDDEN,
            "merchant-scope payment: the merchant confirms, not the operator",
        ));
    }
    record
        .state
        .confirm_by_operator()
        .map_err(|e| emvco_error(&e))?;
    let record = guard
        .emvco_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "emvco payment not found"))?;
    Ok(Json(emvco_payment_json(&invoice_id, record)))
}

// ── EMVCo merchant scope ────────────────────────────────────────────
//
// A merchant registers his OWN EMVCo identity per rail, keyed
// by his tenant id from the session claims (never a body
// field), so a merchant can only register and use his own
// identities. A merchant invoice pays the merchant's own
// account when he registered one for the rail, otherwise the
// operator's; the chosen account's scope is recorded on the
// payment record. For a merchant-scope account the MERCHANT
// confirms — the operator confirm route refuses those.

/// Register the caller's own merchant EMVCo identity.
pub(super) async fn register_merchant_emvco_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterEmvcoBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let rail = crate::emvco_rails::EmvcoRail::from_wire(&body.rail).map_err(|e| emvco_error(&e))?;
    let merchant_id = claims.tenant_id.to_string();
    let scope = crate::sepa_rail::RailAccountScope::Merchant(merchant_id);
    let mut guard = route_state(&state)?;
    let registration = guard
        .register_emvco_scoped(rail, &body.account_id, scope)
        .map_err(|e| emvco_error(&e))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "rail": registration.rail().as_str(),
            "accountId": registration.account_id(),
            "scope": registration.scope().as_str(),
            "merchantId": registration.scope().merchant_id(),
            "verification": registration.verification().as_str(),
            "feeReality": registration.rail().fee_reality(),
        })),
    ))
}

/// Build a merchant invoice payload: the merchant's own rail
/// account if he registered one, otherwise the operator's.
/// The chosen scope is recorded on the payment record.
pub(super) async fn merchant_emvco_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<EmvcoQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let rail = crate::emvco_rails::EmvcoRail::from_wire(&body.rail).map_err(|e| emvco_error(&e))?;
    region_gate(&state, emvco_region(rail))?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let (account_id, account_scope) = {
        let chosen = crate::emvco_rails::select_registration(
            guard.emvco_registrations(),
            rail,
            Some(&merchant_id),
        )
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no emvco account for this rail"))?;
        (chosen.account_id().to_string(), chosen.scope().clone())
    };
    let payment = emvco_payment_from_body(&body, rail, account_id);
    let payload = crate::emvco_rails::build_payload(&payment).map_err(|e| emvco_error(&e))?;
    let svg = crate::sepa_rail::payload_qr_svg(&payload).map_err(|e| {
        err(
            StatusCode::BAD_REQUEST,
            crate::sepa_rail::SepaError::Qr(e.to_string()).to_string(),
        )
    })?;
    guard.start_emvco_payment(
        &body.invoice_id,
        rail,
        Some(merchant_id),
        account_scope.clone(),
        body.amount_minor,
        body.fx_rate_ref.clone(),
    );
    Ok(Json(json!({
        "rail": rail.as_str(),
        "payload": payload,
        "qrSvg": svg,
        "feeReality": rail.fee_reality(),
        "accountScope": account_scope.as_str(),
        "state": "awaiting",
    })))
}

/// Confirm a merchant-scope payment as the merchant himself.
/// The payment's account must be merchant-scope and must
/// belong to the caller's tenant; operator-scope payments are
/// refused here (the operator confirms those).
pub(super) async fn merchant_emvco_confirm(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(invoice_id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let record = guard
        .emvco_payment_mut(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "emvco payment not found"))?;
    if record.account_scope.merchant_id() != Some(merchant_id.as_str()) {
        return Err(err(
            StatusCode::FORBIDDEN,
            "not the merchant's own rail payment",
        ));
    }
    record
        .state
        .confirm_by_account_owner(Some(merchant_id))
        .map_err(|e| emvco_error(&e))?;
    let record = guard
        .emvco_payment(&invoice_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "emvco payment not found"))?;
    Ok(Json(emvco_payment_json(&invoice_id, record)))
}

// ── SEPA merchant scope ─────────────────────────────────────────────
//
// A merchant registers his OWN IBAN, keyed by his tenant id
// from the session claims (never a body field). A merchant
// invoice pays the merchant's own IBAN when he registered one,
// otherwise the operator's; the chosen account is recorded on
// the invoice. The merchant's own statement match is forced to
// his merchant id, and its confirmations carry merchant id +
// invoice id + amount + currency + the stored FX rate
// reference for the operator fee pull. Verification states are
// the same honest states at this scope: a fresh registration
// is `unverified`.

/// Register the caller's own merchant IBAN.
pub(super) async fn register_merchant_sepa_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterSepaAccountBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let merchant_id = claims.tenant_id.to_string();
    let scope = crate::sepa_rail::RailAccountScope::Merchant(merchant_id);
    let mut guard = route_state(&state)?;
    let account = guard
        .register_sepa_account_scoped(&body.iban, &body.holder_name, body.bic.as_deref(), scope)
        .map_err(|e| super::sepa_error(&e))?;
    Ok((StatusCode::CREATED, Json(super::sepa_account_json(account))))
}

/// Build a merchant invoice EPC payload: the merchant's own
/// IBAN if registered, otherwise the operator's. The chosen
/// account is recorded on the invoice.
pub(super) async fn merchant_sepa_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<SepaQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Sepa)?;
    let merchant_id = claims.tenant_id.to_string();
    let mut guard = route_state(&state)?;
    let (payload, chosen) = {
        let account =
            crate::sepa_rail::select_sepa_account(guard.sepa_accounts(), Some(&merchant_id))
                .ok_or_else(|| err(StatusCode::NOT_FOUND, "no sepa account for this invoice"))?;
        let payload =
            crate::sepa_rail::build_epc_payload(account, body.amount_minor, &body.invoice_id)
                .map_err(|e| super::sepa_error(&e))?;
        let chosen = crate::fiat::RailInvoiceAccount {
            rail: "sepa".to_string(),
            scope: account.scope().clone(),
            account_id: account.iban().to_string(),
            merchant_id: Some(merchant_id.clone()),
        };
        (payload, chosen)
    };
    let svg = crate::sepa_rail::payload_qr_svg(&payload).map_err(|e| super::sepa_error(&e))?;
    let reference = crate::sepa_rail::rf_reference_for_invoice(&body.invoice_id)
        .map_err(|e| super::sepa_error(&e))?;
    let account_scope = chosen.scope.as_str();
    guard.record_invoice_rail_account(&body.invoice_id, chosen);
    Ok(Json(json!({
        "rail": "sepa",
        "payload": payload,
        "qrSvg": svg,
        "structuredReference": reference,
        "accountScope": account_scope,
        "feeReality": crate::sepa_rail::SEPA_FEE_REALITY,
    })))
}

/// Match the merchant's own bank statement. Expectations are
/// forced to the caller's merchant id, so a merchant can only
/// confirm his own invoices this way; the auto-confirmation
/// source label is still exactly "bank statement match".
pub(super) async fn merchant_sepa_statement_match(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<SepaMatchBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let kind = super::parse_statement_kind(&body.kind)?;
    super::run_sepa_match(&body, kind, Some(claims.tenant_id.to_string()))
}

// ── FX quotes (src/fx_quotes.rs) ────────────────────────────────────
//
// Operator-level only. Both providers are free and keyless;
// the ECB attribution is exposed verbatim. A fetched batch is
// stored in the node's FX store and the response names each
// rate by its stored reference (provider:rate_date:BASE/QUOTE)
// — the same reference invoice and confirmation records carry,
// so a fee pull is computed at the stored rate. `rateDate` in
// the response is the provider's date from the payload;
// `fetchedAt` is the fetch clock. They are never merged.

/// Provider list with attributions.
pub(super) async fn fx_info(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    Ok(Json(json!({
        "providers": [
            { "name": "ecb", "attribution": crate::fx_quotes::ECB_ATTRIBUTION, "keyRequired": false },
            { "name": "frankfurter", "attribution": crate::fx_quotes::FRANKFURTER_ATTRIBUTION, "keyRequired": false },
        ],
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FxFetchBody {
    provider: String,
    base: String,
}

/// Fetch one provider's daily rates and store them.
pub(super) async fn fx_fetch(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<FxFetchBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let provider = crate::fx_quotes::provider_by_name(&body.provider)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "fx http client unavailable",
            )
        })?;
    let rates = crate::fx_quotes::fetch_rates(&client, provider.as_ref(), &body.base)
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let stored: Vec<Value> = rates
        .iter()
        .map(|rate| {
            json!({
                "rateRef": rate.rate_ref(),
                "provider": rate.provider,
                "base": rate.base_currency,
                "quote": rate.quote_currency,
                "rate": rate.rate.to_string(),
                "rateDate": rate.rate_date,
                "fetchedAt": rate.fetched_at_unix,
            })
        })
        .collect();
    let mut guard = route_state(&state)?;
    guard.fx_store().store(rates);
    Ok(Json(json!({ "stored": stored })))
}

// ── Exchange conversion (src/exchange_conversion.rs) ────────────────
//
// The adapter exists and is fixture-proven, but no exchange
// client is configured in the node: the live-sandbox leg is
// parked (see the module docs) because every global exchange
// sandbox requires an account signup and KYC first. These
// routes say exactly that instead of pretending to convert.

/// Exchange conversion status, with the parked reason verbatim.
pub(super) async fn exchange_info(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    Ok(Json(json!({
        "environments": ["sandbox", "test-fixtures"],
        "liveEnvironment": false,
        "liveSandbox": crate::exchange_conversion::LIVE_SANDBOX_PARKED_REASON,
        "clientConfigured": false,
    })))
}

/// Conversion attempts are refused until a client is
/// configured through the parked leg's missing step.
pub(super) async fn exchange_convert(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    Err(err(
        StatusCode::SERVICE_UNAVAILABLE,
        crate::exchange_conversion::LIVE_SANDBOX_PARKED_REASON,
    ))
}
