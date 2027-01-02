//! Wallet-registry HTTP wiring (features `fiat` +
//! `wallet-registry`, both off by default).
//!
//! PR 284 merged the registry and the allowance boundary as a
//! pure module; this file is the wiring layer that makes the
//! running node use it:
//! - `NodeState` holds one registry behind a mutex (see
//!   `api::state`), and the CRUD routes below expose it through
//!   the existing session + Casbin path only: operator routes
//!   are tenant-gated on the `fiat` resource, merchant routes
//!   are project-gated on the same resource. There are no
//!   inline role checks here; scope is enforced a second time
//!   inside the registry itself (`WalletScope::may_touch`).
//! - The platform fee is gated BEFORE any fiat invoice may
//!   confirm ([`ensure_fee_pulled`], the hard fee rule of
//!   C39.E12 as extended to every fiat confirmation path by
//!   Sohail's decision of 2026-12-30): the pull is recorded
//!   against the OPERATOR's main wallet allowance in the
//!   registry ledger, naming the merchant and the invoice, at
//!   the FX rate stored on the invoice at creation (never a
//!   live rate), and only then may the caller confirm. A pull
//!   that cannot be recorded parks the invoice in `fee_owed`;
//!   it never confirms first and explains later.
//! - [`fiat_creation_paused`] is the pause gate checked before
//!   a NEW fiat invoice is created: once an operator main
//!   wallet is registered, new invoices pause while every
//!   operator main wallet is paused or out of allowance.
//!   The pause gate blocks creation only; confirmation is
//!   governed by the fee gate above. [`crypto_creation_paused`]
//!   is the matching gate for NEW crypto invoices: the same
//!   hard-cap decision with no allowance component, because
//!   the cap pauses crypto and fiat creation alike. (An earlier precedent —
//!   in-flight invoices confirming with the pull merely
//!   reported in the response — was reversed by the same
//!   2026-12-30 decision.)
//! - The registry is durable (migration 0032): startup loads
//!   it from its database tables, and every mutation below
//!   writes the new state through via
//!   [`persist_registry_blocking`] before its result is
//!   acted on. For the fee gate that ordering is the point:
//!   a pull is durable before the gate returns, so no
//!   confirmation path can confirm on a pull a restart would
//!   forget and pull a second time. A failed write fails the
//!   mutation's response (and parks the invoice via the
//!   gate's error path) instead of silently going memory-only.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::fiat::{gate, gate_project};
use super::session::{err, lock_or_unavailable, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::db::FiatInvoiceRecord;
use crate::rbac::Action;
use crate::wallet_registry::{
    RegistryError, StoredFxRate, Verification, WalletEntry, WalletKind, WalletRegistry,
    WalletScope, WalletStatus,
};

pub(super) fn mount_wallet_registry_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/wallet-registry/wallets",
            axum::routing::post(register_operator_wallet).get(list_operator_wallets),
        )
        .route(
            "/api/wallet-registry/wallets/{id}",
            axum::routing::get(get_operator_wallet),
        )
        .route(
            "/api/wallet-registry/wallets/{id}/verify",
            axum::routing::post(verify_operator_wallet),
        )
        .route(
            "/api/wallet-registry/wallets/{id}/status",
            axum::routing::post(status_operator_wallet),
        )
        .route(
            "/api/wallet-registry/wallets/{id}/allowance",
            axum::routing::post(allowance_operator_wallet),
        )
        .route(
            "/api/wallet-registry/fee-pulls",
            axum::routing::get(list_fee_pulls),
        )
        .route(
            "/api/wallet-registry/audit",
            axum::routing::get(list_registry_audit),
        )
        .route(
            "/api/projects/{projectId}/wallet-registry/wallets",
            axum::routing::post(register_merchant_wallet).get(list_merchant_wallets),
        )
        .route(
            "/api/projects/{projectId}/wallet-registry/wallets/{id}",
            axum::routing::get(get_merchant_wallet),
        )
        .route(
            "/api/projects/{projectId}/wallet-registry/wallets/{id}/status",
            axum::routing::post(status_merchant_wallet),
        )
}

