//! MVP2 fiat HTTP handlers (feature `fiat`, off by
//! default).
//!
//! Wiring for the merged fiat boundary in `crate::fiat`
//! (PR 217). Rules kept from the boundary:
//! - Operator-level only: every sandbox route is
//!   Casbin-gated (`crate::rbac`, resource `fiat`) in the
//!   tenant domain, so only root / `operator_admin`
//!   policies pass. The cloud control plane never touches
//!   fiat; these routes exist only on the operator node.
//! - The sandbox ledger is honest: a collection starts as
//!   `pending`, the only terminal sandbox outcome is a
//!   recorded `simulated_failure`, and an unknown id is a
//!   404. There is no completed state in `SandboxStatus`
//!   and this file adds none: a sandbox status is never a
//!   real settlement.
//! - The webhook route is called by the provider, not by
//!   a session: it is gated by `verify_fiat_webhook`
//!   (HMAC-SHA256, fail-closed on placeholder secrets)
//!   over the raw body, returns 503 while no webhook
//!   secret is configured, and 401 on a bad signature. A
//!   verified `collection.failed` event records a
//!   simulated failure; any other event type is refused.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::session::{err, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::fiat::{FiatError, Money, SandboxTransaction};
use crate::rbac::{authorize_tenant, Action, Resource};

pub(super) fn mount_fiat_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/fiat/sandbox/quote",
            axum::routing::post(sandbox_quote),
        )
        .route(
            "/api/fiat/sandbox/collections",
            axum::routing::post(create_collection),
        )
        .route(
            "/api/fiat/sandbox/collections/{id}",
            axum::routing::get(get_collection),
        )
        .route(
            "/api/fiat/sandbox/collections/{id}/simulate-failure",
            axum::routing::post(simulate_failure),
        )
        .route("/api/fiat/webhook", axum::routing::post(receive_webhook))
        .route("/api/fiat/sepa/info", axum::routing::get(sepa_info))
        .route(
            "/api/fiat/sepa/accounts",
            axum::routing::post(register_sepa_account),
        )
        .route(
            "/api/fiat/sepa/accounts/{iban}/verify",
            axum::routing::post(verify_sepa_account),
        )
        .route("/api/fiat/sepa/qr", axum::routing::post(sepa_qr))
        .route(
            "/api/fiat/sepa/statements/match",
            axum::routing::post(sepa_statement_match),
        )
        .route("/api/fiat/emvco/info", axum::routing::get(emvco_info))
        .route(
            "/api/fiat/emvco/accounts",
            axum::routing::post(register_emvco_account),
        )
        .route("/api/fiat/emvco/qr", axum::routing::post(emvco_qr))
        .route(
            "/api/fiat/emvco/payments/{invoice_id}/claim",
            axum::routing::post(emvco_claim),
        )
        .route(
            "/api/fiat/emvco/payments/{invoice_id}/confirm",
            axum::routing::post(emvco_confirm),
        )
        .route(
            "/api/fiat/merchant/emvco/accounts",
            axum::routing::post(register_merchant_emvco_account),
        )
        .route(
            "/api/fiat/merchant/emvco/qr",
            axum::routing::post(merchant_emvco_qr),
        )
        .route(
            "/api/fiat/merchant/emvco/payments/{invoice_id}/confirm",
            axum::routing::post(merchant_emvco_confirm),
        )
}

async fn gate(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
) -> Result<(), (StatusCode, Json<Value>)> {
    if authorize_tenant(&state.db, claims, Resource::Fiat, action).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

fn route_state(
    state: &NodeState,
) -> Result<std::sync::MutexGuard<'_, crate::fiat::FiatRouteState>, (StatusCode, Json<Value>)> {
    state.fiat.lock().map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "fiat route state unavailable",
        )
    })
}

fn fiat_error(error: &FiatError) -> (StatusCode, Json<Value>) {
    let status = match error {
        FiatError::InvalidAmount(_) | FiatError::Overflow => StatusCode::BAD_REQUEST,
        FiatError::FeeExceedsAmount => StatusCode::UNPROCESSABLE_ENTITY,
        FiatError::NotFound(_) => StatusCode::NOT_FOUND,
    };
    err(status, error.to_string())
}

