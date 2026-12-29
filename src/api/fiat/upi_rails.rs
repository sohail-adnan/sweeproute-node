//! Native UPI rail HTTP handlers (feature `fiat`): rail
//! accounts, fiat invoices and the public checkout, in the
//! operator scope and in each merchant's project scope.
//! The design rules live in the parent module's documentation.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::Response,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::super::session::{err, require_auth};
use super::super::NodeState;
use super::{gate, gate_project};
use crate::auth::SessionClaims;
use crate::db::{FiatInvoiceRecord, FiatRailAccountRecord};
use crate::fiat::upi;
use crate::rbac::Action;

pub(super) fn mount_upi_rail_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/fiat/rail-accounts",
            axum::routing::post(create_rail_account).get(list_rail_accounts),
        )
        .route(
            "/api/fiat/rail-accounts/{id}/attest",
            axum::routing::post(attest_rail_account),
        )
        .route(
            "/api/fiat/invoices",
            axum::routing::post(create_invoice).get(list_invoices),
        )
        .route("/api/fiat/invoices/{id}", axum::routing::get(get_invoice))
        .route(
            "/api/fiat/invoices/{id}/confirm",
            axum::routing::post(confirm_invoice),
        )
        .route(
            "/api/fiat/invoices/{id}/cancel",
            axum::routing::post(cancel_invoice),
        )
        .route(
            "/api/projects/{projectId}/fiat/rail-accounts",
            axum::routing::post(create_merchant_rail_account).get(list_merchant_rail_accounts),
        )
        .route(
            "/api/projects/{projectId}/fiat/rail-accounts/{id}/attest",
            axum::routing::post(attest_merchant_rail_account),
        )
        .route(
            "/api/projects/{projectId}/fiat/invoices",
            axum::routing::post(create_merchant_invoice).get(list_merchant_invoices),
        )
        .route(
            "/api/projects/{projectId}/fiat/invoices/{id}",
            axum::routing::get(get_merchant_invoice),
        )
        .route(
            "/api/projects/{projectId}/fiat/invoices/{id}/confirm",
            axum::routing::post(confirm_merchant_invoice),
        )
        .route(
            "/api/projects/{projectId}/fiat/invoices/{id}/cancel",
            axum::routing::post(cancel_merchant_invoice),
        )
        .route(
            "/api/fiat/checkout/{id}",
            axum::routing::get(public_checkout),
        )
        .route(
            "/api/fiat/checkout/{id}/qr.svg",
            axum::routing::get(public_checkout_qr),
        )
        .route(
            "/api/fiat/checkout/{id}/utr",
            axum::routing::post(submit_utr),
        )
}

// ------------------------------------------------------------------
// Native UPI rail: rail accounts, fiat invoices, public checkout.
// ------------------------------------------------------------------

fn rail_account_json(account: &FiatRailAccountRecord) -> Value {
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
/// payer-reported UTR a verification.
fn invoice_json(invoice: &FiatInvoiceRecord, account: &FiatRailAccountRecord) -> Value {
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
        "operator_confirmed" => {
            if invoice.confirmation_method.as_deref() == Some("merchant_manual_bank_app") {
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

fn db_err(error: sqlx::Error) -> (StatusCode, Json<Value>) {
    if let Some(db) = error.as_database_error() {
        if db.code().as_deref() == Some("23505") {
            return err(
                StatusCode::CONFLICT,
                "a record with this reference already exists".to_string(),
            );
        }
    }
    err(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateRailAccountBody {
    rail: String,
    vpa: String,
    payee_name: String,
}

pub(super) async fn create_rail_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreateRailAccountBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    create_rail_account_in_scope(&state, &claims, None, &body).await
}

async fn create_rail_account_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
    body: &CreateRailAccountBody,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    if body.rail != "upi" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "only the upi rail is supported".to_string(),
        ));
    }
    let vpa =
        upi::validate_vpa(&body.vpa).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let payee_name = upi::validate_payee_name(&body.payee_name)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let account = state
        .db
        .create_fiat_rail_account(claims.tenant_id, project_scope, "upi", &vpa, &payee_name)
        .await
        .map_err(db_err)?;
    Ok((StatusCode::CREATED, Json(rail_account_json(&account))))
}

pub(super) async fn list_rail_accounts(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let accounts = state
        .db
        .list_fiat_rail_accounts(claims.tenant_id)
        .await
        .map_err(db_err)?;
    let list: Vec<Value> = accounts.iter().map(rail_account_json).collect();
    Ok(Json(json!({ "railAccounts": list })))
}

/// Record the operator's attestation that the VPA is his own
/// bank account. The response and the stored row both name
/// the method `operator_attestation`: this packet ships no
/// automated bank proof, and the attestation must not be
/// readable as one.
pub(super) async fn attest_rail_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    attest_rail_account_in_scope(&state, &claims, None, id, "operator_attestation").await
}