fn registry(
    state: &NodeState,
) -> Result<std::sync::MutexGuard<'_, WalletRegistry>, (StatusCode, Json<Value>)> {
    lock_or_unavailable(&state.wallet_registry, "wallet registry unavailable")
}

/// Write the registry's current state through to its
/// durable home (migration 0032) and wait for the write to
/// commit. The snapshot is taken under the registry lock;
/// the write itself runs on the persister's own worker
/// thread, so this is safe to call from both async handlers
/// and the synchronous fee gate. Test states built by hand
/// carry no persister and skip the write; production
/// startup always installs one (its construction is
/// fail-closed in the database layer).
fn persist_registry_blocking(state: &NodeState) -> Result<(), String> {
    let Some(persister) = &state.wallet_persist else {
        return Ok(());
    };
    let snapshot = {
        let guard = state
            .wallet_registry
            .lock()
            .map_err(|_| "wallet registry unavailable".to_string())?;
        guard.clone()
    };
    persister.sync_blocking(snapshot)
}

/// [`persist_registry_blocking`] as an HTTP failure: a
/// mutation whose write-through failed answers 500, so the
/// caller learns the change is not durable instead of
/// trusting a memory-only success.
fn persist_or_500(state: &NodeState) -> Result<(), (StatusCode, Json<Value>)> {
    persist_registry_blocking(state).map_err(|e| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("wallet registry could not be persisted: {e}"),
        )
    })
}

fn registry_error(error: &RegistryError) -> (StatusCode, Json<Value>) {
    let status = match error {
        RegistryError::NotFound(_) => StatusCode::NOT_FOUND,
        RegistryError::Duplicate(_) => StatusCode::CONFLICT,
        RegistryError::ScopeDenied(_) => StatusCode::FORBIDDEN,
        RegistryError::AllowanceExhausted { .. } | RegistryError::NoAllowance(_) => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        _ => StatusCode::BAD_REQUEST,
    };
    err(status, error.to_string())
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn entry_json(entry: &WalletEntry) -> Value {
    let mut value = serde_json::to_value(entry).unwrap_or_else(|_| json!({}));
    if let Some(fields) = value.as_object_mut() {
        fields.insert(
            "verificationLabel".to_string(),
            json!(entry.verification.label()),
        );
        fields.insert("statusName".to_string(), json!(entry.status.as_str()));
    }
    value
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RegisterWalletBody {
    id: String,
    kind: WalletKind,
    identifier: String,
    currency: String,
}

fn body_entry(body: &RegisterWalletBody, scope: WalletScope) -> WalletEntry {
    WalletEntry {
        id: body.id.clone(),
        scope,
        kind: body.kind,
        identifier: body.identifier.clone(),
        currency: body.currency.clone(),
        status: WalletStatus::Unverified,
        verification: Verification::None,
        limit_minor: None,
        allowance_cap_minor: None,
        allowance_remaining_minor: None,
        allowance_reporting_enabled: false,
        fee_sweep_threshold_minor: None,
        fee_sweep_hard_cap_minor: None,
        policy_epoch: 0,
    }
}

async fn register_in_scope(
    state: &NodeState,
    claims: &SessionClaims,
    scope: WalletScope,
    body: &RegisterWalletBody,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let created = {
        let mut guard = registry(state)?;
        guard
            .register(&claims.email, body_entry(body, scope), now_unix())
            .map_err(|e| registry_error(&e))?;
        let entry = guard
            .entries()
            .find(|entry| entry.id == body.id)
            .ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "registration lost"))?;
        entry_json(entry)
    };
    persist_or_500(state)?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn resolve_tenant_wallet_scope(
    state: &NodeState,
    claims: &SessionClaims,
) -> Result<WalletScope, (StatusCode, Json<Value>)> {
    let tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::FORBIDDEN, "tenant not found"))?;
    if matches!(tenant.mode.as_str(), "operator" | "hybrid") {
        Ok(WalletScope::node_operator())
    } else {
        Ok(WalletScope::operator(claims.tenant_id))
    }
}

pub(super) async fn register_operator_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<RegisterWalletBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    register_in_scope(
        &state,
        &claims,
        WalletScope::operator(claims.tenant_id),
        &body,
    )
    .await
}

