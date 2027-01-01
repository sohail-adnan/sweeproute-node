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
use crate::db::{FiatInvoiceRecord, FiatRailAccountRecord};
use crate::fiat::upi;
use crate::fiat::{FiatError, Money, SandboxTransaction};
use crate::rbac::{authorize_tenant, Action, Resource};
use uuid::Uuid;

mod egypt_rails;
mod europe_rails;
#[cfg(feature = "fiat-gmail")]
mod gmail_rails;
mod gulf_rails;
mod khqr_rails;
mod rail_fee_gate;
mod rails;
mod spei_rails;
mod upi_rails;

pub(super) fn mount_fiat_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    let router = router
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
        .route("/api/fiat/regions", axum::routing::get(regions))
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
        .route(
            "/api/fiat/emvco/info",
            axum::routing::get(rails::emvco_info),
        )
        .route(
            "/api/fiat/emvco/accounts",
            axum::routing::post(rails::register_emvco_account),
        )
        .route("/api/fiat/emvco/qr", axum::routing::post(rails::emvco_qr))
        .route(
            "/api/fiat/emvco/payments/{invoice_id}/claim",
            axum::routing::post(rails::emvco_claim),
        )
        .route(
            "/api/fiat/emvco/payments/{invoice_id}/confirm",
            axum::routing::post(rails::emvco_confirm),
        )
        .route(
            "/api/fiat/merchant/sepa/accounts",
            axum::routing::post(rails::register_merchant_sepa_account),
        )
        .route(
            "/api/fiat/merchant/sepa/qr",
            axum::routing::post(rails::merchant_sepa_qr),
        )
        .route(
            "/api/fiat/merchant/sepa/statements/match",
            axum::routing::post(rails::merchant_sepa_statement_match),
        )
        .route(
            "/api/fiat/merchant/emvco/accounts",
            axum::routing::post(rails::register_merchant_emvco_account),
        )
        .route("/api/fiat/fx/info", axum::routing::get(rails::fx_info))
        .route("/api/fiat/fx/fetch", axum::routing::post(rails::fx_fetch))
        .route(
            "/api/fiat/exchange/info",
            axum::routing::get(rails::exchange_info),
        )
        .route(
            "/api/fiat/exchange/convert",
            axum::routing::post(rails::exchange_convert),
        )
        .route(
            "/api/fiat/merchant/emvco/qr",
            axum::routing::post(rails::merchant_emvco_qr),
        )
        .route(
            "/api/fiat/merchant/emvco/payments/{invoice_id}/confirm",
            axum::routing::post(rails::merchant_emvco_confirm),
        );
    let router = upi_rails::mount_upi_rail_routes(router);
    let router = khqr_rails::mount_khqr_routes(router);
    let router = europe_rails::mount_europe_routes(router);
    let router = spei_rails::mount_spei_routes(router);
    let router = egypt_rails::mount_egypt_routes(router);
    let router = gulf_rails::mount_gulf_routes(router);
    #[cfg(feature = "fiat-gmail")]
    let router = gmail_rails::mount_gmail_routes(router);
    router
}

/// The fiat handlers' shared 400 answer for a plain
/// message, in the standard error body. (Before the
/// 2026-12-30 dedup pass, four rail handler files each
/// carried a private copy of this wrapper.)
pub(super) fn bad(message: String) -> (StatusCode, Json<Value>) {
    err(StatusCode::BAD_REQUEST, message)
}