async fn attest_rail_account_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
    id: Uuid,
    method: &str,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let account = state
        .db
        .attest_fiat_rail_account(claims.tenant_id, project_scope, id, &claims.email, method)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "rail account not found or already verified".to_string(),
            )
        })?;
    Ok(Json(rail_account_json(&account)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateInvoiceBody {
    rail_account_id: Uuid,
    external_ref: String,
    amount_fiat_minor: i64,
    amount_usd_micros: i64,
}

pub(super) async fn create_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreateInvoiceBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    create_invoice_in_scope(&state, &claims, None, &body).await
}

async fn create_invoice_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
    body: &CreateInvoiceBody,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let external_ref = body.external_ref.trim();
    if external_ref.is_empty() || external_ref.len() > 100 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "externalRef must be 1 to 100 characters".to_string(),
        ));
    }
    if body.amount_fiat_minor <= 0 || body.amount_usd_micros <= 0 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "amounts must be positive".to_string(),
        ));
    }
    let account = state
        .db
        .get_fiat_rail_account_scoped(claims.tenant_id, project_scope, body.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "rail account not found".to_string()))?;
    if account.verification_status != "verified" {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "rail account is not verified: the account owner's attestation is required first"
                .to_string(),
        ));
    }
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    if super::super::wallet_registry::fiat_creation_paused(state) {
        return Err(err(
            StatusCode::CONFLICT,
            "fiat invoice creation is paused: the operator main wallet is paused or its fee allowance is exhausted"
                .to_string(),
        ));
    }
    let invoice = state
        .db
        .create_fiat_invoice(
            claims.tenant_id,
            account.id,
            external_ref,
            body.amount_fiat_minor,
            "INR",
            body.amount_usd_micros,
        )
        .await
        .map_err(db_err)?;
    Ok((StatusCode::CREATED, Json(invoice_json(&invoice, &account))))
}

pub(super) async fn list_invoices(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let invoices = state
        .db
        .list_fiat_invoices(claims.tenant_id, 100)
        .await
        .map_err(db_err)?;
    let mut list = Vec::with_capacity(invoices.len());
    for invoice in &invoices {
        let account = state
            .db
            .get_fiat_rail_account(claims.tenant_id, invoice.rail_account_id)
            .await
            .map_err(db_err)?
            .ok_or_else(|| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "invoice rail account missing".to_string(),
                )
            })?;
        list.push(invoice_json(invoice, &account));
    }
    Ok(Json(json!({ "invoices": list })))
}

pub(super) async fn get_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let (invoice, account) = load_invoice_for_tenant(&state, claims.tenant_id, id).await?;
    Ok(Json(invoice_json(&invoice, &account)))
}

/// Operator manual confirmation: the operator checked his
/// own bank app, saw this payment, and confirms it here.
/// The database records actor, time and method and writes
/// the audit row in the same transaction.
pub(super) async fn confirm_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    confirm_invoice_in_scope(
        &state,
        &claims,
        None,
        id,
        "operator_manual_bank_app",
        "fiat.invoice.operator_confirmed",
    )
    .await
}