pub(super) async fn register_merchant_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<RegisterWalletBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Create, project_id).await?;
    let scope = WalletScope::merchant(claims.tenant_id, project_id.to_string());
    register_in_scope(&state, &claims, scope, &body).await
}

fn list_in_scope(
    state: &NodeState,
    scope: &WalletScope,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let guard = registry(state)?;
    let list: Vec<Value> = guard.entries_scoped(scope).map(entry_json).collect();
    Ok(Json(json!({ "wallets": list })))
}

pub(super) async fn list_operator_wallets(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let scope = resolve_tenant_wallet_scope(&state, &claims).await?;
    list_in_scope(&state, &scope)
}

pub(super) async fn list_merchant_wallets(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let scope = WalletScope::merchant(claims.tenant_id, project_id.to_string());
    list_in_scope(&state, &scope)
}

fn get_in_scope(
    state: &NodeState,
    scope: &WalletScope,
    id: &str,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let guard = registry(state)?;
    let entry = guard
        .wallet_scoped(scope, id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "wallet not found"))?;
    Ok(Json(entry_json(entry)))
}

pub(super) async fn get_operator_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let scope = resolve_tenant_wallet_scope(&state, &claims).await?;
    get_in_scope(&state, &scope, &id)
}

pub(super) async fn get_merchant_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, id)): Path<(Uuid, String)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let scope = WalletScope::merchant(claims.tenant_id, project_id.to_string());
    get_in_scope(&state, &scope, &id)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct VerifyWalletBody {
    verification: Verification,
}

pub(super) async fn verify_operator_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<VerifyWalletBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let scope = resolve_tenant_wallet_scope(&state, &claims).await?;
    {
        let mut guard = registry(&state)?;
        if guard.wallet_scoped(&scope, &id).is_none() {
            return Err(err(StatusCode::NOT_FOUND, "wallet not found"));
        }
        guard
            .set_verification(&claims.email, &id, body.verification, now_unix())
            .map_err(|e| registry_error(&e))?;
    }
    persist_or_500(&state)?;
    get_in_scope(&state, &scope, &id)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct StatusWalletBody {
    status: WalletStatus,
}

pub(super) async fn status_operator_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<StatusWalletBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let scope = resolve_tenant_wallet_scope(&state, &claims).await?;
    {
        let mut guard = registry(&state)?;
        if guard.wallet_scoped(&scope, &id).is_none() {
            return Err(err(StatusCode::NOT_FOUND, "wallet not found"));
        }
        guard
            .set_status(&claims.email, &id, body.status, now_unix())
            .map_err(|e| registry_error(&e))?;
    }
    persist_or_500(&state)?;
    get_in_scope(&state, &scope, &id)
}

pub(super) async fn status_merchant_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, id)): Path<(Uuid, String)>,
    Json(body): Json<StatusWalletBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    let scope = WalletScope::merchant(claims.tenant_id, project_id.to_string());
    {
        let mut guard = registry(&state)?;
        guard
            .set_status_scoped(&claims.email, &scope, &id, body.status, now_unix())
            .map_err(|e| registry_error(&e))?;
    }
    persist_or_500(&state)?;
    get_in_scope(&state, &scope, &id)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AllowanceBody {
    cap_minor: u64,
}

pub(super) async fn allowance_operator_wallet(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AllowanceBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Update).await?;
    let scope = resolve_tenant_wallet_scope(&state, &claims).await?;
    {
        let mut guard = registry(&state)?;
        if guard.wallet_scoped(&scope, &id).is_none() {
            return Err(err(StatusCode::NOT_FOUND, "wallet not found"));
        }
        guard
            .approve_allowance(&claims.email, &id, body.cap_minor, now_unix())
            .map_err(|e| registry_error(&e))?;
    }
    persist_or_500(&state)?;
    get_in_scope(&state, &scope, &id)
}

pub(super) async fn list_fee_pulls(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let scope = resolve_tenant_wallet_scope(&state, &claims).await?;
    let guard = registry(&state)?;
    let pulls = serde_json::to_value(guard.fee_pulls_scoped(&scope)).unwrap_or_else(|_| json!([]));
    Ok(Json(json!({ "feePulls": pulls })))
}