pub(super) async fn gate(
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

/// Merchant-scope gate for the DB-backed rails: the merchant
/// routes act on the merchant's own bank money, so only the
/// merchant himself writes there. The operator's oversight is
/// read-only, through his tenant-scope list and get views.
/// The decision itself is Casbin's, in the project domain
/// (`crate::rbac::authorize_project_merchant_only`).
pub(super) async fn gate_project(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
    project_id: Uuid,
) -> Result<(), (StatusCode, Json<Value>)> {
    // Item K: the merchant-only rule lives in the RBAC module
    // (`authorize_project_merchant_only`), not in an inline role
    // check here — permissions only in Casbin/RBAC.
    if crate::rbac::authorize_project_merchant_only(
        &state.db,
        claims,
        Resource::Fiat,
        action,
        project_id,
    )
    .await
    {
        Ok(())
    } else {
        Err(err(
            StatusCode::FORBIDDEN,
            "merchant scope only: the operator manages merchant rails through his own tenant views"
                .to_string(),
        ))
    }
}

/// C42 region switch: refuse NEW instruction creation on a
/// region the signed config has switched off (or, before the
/// first signed config arrives, the local `FIAT_REGION_*`
/// fallback). Creation paths only: claims, confirms and
/// statement matches never consult this gate, so money
/// already moving always completes.
pub(super) fn region_gate(
    state: &NodeState,
    region: sweeproute_core::signedconfig::RailRegion,
) -> Result<(), (StatusCode, Json<Value>)> {
    let decision = state.signed_config.region_decision(region);
    if decision.enabled {
        Ok(())
    } else {
        Err(err(
            StatusCode::FORBIDDEN,
            format!(
                "the {} region is switched off (source: {}); new instructions are refused, payments already created still complete",
                region.wire(),
                decision.source.wire(),
            ),
        ))
    }
}

/// The operator's answer to "why is this region off": every
/// region's effective state and where the value came from.
pub(super) async fn regions(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let regions: Vec<Value> = sweeproute_core::signedconfig::RailRegion::ALL
        .iter()
        .map(|region| {
            let decision = state.signed_config.region_decision(*region);
            json!({
                "region": region.wire(),
                "enabled": decision.enabled,
                "source": decision.source.wire(),
            })
        })
        .collect();
    Ok(Json(json!({ "regions": regions })))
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

/// JSON view of one rail account (shared by the DB-backed
/// rail handlers in `upi_rails`).
pub(super) fn rail_account_json(account: &FiatRailAccountRecord) -> Value {
    json!({
        "id": account.id,
        "projectId": account.project_id,
        "accountScope": if account.project_id.is_some() { "merchant" } else { "operator" },
        "rail": account.rail,
        "vpa": account.vpa,
        "payeeName": account.payee_name,
        "verificationStatus": account.verification_status,
        "verificationMethod": account.verification_method,
        "verifiedBy": account.verified_by,
        "verifiedAt": account.verified_at.map(|t| t.to_string()),
        "createdAt": account.created_at.to_string(),
    })
}

/// The public, payer-facing invoice view. The confirmation
/// state text is part of the contract: it never calls a
/// payer-reported UTR a verification, and a `fee_owed`
/// invoice says plainly that its payment arrived but its
/// confirmation waits on the platform fee pull.
pub(super) fn invoice_json(invoice: &FiatInvoiceRecord, account: &FiatRailAccountRecord) -> Value {
    let payable = matches!(invoice.status.as_str(), "awaiting_payment" | "utr_reported");
    let payload = if payable && account.rail == "upi" {
        upi::build_upi_payload(
            &account.vpa,
            &account.payee_name,
            invoice.amount_fiat_minor,
            &invoice.txn_ref,
        )
        .ok()
    } else {
        None
    };
    let confirmation_state = match invoice.status.as_str() {
        "awaiting_payment" => {
            "Awaiting payment. No payment has been reported for this invoice yet."
        }
        "utr_reported" => {
            "The payer reported a UTR number. That is the payer's claim only; \
             the account owner has not confirmed receipt in his bank account yet."
        }
        "fee_owed" => {
            "The payment arrived in the account owner's bank account, but the \
             platform fee could not be collected yet, so this invoice is not \
             confirmed. Confirmation completes once the fee pull succeeds."
        }
        "operator_confirmed" => {
            if invoice.confirmation_method.as_deref() == Some("bank_alert_email") {
                "A bank alert match confirmed this invoice: a bank alert \
                 email passed sender authentication (SPF and DKIM) and its \
                 reference matched. An alert is not a bank statement."
            } else if invoice.confirmation_method.as_deref() == Some("merchant_manual_bank_app") {
                "The merchant confirmed receipt in his own bank account. \
                 This was a manual confirmation, recorded with actor and time."
            } else {
                "The operator confirmed receipt in his own bank account. \
                 This was a manual confirmation, recorded with actor and time."
            }
        }
        _ => "This invoice was cancelled by the account owner.",
    };
    json!({
        "id": invoice.id,
        "projectId": invoice.project_id,
        "accountScope": if invoice.project_id.is_some() { "merchant" } else { "operator" },
        "externalRef": invoice.external_ref,
        "rail": account.rail,
        "amountFiatMinor": invoice.amount_fiat_minor,
        "currency": invoice.currency,
        "amountUsdMicros": invoice.amount_usd_micros,
        "payeeName": account.payee_name,
        "payeeVpa": account.vpa,
        "txnRef": invoice.txn_ref,
        "status": invoice.status,
        "confirmationState": confirmation_state,
        "upiPayload": payload,
        "payerUtr": invoice.payer_utr,
        "confirmationMethod": invoice.confirmation_method,
        "confirmedBy": invoice.confirmed_by,
        "confirmedAt": invoice.confirmed_at.map(|t| t.to_string()),
        "createdAt": invoice.created_at.to_string(),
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
        "scope": account.scope().as_str(),
        "merchantId": account.scope().merchant_id(),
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
    region_gate(&state, sweeproute_core::signedconfig::RailRegion::Sepa)?;
    let mut guard = route_state(&state)?;
    let account = guard
        .sepa_account(&body.iban)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "sepa account not registered"))?;
    let chosen_scope = account.scope().clone();
    let chosen_iban = account.iban().to_string();
    let payload = crate::sepa_rail::build_epc_payload(account, body.amount_minor, &body.invoice_id)
        .map_err(|e| sepa_error(&e))?;
    let svg = crate::sepa_rail::payload_qr_svg(&payload).map_err(|e| sepa_error(&e))?;
    let reference =
        crate::sepa_rail::rf_reference_for_invoice(&body.invoice_id).map_err(|e| sepa_error(&e))?;
    guard.record_invoice_rail_account(
        &body.invoice_id,
        crate::fiat::RailInvoiceAccount {
            rail: "sepa".to_string(),
            scope: chosen_scope,
            account_id: chosen_iban,
            merchant_id: None,
        },
    );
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
    merchant_id: Option<String>,
    fx_rate_ref: Option<String>,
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
    let kind = parse_statement_kind(&body.kind)?;
    run_sepa_match(&state, &claims, &body, kind, None).await
}

/// Parse the camt kind wire name shared by both scopes.
fn parse_statement_kind(
    raw: &str,
) -> Result<crate::sepa_rail::StatementKind, (StatusCode, Json<Value>)> {
    match raw {
        "camt053" => Ok(crate::sepa_rail::StatementKind::Camt053),
        "camt052" => Ok(crate::sepa_rail::StatementKind::Camt052),
        _ => Err(err(
            StatusCode::BAD_REQUEST,
            "kind must be camt053 or camt052",
        )),
    }
}

/// Shared statement-match execution for the operator route and
/// the merchant route. `forced_merchant_id` (merchant route)
/// overrides every expectation's merchant id with the
/// caller's tenant id, so a merchant can only confirm his own
/// invoices.
///
/// Every matched entry passes the shared fee gate before it
/// may be reported as confirmed (see `rail_fee_gate`): a
/// match whose fee pull cannot be recorded is NOT confirmed
/// — it is reported in `feeOwed` and in the review queue,
/// and re-importing the statement after the fee wallet is
/// funded confirms it then, with exactly one pull (the
/// ledger dedupes by invoice id).
pub(super) async fn run_sepa_match(
    state: &NodeState,
    claims: &SessionClaims,
    body: &SepaMatchBody,
    kind: crate::sepa_rail::StatementKind,
    forced_merchant_id: Option<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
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
            merchant_id: forced_merchant_id
                .clone()
                .or_else(|| item.merchant_id.clone()),
            fx_rate_ref: item.fx_rate_ref.clone(),
        });
    }
    let outcomes = crate::sepa_rail::match_entries(&entries, &expectations);
    let mut confirmed: Vec<Value> = Vec::new();
    let mut fee_owed: Vec<Value> = Vec::new();
    let mut review: Vec<Value> = Vec::new();
    for outcome in &outcomes {
        match outcome {
            crate::sepa_rail::MatchOutcome::Confirmed {
                invoice_id,
                merchant_id,
                amount_minor,
                currency,
                fx_rate_ref,
                confirmation_source,
            } => {
                let snapshot = {
                    let mut guard = route_state(state)?;
                    let fx_rate = fx_rate_ref
                        .as_deref()
                        .and_then(|rate_ref| guard.fx_store().get(rate_ref).cloned());
                    rail_fee_gate::RailPaymentSnapshot {
                        rail: "sepa".to_string(),
                        invoice_id: invoice_id.clone(),
                        merchant_id: merchant_id.clone(),
                        amount_minor: Some(*amount_minor),
                        currency: currency.to_string(),
                        fraction_digits: 2,
                        fx_rate,
                    }
                };
                match rail_fee_gate::gate(state, claims.tenant_id, &claims.email, &snapshot).await {
                    Ok(pull) => confirmed.push(json!({
                        "invoiceId": invoice_id,
                        "merchantId": merchant_id,
                        "amountMinor": amount_minor,
                        "currency": currency,
                        "fxRateRef": fx_rate_ref,
                        "confirmationSource": confirmation_source,
                        "feePull": pull,
                    })),
                    Err(reason) => {
                        // The statement match has no parked
                        // record of its own, so the refused
                        // confirmation audits here, once per
                        // refused match.
                        rail_fee_gate::audit_fee_owed(
                            state,
                            claims.tenant_id,
                            &claims.email,
                            &snapshot,
                            &reason,
                        )
                        .await;
                        fee_owed.push(json!({
                            "invoiceId": invoice_id,
                            "merchantId": merchant_id,
                            "amountMinor": amount_minor,
                            "currency": currency,
                            "reason": reason,
                        }));
                        review.push(json!({
                            "reason": format!(
                                "fee_owed: the statement matched invoice {invoice_id}, but its platform fee pull could not be recorded ({reason}); the payment is not confirmed until the pull succeeds"
                            ),
                        }));
                    }
                }
            }
            crate::sepa_rail::MatchOutcome::Review { reason } => {
                review.push(json!({ "reason": reason }));
            }
        }
    }
    Ok(Json(json!({
        "confirmed": confirmed,
        "reviewQueue": review,
        "feeOwed": fee_owed,
    })))
}
