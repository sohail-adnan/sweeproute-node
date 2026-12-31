//! Native UPI rail HTTP handlers (feature `fiat`): rail accounts, fiat
//! invoices and the public checkout, in both scopes (see parent docs).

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
use super::{gate, gate_project, invoice_json, rail_account_json, region_gate};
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

/// The rail account an invoice belongs to: every read and
/// confirm path needs it to render the invoice, and a
/// missing account is a server error (an invoice cannot
/// outlive its account).
async fn invoice_account(
    state: &NodeState,
    tenant_id: Uuid,
    invoice: &FiatInvoiceRecord,
) -> Result<FiatRailAccountRecord, (StatusCode, Json<Value>)> {
    state
        .db
        .get_fiat_rail_account(tenant_id, invoice.rail_account_id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invoice rail account missing".to_string(),
            )
        })
}

/// Render a page of invoices with their rail accounts, in
/// the `{ invoices: [...] }` envelope both list handlers
/// (operator and merchant) answer with.
async fn invoices_json(
    state: &NodeState,
    _tenant_id: Uuid,
    invoices: &[FiatInvoiceRecord],
) -> Result<Value, (StatusCode, Json<Value>)> {
    let mut list = Vec::with_capacity(invoices.len());
    for invoice in invoices {
        let account = invoice_account(state, invoice.tenant_id, invoice).await?;
        list.push(invoice_json(invoice, &account));
    }
    Ok(json!({ "invoices": list }))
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
/// bank account. The stored method is `operator_attestation`:
/// no automated bank proof ships in this packet.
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
    region_gate(state, sweeproute_core::signedconfig::RailRegion::Upi)?; // C42, both handlers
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
    let node_scope = state
        .db
        .is_node_scope_tenant(claims.tenant_id)
        .await
        .map_err(db_err)?;
    let invoices = if node_scope {
        state
            .db
            .list_fiat_invoices_in_node(claims.tenant_id, 100)
            .await
    } else {
        state.db.list_fiat_invoices(claims.tenant_id, 100).await
    }
    .map_err(db_err)?;
    Ok(Json(
        invoices_json(&state, claims.tenant_id, &invoices).await?,
    ))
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
/// own bank app and confirms here; actor, time, method and
/// the audit row are recorded in the same transaction. The
/// shared fee gate runs first (see `confirm_invoice_in_scope`,
/// which the merchant handler also funnels through): without
/// a recorded fee pull the invoice parks in `fee_owed` and
/// the answer is 503, never a confirmation.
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
    // The fee gate (C39.E12, extended to the native rails by
    // Sohail's decision of 2026-12-30): the platform fee pull
    // naming this invoice must be recorded BEFORE it may
    // confirm. A pull that cannot be recorded parks the
    // invoice in `fee_owed` (visible, audited) and the attempt
    // answers 503 with the reason; confirming again once the
    // fee wallet is funded completes the invoice, with
    // exactly one pull. Builds without the wallet registry
    // have no fee wallet at all and confirm as before.
    #[cfg(all(feature = "fiat", feature = "wallet-registry"))]
    let fee_pull = {
        let current = state
            .db
            .get_fiat_invoice_scoped(claims.tenant_id, project_scope, id)
            .await
            .map_err(db_err)?;
        match current {
            Some(invoice)
                if matches!(
                    invoice.status.as_str(),
                    "awaiting_payment" | "utr_reported" | "fee_owed"
                ) =>
            {
                match super::super::wallet_registry::ensure_fee_pulled(
                    state,
                    &claims.email,
                    &invoice,
                ) {
                    Ok(pull) => Some(pull),
                    Err(reason) => {
                        let parked = state
                            .db
                            .mark_fiat_invoice_fee_owed(
                                claims.tenant_id,
                                project_scope,
                                id,
                                &claims.email,
                                &reason,
                            )
                            .await
                            .map_err(db_err)?;
                        let parked = parked.unwrap_or(invoice);
                        let account = invoice_account(state, claims.tenant_id, &parked).await?;
                        let mut value = invoice_json(&parked, &account);
                        if let Some(fields) = value.as_object_mut() {
                            fields.insert(
                                "feePull".to_string(),
                                json!({ "recorded": false, "error": reason }),
                            );
                        }
                        return Err((StatusCode::SERVICE_UNAVAILABLE, Json(value)));
                    }
                }
            }
            // Unknown in this scope, or already in a terminal
            // state: no pull is attempted for it and the
            // confirmation below answers exactly as before.
            _ => None,
        }
    };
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
    let account = invoice_account(state, claims.tenant_id, &invoice).await?;
    let mut value = invoice_json(&invoice, &account);
    {
        // Unified checkout: confirming this fiat invoice closes the
        // linked unified checkout (fiat wins if it completes first);
        // already closed by crypto records a duplicate, no second webhook.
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
    if let Some(pull) = fee_pull {
        // The pull the fee gate recorded before confirming;
        // its outcome travels in the response, as before.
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
    let account = invoice_account(state, claims.tenant_id, &invoice).await?;
    Ok(Json(invoice_json(&invoice, &account)))
}

async fn load_invoice_for_tenant(
    state: &NodeState,
    tenant_id: Uuid,
    id: Uuid,
) -> Result<(FiatInvoiceRecord, FiatRailAccountRecord), (StatusCode, Json<Value>)> {
    let node_scope = state
        .db
        .is_node_scope_tenant(tenant_id)
        .await
        .map_err(db_err)?;
    let invoice = if node_scope {
        state.db.get_fiat_invoice_in_node(tenant_id, id).await
    } else {
        state.db.get_fiat_invoice_for_tenant(tenant_id, id).await
    }
    .map_err(db_err)?
    .ok_or_else(|| err(StatusCode::NOT_FOUND, "invoice not found".to_string()))?;
    let account = invoice_account(state, invoice.tenant_id, &invoice).await?;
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
    let account = invoice_account(state, invoice.tenant_id, &invoice).await?;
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
// Merchant-scope native rail routes: the same accounts and
// invoices, owned by one project; every handler is project-gated
// and every database call is pinned to that scope.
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
    Ok(Json(
        invoices_json(&state, claims.tenant_id, &invoices).await?,
    ))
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
    let account = invoice_account(&state, claims.tenant_id, &invoice).await?;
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
    let account = invoice_account(&state, invoice.tenant_id, &invoice).await?;
    Ok(Json(json!({ "invoice": invoice_json(&invoice, &account) })))
}