pub(super) async fn list_registry_audit(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let scope = resolve_tenant_wallet_scope(&state, &claims).await?;
    let guard = registry(&state)?;
    let audit = serde_json::to_value(guard.audit_scoped(&scope)).unwrap_or_else(|_| json!([]));
    Ok(Json(json!({ "audit": audit })))
}

// ── Fiat invoice wiring ─────────────────────────────────────────────

/// Operator main wallets, in registry order.
fn operator_main_wallets(guard: &WalletRegistry) -> Vec<&WalletEntry> {
    guard
        .entries()
        .filter(|entry| {
            matches!(entry.scope, WalletScope::Operator { .. })
                && matches!(entry.kind, WalletKind::Stablecoin { .. })
        })
        .collect()
}

/// The pause gate for NEW fiat invoice creation. With no
/// operator main wallet registered the registry is not yet
/// configured for fee pulls and creation is not gated; once
/// one exists, creation pauses while every operator main
/// wallet is paused or out of allowance (the registry's own
/// `may_create_fiat_invoice` rule, which also covers a pause
/// applied by signed policy).
#[must_use]
pub(super) fn fiat_creation_paused(state: &NodeState) -> bool {
    let Ok(guard) = state.wallet_registry.lock() else {
        return true;
    };
    let wallets = operator_main_wallets(&guard);
    !wallets.is_empty()
        && wallets
            .iter()
            .all(|entry| !guard.may_create_fiat_invoice(&entry.id))
}

/// The pause gate for NEW crypto invoice creation (G-4).
/// The fee-sweep hard cap pauses new invoices "crypto and
/// fiat alike" (docs/fee-auto-sweep.md): the fiat gate above
/// folds the cap into `may_create_fiat_invoice` alongside the
/// fiat-only allowance, while crypto creation consults the
/// registry's shared hard-cap decision
/// (`may_create_new_invoice`) directly — there is no second
/// cap rule. With no operator main wallet registered the
/// registry is not yet configured for fee sweeps and creation
/// is not gated; once one exists, creation pauses while
/// every operator main wallet is at or above its hard cap.
#[must_use]
pub(super) fn crypto_creation_paused(state: &NodeState) -> bool {
    let Ok(guard) = state.wallet_registry.lock() else {
        return true;
    };
    let wallets = operator_main_wallets(&guard);
    !wallets.is_empty()
        && wallets
            .iter()
            .all(|entry| !guard.may_create_new_invoice(&entry.id))
}

/// The platform fee for one fiat invoice, in USD micros:
/// the shared-core platform default terms (USD 1.00 flat plus
/// 1 percent) applied to the invoice's stored USD value. The
/// registry's stablecoin entries on the supported chains are
/// 6-decimal tokens (USDC/USDT), so USD micros are the pull's
/// minor units.
///
/// Kept hand-rolled on purpose: core's `platform_fee_for_usd_value` rounds
/// the percent share UP, this site rounds DOWN, and packet N-D5's money-guard
/// proof showed the move changes the fee, so it was stopped; see the node-fiat-fee-minor entry in docs/hand-rolled-registry.toml.
fn fiat_fee_minor(invoice: &FiatInvoiceRecord) -> Option<u64> {
    let terms = sweeproute_core::signedconfig::PLATFORM_DEFAULT_TERMS;
    let percent = u64::try_from(invoice.amount_usd_micros)
        .ok()?
        .checked_mul(u64::from(terms.platform_bps))?
        / 10_000;
    u64::from(terms.flat_micros).checked_add(percent)
}

/// The FX rate stored on the invoice at creation: the fiat
/// minor amount and the USD micros were both recorded then,
/// so the rate between them is the stored rate — this wiring
/// never fetches or invents a live rate.
fn stored_fx_for(invoice: &FiatInvoiceRecord) -> StoredFxRate {
    // INR-style minor units are hundredths: fiat per USD =
    // (fiat_minor / 100) / (usd_micros / 1_000_000), rendered
    // with six decimals by integer arithmetic only.
    let scaled = i128::from(invoice.amount_fiat_minor) * 10_000 * 1_000_000
        / i128::from(invoice.amount_usd_micros.max(1));
    let whole = scaled / 1_000_000;
    let fraction = (scaled % 1_000_000).unsigned_abs();
    StoredFxRate {
        provider: "invoice-stored".to_string(),
        rate_date: invoice.created_at.date().to_string(),
        fetched_at: invoice.created_at.unix_timestamp().max(0) as u64,
        rate: format!("{whole}.{fraction:06}"),
    }
}