async fn confirm_invoice_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
    id: Uuid,
    method: &str,
    audit_action: &str,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let invoice = state
        .db
        .confirm_fiat_invoice(
            claims.tenant_id,
            project_scope,
            id,
            &claims.email,
            method,
            audit_action,
        )
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "invoice not found or already in a terminal state".to_string(),
            )
        })?;
    let account = state
        .db
        .get_fiat_rail_account(claims.tenant_id, invoice.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invoice rail account missing".to_string(),
            )
        })?;
    let mut value = invoice_json(&invoice, &account);
    {
        // Unified checkout: confirming this fiat invoice closes
        // the linked unified checkout (the fiat rail wins if it
        // completes first). Already closed by the crypto rail
        // means this completion is recorded as a duplicate by
        // the close path, with no second webhook.
        let outcome = state
            .db
            .close_unified_checkout_for_fiat_invoice(invoice.id, &claims.email)
            .await
            .map_err(db_err)?;
        if !matches!(outcome, crate::db::UnifiedCloseOutcome::NotFound) {
            if let Some(fields) = value.as_object_mut() {
                fields.insert(
                    "unifiedCheckout".to_string(),
                    super::super::unified_checkout::close_outcome_json(&outcome),
                );
            }
        }
    }
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    {
        // The invoice has confirmed: record the fee pull against
        // the operator's main wallet allowance in the registry
        // ledger. The outcome travels in the response so a pull
        // that could not be recorded is visible, never silent.
        let pull = super::super::wallet_registry::record_fee_pull_on_confirm(
            state,
            &claims.email,
            &invoice,
        );
        if let Some(fields) = value.as_object_mut() {
            fields.insert("feePull".to_string(), pull);
        }
    }
    Ok(Json(value))
}

pub(super) async fn cancel_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    cancel_invoice_in_scope(&state, &claims, None, id).await
}

async fn cancel_invoice_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    project_scope: Option<Uuid>,
    id: Uuid,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let invoice = state
        .db
        .cancel_fiat_invoice(claims.tenant_id, project_scope, id, &claims.email)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "invoice not found or already in a terminal state".to_string(),
            )
        })?;
    let account = state
        .db
        .get_fiat_rail_account(claims.tenant_id, invoice.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invoice rail account missing".to_string(),
            )
        })?;
    Ok(Json(invoice_json(&invoice, &account)))
}

async fn load_invoice_for_tenant(
    state: &NodeState,
    tenant_id: Uuid,
    id: Uuid,
) -> Result<(FiatInvoiceRecord, FiatRailAccountRecord), (StatusCode, Json<Value>)> {
    let invoice = state
        .db
        .get_fiat_invoice_for_tenant(tenant_id, id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "invoice not found".to_string()))?;
    let account = state
        .db
        .get_fiat_rail_account(tenant_id, invoice.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invoice rail account missing".to_string(),
            )
        })?;
    Ok((invoice, account))
}

async fn load_public_invoice(
    state: &NodeState,
    id: Uuid,
) -> Result<(FiatInvoiceRecord, FiatRailAccountRecord), (StatusCode, Json<Value>)> {
    let invoice = state
        .db
        .get_fiat_invoice(id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "invoice not found".to_string()))?;
    let account = state
        .db
        .get_fiat_rail_account(invoice.tenant_id, invoice.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invoice rail account missing".to_string(),
            )
        })?;
    Ok((invoice, account))
}

/// Public checkout view: the payer needs the payload, the
/// amount and the honest confirmation state. No session.
pub(super) async fn public_checkout(
    State(state): State<Arc<NodeState>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let (invoice, account) = load_public_invoice(&state, id).await?;
    Ok(Json(json!({ "invoice": invoice_json(&invoice, &account) })))
}

/// Public checkout QR: the standard UPI payload as an SVG
/// QR code, only while the invoice is payable.
pub(super) async fn public_checkout_qr(
    State(state): State<Arc<NodeState>>,
    Path(id): Path<Uuid>,
) -> Result<Response, (StatusCode, Json<Value>)> {
    let (invoice, account) = load_public_invoice(&state, id).await?;
    if !matches!(invoice.status.as_str(), "awaiting_payment" | "utr_reported") {
        return Err(err(
            StatusCode::CONFLICT,
            "invoice is not payable".to_string(),
        ));
    }
    let payload = upi::build_upi_payload(
        &account.vpa,
        &account.payee_name,
        invoice.amount_fiat_minor,
        &invoice.txn_ref,
    )
    .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let svg = upi::render_upi_qr_svg(&payload)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(svg))
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