fn transaction_json(transaction: &SandboxTransaction) -> Value {
    json!({
        "id": transaction.id,
        "amountMinor": transaction.amount.amount_minor,
        "currency": transaction.amount.currency,
        "status": transaction.status.as_str(),
        "sandbox": true,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct MoneyBody {
    amount_minor: i64,
    currency: String,
}

pub(super) async fn sandbox_quote(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<MoneyBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let amount = Money {
        amount_minor: body.amount_minor,
        currency: body.currency,
    };
    let quote = route_state(&state)?
        .ledger()
        .quote(&amount)
        .map_err(|e| fiat_error(&e))?;
    Ok(Json(json!({
        "amountMinor": quote.amount.amount_minor,
        "currency": quote.amount.currency,
        "feeMinor": quote.fee.amount_minor,
        "sandbox": quote.sandbox,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateCollectionBody {
    id: String,
    amount_minor: i64,
    currency: String,
}

/// Record a sandbox collection as `pending`, priced with
/// the sandbox ledger's own quote so the fee can never
/// exceed the amount.
pub(super) async fn create_collection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreateCollectionBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let amount = Money {
        amount_minor: body.amount_minor,
        currency: body.currency,
    };
    let mut guard = route_state(&state)?;
    let quote = guard.ledger().quote(&amount).map_err(|e| fiat_error(&e))?;
    let transaction = guard
        .ledger()
        .initiate_collection(&body.id, &amount, &quote.fee)
        .map_err(|e| fiat_error(&e))?;
    Ok((StatusCode::CREATED, Json(transaction_json(&transaction))))
}

pub(super) async fn get_collection(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let transaction = route_state(&state)?
        .ledger()
        .status(&id)
        .map_err(|e| fiat_error(&e))?;
    Ok(Json(transaction_json(&transaction)))
}

/// Record the only terminal sandbox outcome. This is a
/// simulation control for the operator, not a settlement.
pub(super) async fn simulate_failure(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    guard
        .ledger()
        .record_simulated_failure(&id)
        .map_err(|e| fiat_error(&e))?;
    let transaction = guard.ledger().status(&id).map_err(|e| fiat_error(&e))?;
    Ok(Json(transaction_json(&transaction)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WebhookBody {
    id: String,
    event_type: String,
}

/// Provider webhook. The `x-fiat-signature` header must be
/// `sha256=<hex HMAC-SHA256 of the raw body>` under the
/// operator's configured secret; verification runs on the
/// raw bytes before any JSON parsing or state change.
pub(super) async fn receive_webhook(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let signature = headers
        .get("x-fiat-signature")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let mut guard = route_state(&state)?;
    if !guard.webhook_configured() {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "fiat webhook secret is not configured",
        ));
    }
    if !guard.check_webhook_signature(&body, &signature) {
        return Err(err(StatusCode::UNAUTHORIZED, "invalid webhook signature"));
    }
    let parsed: WebhookBody = serde_json::from_slice(&body)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid webhook payload"))?;
    if parsed.event_type != "collection.failed" {
        return Err(err(StatusCode::BAD_REQUEST, "unknown fiat event type"));
    }
    guard
        .ledger()
        .record_simulated_failure(&parsed.id)
        .map_err(|e| fiat_error(&e))?;
    let transaction = guard
        .ledger()
        .status(&parsed.id)
        .map_err(|e| fiat_error(&e))?;
    Ok(Json(transaction_json(&transaction)))
}

// ── SEPA native rail (src/sepa_rail.rs) ─────────────────────────────
//
// Operator-level only, same Casbin `fiat` gate as the sandbox
// routes. The fee-reality label and the one automatic
// confirmation source ("bank statement match") are exposed
// verbatim from the boundary module so the API can never drift
// into a stronger claim than the code makes.

fn sepa_error(error: &crate::sepa_rail::SepaError) -> (StatusCode, Json<Value>) {
    err(StatusCode::BAD_REQUEST, error.to_string())
}

fn sepa_account_json(account: &crate::sepa_rail::OperatorBankAccount) -> Value {
    json!({
        "iban": account.iban(),
        "holderName": account.holder_name(),
        "bic": account.bic(),
        "verification": account.verification().as_str(),
    })
}

/// Rail facts for the operator: the fee reality exactly as the
/// rails report states it, and the only automatic confirmation
/// source this rail has.
pub(super) async fn sepa_info(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    Ok(Json(json!({
        "rail": "sepa",
        "feeReality": crate::sepa_rail::SEPA_FEE_REALITY,
        "automaticConfirmationSource": crate::sepa_rail::CONFIRMATION_SOURCE_BANK_STATEMENT_MATCH,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterSepaAccountBody {
    iban: String,
    holder_name: String,
    bic: Option<String>,
}

/// Register an operator IBAN. The response always shows
/// `verification: "unverified"` for a fresh registration.
pub(super) async fn register_sepa_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterSepaAccountBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let mut guard = route_state(&state)?;
    let account = guard
        .register_sepa_account(&body.iban, &body.holder_name, body.bic.as_deref())
        .map_err(|e| sepa_error(&e))?;
    Ok((StatusCode::CREATED, Json(sepa_account_json(account))))
}

/// Record the operator's own attestation that the holder name
/// matches the bank record. The node does not verify accounts.
pub(super) async fn verify_sepa_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(iban): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let mut guard = route_state(&state)?;
    if !guard.verify_sepa_account(&iban) {
        return Err(err(StatusCode::NOT_FOUND, "sepa account not registered"));
    }
    let account = guard
        .sepa_account(&iban)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "sepa account not registered"))?;
    Ok(Json(sepa_account_json(account)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SepaQrBody {
    iban: String,
    amount_minor: i64,
    invoice_id: String,
}

/// Build the EPC069-12 payload and its QR SVG for one invoice.
pub(super) async fn sepa_qr(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<SepaQrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let guard = route_state(&state)?;
    let account = guard
        .sepa_account(&body.iban)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "sepa account not registered"))?;
    let payload = crate::sepa_rail::build_epc_payload(account, body.amount_minor, &body.invoice_id)
        .map_err(|e| sepa_error(&e))?;
    let svg = crate::sepa_rail::payload_qr_svg(&payload).map_err(|e| sepa_error(&e))?;
    let reference =
        crate::sepa_rail::rf_reference_for_invoice(&body.invoice_id).map_err(|e| sepa_error(&e))?;
    Ok(Json(json!({
        "rail": "sepa",
        "payload": payload,
        "qrSvg": svg,
        "structuredReference": reference,
        "feeReality": crate::sepa_rail::SEPA_FEE_REALITY,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SepaExpectationBody {
    invoice_id: String,
    amount_minor: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SepaMatchBody {
    xml: String,
    kind: String,
    expectations: Vec<SepaExpectationBody>,
}

/// Import a camt.053/camt.052 statement and match it. Only a
/// full reference+amount match confirms, and its
/// `confirmationSource` is exactly "bank statement match";
/// every other entry is returned in the review queue.
pub(super) async fn sepa_statement_match(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<SepaMatchBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let kind = match body.kind.as_str() {
        "camt053" => crate::sepa_rail::StatementKind::Camt053,
        "camt052" => crate::sepa_rail::StatementKind::Camt052,
        _ => {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "kind must be camt053 or camt052",
            ))
        }
    };
    let entries =
        crate::sepa_rail::import_statement(&body.xml, kind).map_err(|e| sepa_error(&e))?;
    let mut expectations = Vec::new();
    for item in &body.expectations {
        let rf_reference = crate::sepa_rail::rf_reference_for_invoice(&item.invoice_id)
            .map_err(|e| sepa_error(&e))?;
        expectations.push(crate::sepa_rail::SepaInvoiceExpectation {
            invoice_id: item.invoice_id.clone(),
            rf_reference,
            amount_minor: item.amount_minor,
        });
    }
    let outcomes = crate::sepa_rail::match_entries(&entries, &expectations);
    let confirmed: Vec<Value> = outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            crate::sepa_rail::MatchOutcome::Confirmed {
                invoice_id,
                confirmation_source,
            } => Some(json!({
                "invoiceId": invoice_id,
                "confirmationSource": confirmation_source,
            })),
            crate::sepa_rail::MatchOutcome::Review { .. } => None,
        })
        .collect();
    let review: Vec<Value> = outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            crate::sepa_rail::MatchOutcome::Review { reason } => Some(json!({ "reason": reason })),
            crate::sepa_rail::MatchOutcome::Confirmed { .. } => None,
        })
        .collect();
    Ok(Json(
        json!({ "confirmed": confirmed, "reviewQueue": review }),
    ))
}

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

fn emvco_payment_json(invoice_id: &str, record: &crate::fiat::EmvcoPaymentRecord) -> Value {
    json!({
        "invoiceId": invoice_id,
        "rail": record.rail.as_str(),
        "merchantId": record.merchant_id,
        "accountScope": record.account_scope.as_str(),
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