/// Record the fee pull for one fiat invoice. Called by the
/// fee gate ([`ensure_fee_pulled`]) BEFORE the invoice may
/// confirm, on every fiat confirmation path. The pull always
/// comes from the OPERATOR's main wallet (the responsible
/// party), names the merchant (the invoice's project, when
/// it has one) and the invoice, and carries the stored FX
/// rate. The outcome is returned as JSON: a pull that cannot
/// be recorded (no funded main wallet) is reported in the
/// outcome, never silently dropped.
pub(crate) fn record_fee_pull_on_confirm(
    state: &NodeState,
    actor: &str,
    invoice: &FiatInvoiceRecord,
) -> Value {
    let Some(fee_minor) = fiat_fee_minor(invoice) else {
        return json!({ "recorded": false, "error": "fee amount overflow" });
    };
    record_fee_pull(
        state,
        actor,
        Some(invoice.tenant_id),
        invoice.project_id.map(|project| project.to_string()),
        &invoice.id.to_string(),
        fee_minor,
        Some(stored_fx_for(invoice)),
    )
}

/// The one fee-pull recorder both rail families share: pull
/// `fee_minor` (USD micros — the registry's 6-decimal
/// stablecoin minor units) from an OPERATOR main wallet,
/// naming the merchant and the invoice, at the stored FX
/// rate the caller valued the payment with. The outcome is
/// reported only after the pull is durable
/// ([`persist_registry_blocking`]); a pull that cannot be
/// recorded or persisted is reported in the outcome, never
/// silently dropped. Callers gate on this: no recorded pull,
/// no confirmation.
#[allow(clippy::too_many_arguments)]
fn record_fee_pull(
    state: &NodeState,
    actor: &str,
    tenant_id: Option<Uuid>,
    merchant_id: Option<String>,
    invoice_id: &str,
    fee_minor: u64,
    fx: Option<StoredFxRate>,
) -> Value {
    // The pull itself happens under the registry lock; the
    // lock is dropped before the write-through below, and the
    // outcome is reported only after the pull is durable.
    let outcome = {
        let Ok(mut guard) = state.wallet_registry.lock() else {
            return json!({ "recorded": false, "error": "wallet registry unavailable" });
        };
        let candidates: Vec<String> = operator_main_wallets(&guard)
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        if candidates.is_empty() {
            return json!({ "recorded": false, "error": "no operator main wallet registered" });
        }
        let mut last_error = String::new();
        let mut recorded = None;
        for wallet_id in &candidates {
            match guard.pull_fee_in_tenant(
                tenant_id,
                actor,
                wallet_id,
                fee_minor,
                "operator",
                merchant_id.clone(),
                Some(invoice_id.to_string()),
                fx.clone(),
                now_unix(),
            ) {
                Ok(record) => {
                    recorded = Some(record);
                    break;
                }
                Err(error) => last_error = error.to_string(),
            }
        }
        match recorded {
            Some(record) => json!({
                "recorded": true,
                "seq": record.seq,
                "walletId": record.wallet_id,
                "amountMinor": record.amount_minor,
                "merchantId": record.merchant_id,
                "invoiceId": record.invoice_id,
                "fx": record.fx,
            }),
            None => json!({ "recorded": false, "error": last_error }),
        }
    };
    if outcome.get("recorded").and_then(Value::as_bool) == Some(true) {
        if let Err(e) = persist_registry_blocking(state) {
            return json!({
                "recorded": false,
                "error": format!("fee pull recorded but could not be persisted: {e}"),
            });
        }
    }
    outcome
}

/// Whether a fee pull naming this invoice already sits in
/// the registry ledger — the dedupe every fee-gate caller
/// shares: a pull is recorded at most once per invoice,
/// however often a confirmation is attempted or retried.
pub(crate) fn fee_pull_recorded(state: &NodeState, invoice_id: Uuid) -> bool {
    let Ok(guard) = state.wallet_registry.lock() else {
        return false;
    };
    guard
        .fee_pulls()
        .iter()
        .any(|pull| pull.invoice_id.as_deref() == Some(invoice_id.to_string().as_str()))
}