// ------------------------------------------------------------------
// Merchant-scope native rail routes: the same rail accounts
// and invoices, owned by one project (merchant). Every
// handler is Casbin-gated in the project domain and every
// database call is pinned to that project scope, so a
// merchant can only ever see or change his own rail
// identity and his own invoices.
// ------------------------------------------------------------------

pub(super) async fn create_merchant_rail_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<CreateRailAccountBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Create, project_id).await?;
    create_rail_account_in_scope(&state, &claims, Some(project_id), &body).await
}

pub(super) async fn list_merchant_rail_accounts(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let accounts = state
        .db
        .list_fiat_rail_accounts_scoped(claims.tenant_id, Some(project_id))
        .await
        .map_err(db_err)?;
    let list: Vec<Value> = accounts.iter().map(rail_account_json).collect();
    Ok(Json(json!({ "railAccounts": list })))
}

pub(super) async fn attest_merchant_rail_account(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    attest_rail_account_in_scope(
        &state,
        &claims,
        Some(project_id),
        id,
        "merchant_attestation",
    )
    .await
}

pub(super) async fn create_merchant_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<CreateInvoiceBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Create, project_id).await?;
    create_invoice_in_scope(&state, &claims, Some(project_id), &body).await
}

pub(super) async fn list_merchant_invoices(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let invoices = state
        .db
        .list_fiat_invoices_scoped(claims.tenant_id, Some(project_id), 100)
        .await
        .map_err(db_err)?;
    let mut list = Vec::with_capacity(invoices.len());
    for invoice in &invoices {
        let account = state
            .db
            .get_fiat_rail_account(claims.tenant_id, invoice.rail_account_id)
            .await
            .map_err(db_err)?
            .ok_or_else(|| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "invoice rail account missing".to_string(),
                )
            })?;
        list.push(invoice_json(invoice, &account));
    }
    Ok(Json(json!({ "invoices": list })))
}

pub(super) async fn get_merchant_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let invoice = state
        .db
        .get_fiat_invoice_scoped(claims.tenant_id, Some(project_id), id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "invoice not found".to_string()))?;
    let account = state
        .db
        .get_fiat_rail_account(claims.tenant_id, invoice.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invoice rail account missing".to_string(),
            )
        })?;
    Ok(Json(invoice_json(&invoice, &account)))
}

/// Merchant manual confirmation: the merchant checked his
/// own bank app and confirms receipt of his own invoice.
/// Method `merchant_manual_bank_app`, audit action
/// `fiat.invoice.merchant_confirmed`.
pub(super) async fn confirm_merchant_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    confirm_invoice_in_scope(
        &state,
        &claims,
        Some(project_id),
        id,
        "merchant_manual_bank_app",
        "fiat.invoice.merchant_confirmed",
    )
    .await
}

pub(super) async fn cancel_merchant_invoice(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    cancel_invoice_in_scope(&state, &claims, Some(project_id), id).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SubmitUtrBody {
    utr: String,
}

/// Payer-submitted UTR. Records the payer's claim for the
/// operator to match against his bank app; the response
/// keeps the `utr_reported` label, never a confirmation.
pub(super) async fn submit_utr(
    State(state): State<Arc<NodeState>>,
    Path(id): Path<Uuid>,
    Json(body): Json<SubmitUtrBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let utr =
        upi::validate_utr(&body.utr).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let invoice = state
        .db
        .record_fiat_invoice_utr(id, &utr)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::CONFLICT,
                "invoice is not awaiting a payment report".to_string(),
            )
        })?;
    let account = state
        .db
        .get_fiat_rail_account(invoice.tenant_id, invoice.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invoice rail account missing".to_string(),
            )
        })?;
    Ok(Json(json!({ "invoice": invoice_json(&invoice, &account) })))
}