/// The shared fee gate (C39.E12, extended to every fiat
/// confirmation path 2026-12-30): the platform fee — USD
/// 1.00 + 1% of the invoice amount, locked at invoice
/// creation — must be recorded in the registry ledger BEFORE
/// the invoice may confirm. `Ok` carries the pull outcome
/// (a pull recorded by an earlier attempt is returned from
/// the ledger, never pulled twice); `Err` carries the reason
/// the pull cannot be recorded (no funded operator main
/// wallet, allowance exhausted, registry unavailable), and
/// the caller must park the invoice in `fee_owed` instead of
/// confirming. This is the one gate implementation; the
/// manual confirm handlers, the Gmail poller and the Whop
/// webhook all consume it from here.
/// The pull already recorded for one invoice, as the JSON
/// outcome the gates return: the dedupe every fee-gate
/// caller shares, keyed by the invoice id string (a DB
/// invoice's UUID for Family A, the rail invoice id for
/// Family B — one ledger, one rule: a pull is recorded at
/// most once per invoice, however often a confirmation is
/// attempted or replayed).
fn existing_fee_pull(state: &NodeState, invoice_id: &str) -> Option<Value> {
    let locked = state.wallet_registry.lock();
    match locked {
        Ok(guard) => guard
            .fee_pulls()
            .iter()
            .find(|pull| pull.invoice_id.as_deref() == Some(invoice_id))
            .map(|pull| {
                json!({
                    "recorded": true,
                    "seq": pull.seq,
                    "walletId": pull.wallet_id,
                    "amountMinor": pull.amount_minor,
                    "merchantId": pull.merchant_id,
                    "invoiceId": pull.invoice_id,
                    "fx": pull.fx,
                })
            }),
        Err(_) => None,
    }
}

/// Dedupe, record and make durable — the enforcement both
/// gate entries share. An existing pull is re-persisted
/// before it is returned (covers a pull whose first
/// write-through failed after it was recorded; after a
/// restart the ledger was loaded from the database, so the
/// write is an idempotent no-op in effect). A fresh pull
/// must record, or its reason is the error.
fn ensure_pull_recorded(
    state: &NodeState,
    invoice_id: &str,
    record: impl FnOnce() -> Value,
) -> Result<Value, String> {
    if let Some(outcome) = existing_fee_pull(state, invoice_id) {
        persist_registry_blocking(state)?;
        return Ok(outcome);
    }
    let outcome = record();
    if outcome.get("recorded").and_then(Value::as_bool) == Some(true) {
        return Ok(outcome);
    }
    Err(outcome
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("fee pull could not be recorded")
        .to_string())
}

pub(crate) fn ensure_fee_pulled(
    state: &NodeState,
    actor: &str,
    invoice: &FiatInvoiceRecord,
) -> Result<Value, String> {
    ensure_pull_recorded(state, &invoice.id.to_string(), || {
        record_fee_pull_on_confirm(state, actor, invoice)
    })
}

/// The Family B side of the shared fee gate (Sohail's
/// decision of 2027-01-01: valuation first, then the gate):
/// the SAME discipline as [`ensure_fee_pulled`], for a
/// native-rail payment that is not a DB invoice. The caller
/// (the rail fee gate in `crate::api::fiat::rail_fee_gate`)
/// has already valued the payment in USD micros and
/// computed the fee in shared core; this function only
/// enforces the pull: dedupe by invoice id, record through
/// the one recorder, durable before it returns. `Err`
/// carries the reason; the caller parks the payment in
/// `fee_owed` instead of confirming.
pub(crate) fn ensure_rail_fee_pulled(
    state: &NodeState,
    actor: &str,
    tenant_id: Uuid,
    merchant_id: Option<String>,
    invoice_id: &str,
    fee_minor: u64,
    fx: Option<StoredFxRate>,
) -> Result<Value, String> {
    ensure_pull_recorded(state, invoice_id, || {
        record_fee_pull(
            state,
            actor,
            Some(tenant_id),
            merchant_id,
            invoice_id,
            fee_minor,
            fx,
        )
    })
}
