//! Merchant handlers: projects (stored wire name), sweep settings,
//! invoice creation and watcher status (split from `api.rs` for
//! SR-QUAL-04; behaviour unchanged, routes and wire shapes identical).

use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sweeproute_core::constants::MAX_OPERATOR_FEE_BPS;
use sweeproute_core::evm::{
    derive_deposit_address, derive_invoice_order_id, format_bytes32, format_eip55, parse_address,
    DepositTerms, ZERO_ADDRESS,
};
use sweeproute_core::fees::{quote_split, SplitRequest};
use uuid::Uuid;

use super::session::{check_rate_limit, delete_secret_ref, err, require_auth, resolve_chain_token};
use super::terms::{default_exp, resolve_invoice_fees_with_signed, CreatePaymentReq};
use super::{is_safe_webhook_url, random_hex, sha256_hex, NodeState};

/// Parse a JSON body only after authentication has passed, so a
/// keyless request returns 401 and never leaks body-validation
/// detail (422) to an unauthenticated caller.
fn parse_body<T: serde::de::DeserializeOwned>(
    headers: &HeaderMap,
    bytes: &Bytes,
) -> Result<T, (StatusCode, Json<Value>)> {
    let is_json = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if !is_json {
        return Err(err(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "content-type must be application/json",
        ));
    }
    serde_json::from_slice(bytes).map_err(|e| {
        err(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("invalid request body: {e}"),
        )
    })
}

#[derive(Deserialize)]
#[cfg_attr(feature = "validation", derive(garde::Validate))]
#[serde(rename_all = "camelCase")]
pub(super) struct CreateProjectReq {
    #[cfg_attr(feature = "validation", garde(skip))]
    name: String,
    #[cfg_attr(feature = "validation", garde(skip))]
    recipient_address: String,
    #[serde(default = "default_fee_payer")]
    #[cfg_attr(feature = "validation", garde(custom(valid_fee_payer_mode)))]
    fee_payer_mode: String,
    #[serde(default)]
    #[cfg_attr(feature = "validation", garde(skip))]
    webhook_url: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "validation", garde(custom(valid_operator_fee_bps)))]
    operator_fee_bps: i16,
}

/// garde rule: fee payer mode is one of the two wire values, with
/// the exact error text the hand-rolled check returned.
#[cfg(feature = "validation")]
#[allow(clippy::trivially_copy_pass_by_ref)] // garde custom-rule signature is (&value, &ctx)
fn valid_fee_payer_mode(value: &str, _ctx: &()) -> garde::Result {
    if matches!(value, "merchant_absorbs" | "customer_pays") {
        Ok(())
    } else {
        Err(garde::Error::new(
            "feePayerMode must be merchant_absorbs or customer_pays",
        ))
    }
}

/// garde rule: operator fee inside core's `MAX_OPERATOR_FEE_BPS`
/// cap, with the exact error text the hand-rolled check returned.
#[cfg(feature = "validation")]
#[allow(clippy::trivially_copy_pass_by_ref)] // garde custom-rule signature is (&value, &ctx)
fn valid_operator_fee_bps(value: &i16, _ctx: &()) -> garde::Result {
    if (0..=MAX_OPERATOR_FEE_BPS as i16).contains(value) {
        Ok(())
    } else {
        Err(garde::Error::new(format!(
            "operatorFeeBps must be 0..={MAX_OPERATOR_FEE_BPS}"
        )))
    }
}

/// First garde error message, so a failed request returns the same
/// single error the hand-rolled checks returned, in field order.
#[cfg(feature = "validation")]
fn first_validation_error(report: garde::Report) -> String {
    match report.iter().next() {
        Some((_, e)) => e.to_string(),
        None => "invalid request".to_string(),
    }
}
pub(super) fn default_fee_payer() -> String {
    "merchant_absorbs".to_string()
}

pub(super) async fn create_project(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreateProjectReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let domain = crate::rbac::tenant_domain(claims.tenant_id);
    if !crate::rbac::authorize(
        &state.db,
        &claims,
        crate::rbac::Resource::Project,
        crate::rbac::Action::Create,
        &domain,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    #[cfg(feature = "validation")]
    if let Err(report) = garde::Validate::validate(&body) {
        return Err(err(StatusCode::BAD_REQUEST, first_validation_error(report)));
    }
    if let Some(url) = body.webhook_url.as_deref().filter(|s| !s.trim().is_empty())
        && !is_safe_webhook_url(url)
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "webhookUrl rejected by SSRF policy",
        ));
    }
    let tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "tenant not found"))?;
    let op_zero =
        tenant.operator_collector.to_lowercase() == "0x0000000000000000000000000000000000000000";
    if op_zero && body.operator_fee_bps != 0 {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "cannot set operatorFeeBps without a tenant operatorCollector",
        ));
    }
    let recipient = format_eip55(
        &parse_address(&body.recipient_address)
            .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?,
    );
    if recipient.to_lowercase() == "0x0000000000000000000000000000000000000000" {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "recipientAddress cannot be zero",
        ));
    }
    let api_key = format!("sr_live_{}", random_hex(24));
    let webhook_secret = secrecy::SecretString::from(format!("whsec_{}", random_hex(24)));
    let (webhook_ref, webhook_fingerprint) = state
        .secrets
        .put(&format!("webhook-{}", Uuid::new_v4()), &webhook_secret)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let proj = match state
        .db
        .create_project(
            claims.tenant_id,
            body.name.trim(),
            &recipient,
            &body.fee_payer_mode,
            body.webhook_url.as_deref(),
            webhook_ref.as_str(),
            &webhook_fingerprint,
            &sha256_hex(&api_key),
            body.operator_fee_bps,
        )
        .await
    {
        Ok(proj) => proj,
        Err(e) => {
            // Do not leave an orphan secret file for a project that was
            // never created.
            delete_secret_ref(&state, webhook_ref.as_str());
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
        }
    };

    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            "project.created",
            json!({ "projectId": proj.id }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "project": proj,
            "apiKey": api_key,
            "webhookSecret": secrecy::ExposeSecret::expose_secret(&webhook_secret)
        })),
    ))
}

pub(super) async fn list_projects(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let Ok(role) = claims.role.parse::<crate::rbac::Role>() else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    let list = if role.is_tenant_scoped() {
        let domain = crate::rbac::tenant_domain(claims.tenant_id);
        if !crate::rbac::authorize(
            &state.db,
            &claims,
            crate::rbac::Resource::Project,
            crate::rbac::Action::Read,
            &domain,
        )
        .await
        {
            return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
        }
        state
            .db
            .list_projects(claims.tenant_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    } else {
        let all = state
            .db
            .list_projects(claims.tenant_id)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let mut visible = Vec::new();
        for project in all {
            let Some(domain) = crate::rbac::domain_for_project(&claims, project.id) else {
                continue;
            };
            if crate::rbac::authorize(
                &state.db,
                &claims,
                crate::rbac::Resource::Project,
                crate::rbac::Action::Read,
                &domain,
            )
            .await
            {
                visible.push(project);
            }
        }
        if visible.is_empty() {
            return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
        }
        visible
    };
    Ok(Json(json!({ "projects": list })))
}

pub(super) async fn get_project(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let Some(domain) = crate::rbac::domain_for_project(&claims, project_id) else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    if !crate::rbac::authorize(
        &state.db,
        &claims,
        crate::rbac::Resource::Project,
        crate::rbac::Action::Read,
        &domain,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let project = state
        .db
        .get_project(claims.tenant_id, project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "project not found"))?;
    Ok(Json(json!({ "project": project })))
}

#[cfg(feature = "sweeper")]
pub(super) async fn list_sweep_settings(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if state
        .db
        .get_project(claims.tenant_id, project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .is_none()
    {
        return Err(err(StatusCode::NOT_FOUND, "project not found"));
    }
    let settings = state
        .db
        .list_sweep_settings(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "settings": settings })))
}

#[cfg(feature = "sweeper")]
#[derive(Deserialize)]
#[cfg_attr(feature = "validation", derive(garde::Validate))]
#[serde(rename_all = "camelCase")]
pub(super) struct UpsertSweepSettingReq {
    #[cfg_attr(feature = "validation", garde(skip))]
    chain_id: u64,
    #[serde(default = "default_zero")]
    #[cfg_attr(feature = "validation", garde(skip))]
    address_activation_balance: String,
    #[serde(default = "default_zero")]
    #[cfg_attr(feature = "validation", garde(skip))]
    min_sweep_amount: String,
    #[serde(default = "default_wait")]
    #[cfg_attr(feature = "validation", garde(skip))]
    max_sweep_wait_secs: i32,
    #[serde(default = "default_status")]
    #[cfg_attr(feature = "validation", garde(custom(valid_fee_status)))]
    fee_status: String,
    #[serde(default = "default_rate")]
    #[cfg_attr(feature = "validation", garde(skip))]
    contract_rate_bps: i16,
}

/// garde rule: sweep fee status is one of the three wire values
/// (trimmed, as the hand-rolled check did), with its exact error
/// text.
#[cfg(all(feature = "sweeper", feature = "validation"))]
#[allow(clippy::trivially_copy_pass_by_ref)] // garde custom-rule signature is (&value, &ctx)
fn valid_fee_status(value: &str, _ctx: &()) -> garde::Result {
    if matches!(value.trim(), "planned" | "pending" | "live") {
        Ok(())
    } else {
        Err(garde::Error::new(
            "feeStatus must be planned, pending, or live",
        ))
    }
}
pub(super) fn default_zero() -> String {
    "0".to_string()
}
pub(super) fn default_wait() -> i32 {
    21600
}
pub(super) fn default_status() -> String {
    "planned".to_string()
}
pub(super) fn default_rate() -> i16 {
    100
}

#[cfg(feature = "sweeper")]
pub(super) async fn upsert_sweep_setting(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<UpsertSweepSettingReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if !crate::rbac::authorize_project(
        &state.db,
        &claims,
        crate::rbac::Resource::Project,
        crate::rbac::Action::Update,
        project_id,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    #[cfg(feature = "validation")]
    if let Err(report) = garde::Validate::validate(&body) {
        return Err(err(StatusCode::BAD_REQUEST, first_validation_error(report)));
    }
    if state
        .db
        .get_project(claims.tenant_id, project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .is_none()
    {
        return Err(err(StatusCode::NOT_FOUND, "project not found"));
    }
    let (token_addr, token_sym, token_dec) = resolve_chain_token(&state, body.chain_id)?;
    let rec = state
        .db
        .upsert_sweep_setting(
            project_id,
            body.chain_id as i64,
            &token_addr,
            token_sym,
            i16::from(token_dec),
            body.address_activation_balance.trim(),
            body.min_sweep_amount.trim(),
            body.max_sweep_wait_secs,
            body.fee_status.trim(),
            body.contract_rate_bps,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "setting": rec })))
}

pub(super) async fn create_payment_inner(
    state: &NodeState,
    tenant_id: Uuid,
    proj: crate::db::ProjectRecord,
    chain_id: u64,
    order_id: &str,
    base_amount_str: &str,
    expires_minutes: i64,
) -> Result<Value, (StatusCode, Json<Value>)> {
    // Removed merchant: no new invoices by session or API key. Old
    // paid deposits are untouched and still sweep.
    if proj.disabled_at.is_some() {
        return Err(err(
            StatusCode::CONFLICT,
            "this merchant was removed, so new invoices are stopped. Enable the merchant to create invoices again.",
        ));
    }
    // C29 (EXT-01): signed-config licence gate. Only NEW invoice
    // creation pauses (revoked/expired/no verified config when a pin
    // is configured); watcher, sweeper and webhooks never consult
    // the gate, so existing paid deposits always sweep.
    state
        .signed_config
        .may_create_invoice(crate::signed_config::unix_now())
        .map_err(|licence_state| {
            err(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("new invoices paused: signed config state {licence_state}"),
            )
        })?;
    let pinned_factory = state.factories.get(&chain_id).ok_or_else(|| {
        err(
            StatusCode::BAD_REQUEST,
            format!("no SweepFactory configured for chainId {chain_id}"),
        )
    })?;
    // C30: lock the platform factory/collector pair for this NEW
    // invoice only. The locked factory enters the CREATE2 salt and
    // the deposit row, so a later signed collector change can never
    // reprice or redirect this deposit. No collector policy on this
    // chain means the pinned factory, exactly as before.
    let locked_collector = crate::signed_config::ensure_sweep_claimable(
        state
            .signed_config
            .lock_collector(chain_id, crate::signed_config::unix_now()),
        pinned_factory,
    )
    .map_err(|e| err(StatusCode::SERVICE_UNAVAILABLE, e))?;
    let factory = locked_collector.map_or(*pinned_factory, |locked| locked.target.factory);
    let factory = &factory;
    if !state.allow_dev_defaults {
        crate::integrity::is_chain_proven(
            &crate::integrity::read_chain_integrity(&state.chain_integrity),
            chain_id,
        )
        .map_err(|e| err(StatusCode::SERVICE_UNAVAILABLE, e))?;
    }
    let tenant = state
        .db
        .get_tenant(tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "tenant not found"))?;
    let (token_addr, token_sym, token_dec) = resolve_chain_token(state, chain_id)?;

    let recipient = parse_address(&proj.recipient_address)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let tenant_collector = parse_address(&tenant.operator_collector)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let token_bytes =
        parse_address(&token_addr).map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let order_id = order_id.trim();
    // Core vocabulary is merchant/invoice/operator (C21); the stored
    // tenant/project ids bind the order id with the identical byte layout.
    let order_b32 = derive_invoice_order_id(tenant_id.as_bytes(), proj.id.as_bytes(), order_id)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    let base_amt: u128 = base_amount_str
        .trim()
        .parse()
        .map_err(|_| err(StatusCode::BAD_REQUEST, "invalid baseAmount"))?;
    // Signed fee policy consumed at creation (C29.E8): core-locked
    // terms from the cached verified config, with weekly settled
    // volume for tiers and the project id as the merchant key for
    // per-merchant overrides. Standalone keeps local defaults.
    let signed_fees = if state.signed_config.is_enabled() {
        let weekly_volume = state
            .db
            .weekly_settled_volume_usd_micros()
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let merchant_key = proj.id.to_string();
        Some(
            state
                .signed_config
                .locked_fee_terms(Some(&merchant_key), weekly_volume)
                .ok_or_else(|| {
                    err(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "new invoices paused: no verified signed config",
                    )
                })?,
        )
    } else {
        None
    };
    let fees = resolve_invoice_fees_with_signed(
        &proj.fee_payer_mode,
        proj.operator_fee_bps,
        tenant_collector,
        signed_fees,
    )
    .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let split = quote_split(&SplitRequest {
        amount: base_amt,
        token_decimals: token_dec,
        flat_fee_usd_micros: fees.flat_fee_usd_micros,
        platform_fee_bps: fees.platform_fee_bps,
        operator_fee_bps: fees.operator_fee_bps,
        has_operator: fees.operator_collector != ZERO_ADDRESS,
        customer_pays: fees.customer_pays,
    })
    .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;

    if !split.sweepable {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "invoice amount is too small to cover fees (merchant net must be > 0)",
        ));
    }

    let terms = DepositTerms {
        recipient,
        operator_collector: fees.operator_collector,
        order_id: order_b32,
        token: token_bytes,
        expected_decimals: token_dec,
        flat_fee_usd_micros: fees.flat_fee_usd_micros,
        platform_fee_bps: fees.platform_fee_bps,
        operator_fee_bps: fees.operator_fee_bps,
        min_gross_amount: split.gross_amount,
    };
    let (salt, deposit) = derive_deposit_address(chain_id, factory, &state.init_code_hash, &terms);

    let payment = state
        .db
        .create_payment_with_deposit(
            proj.id,
            chain_id as i64,
            order_id,
            &format_bytes32(&order_b32),
            &format_bytes32(&salt),
            &format_eip55(&recipient),
            &format_eip55(&fees.operator_collector),
            &format_eip55(&deposit),
            &format_eip55(factory),
            locked_collector
                .map(|locked| format_eip55(&locked.target.collector))
                .as_deref(),
            &token_addr,
            token_sym,
            i16::from(token_dec),
            fees.flat_fee_usd_micros as i32,
            fees.platform_fee_bps as i16,
            fees.operator_fee_bps as i16,
            &base_amt.to_string(),
            &split.gross_amount.to_string(),
            &split.platform_fee.to_string(),
            &split.operator_fee.to_string(),
            &split.net_amount.to_string(),
            &proj.fee_payer_mode,
            expires_minutes,
        )
        .await
        .map_err(|e| {
            let is_duplicate = e
                .as_database_error()
                .is_some_and(|db_error| db_error.code().as_deref() == Some("23505"));
            if is_duplicate {
                err(
                    StatusCode::CONFLICT,
                    format!("order creation failed (duplicate orderId?): {e}"),
                )
            } else {
                err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
            }
        })?;

    Ok(json!({ "payment": payment, "checkoutUrl": format!("/#checkout/{}", payment.id) }))
}

#[cfg_attr(not(feature = "invoice"), allow(dead_code))]
pub(super) async fn create_payment(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let body: CreatePaymentReq = parse_body(&headers, &bytes)?;
    let Some(domain) = crate::rbac::domain_for_project(&claims, body.project_id) else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    if !crate::rbac::authorize(
        &state.db,
        &claims,
        crate::rbac::Resource::Invoice,
        crate::rbac::Action::Create,
        &domain,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let proj = state
        .db
        .get_project(claims.tenant_id, body.project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "project not found"))?;
    let res = create_payment_inner(
        &state,
        claims.tenant_id,
        proj,
        body.chain_id,
        &body.order_id,
        &body.base_amount,
        body.expires_minutes,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(res)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ApiInvoiceReq {
    pub(super) chain_id: u64,
    pub(super) order_id: String,
    pub(super) base_amount: String,
    #[serde(default = "default_exp")]
    pub(super) expires_minutes: i64,
}

#[cfg_attr(not(feature = "merchant-api"), allow(dead_code))]
pub(super) async fn create_payment_via_api_key(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "missing X-API-Key header"))?;
    check_rate_limit(&state, &format!("apikey:{}", &sha256_hex(key)[..12]))?;
    let proj = state
        .db
        .find_project_by_api_key_hash(&sha256_hex(key))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid API key"))?;
    let body: ApiInvoiceReq = parse_body(&headers, &bytes)?;
    let res = create_payment_inner(
        &state,
        proj.tenant_id,
        proj,
        body.chain_id,
        &body.order_id,
        &body.base_amount,
        body.expires_minutes,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(res)))
}

#[cfg(feature = "watcher")]
pub(super) async fn watcher_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;
    let mut chains = Vec::new();
    for &chain_id in &[8453u64, 84532u64, 56u64, 97u64] {
        let (last_block, last_error) = state
            .db
            .get_chain_sync_row(chain_id as i64)
            .await
            .unwrap_or((0, None));
        let rpc_cfg = state.chain_rpcs.get(&chain_id);
        let integrity = crate::integrity::read_chain_integrity(&state.chain_integrity)
            .get(&chain_id)
            .cloned();
        chains.push(json!({
            "chainId": chain_id,
            "rpcConfigured": rpc_cfg.is_some(),
            "confirmationsRequired": rpc_cfg.map_or(0, |c| c.confirmations),
            "lastProcessedBlock": last_block,
            "lastError": last_error,
            "integrityVerified": integrity.as_ref().is_some_and(|i| i.verified),
            "integrityError": integrity.and_then(|i| i.error.clone()),
        }));
    }
    Ok(Json(json!({ "chains": chains })))
}

/// Plain-English removal notice, pure so the safe rule is unit tested:
/// removal disables, never deletes; in-flight deposits keep sweeping.
pub(super) fn removal_notice(open_deposits: i64, paid_deposits: i64) -> String {
    format!(
        "Merchant removed. New invoices are stopped and the API key no longer creates invoices. \
         Nothing was deleted: {open_deposits} open invoice(s) keep their record and \
         {paid_deposits} paid deposit(s) still sweep to the merchant wallet."
    )
}

async fn set_project_disabled(
    state: Arc<NodeState>,
    headers: HeaderMap,
    project_id: Uuid,
    disabled: bool,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    let Some(domain) = crate::rbac::domain_for_project(&claims, project_id) else {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    };
    let action = if disabled {
        crate::rbac::Action::Disable
    } else {
        crate::rbac::Action::Enable
    };
    if !crate::rbac::authorize(
        &state.db,
        &claims,
        crate::rbac::Resource::Merchant,
        action,
        &domain,
    )
    .await
    {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let (project, open_deposits, paid_deposits) = state
        .db
        .set_project_disabled(claims.tenant_id, project_id, disabled)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "merchant not found"))?;
    state
        .db
        .write_audit(
            claims.tenant_id,
            Some(claims.user_id),
            if disabled { "project.disabled" } else { "project.enabled" },
            json!({ "projectId": project_id, "openDeposits": open_deposits, "paidDeposits": paid_deposits }),
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "project": project,
        "openDeposits": open_deposits,
        "paidDeposits": paid_deposits,
        "message": if disabled {
            removal_notice(open_deposits, paid_deposits)
        } else {
            "Merchant is active again. New invoices are allowed.".to_string()
        },
    })))
}

/// Remove merchant = disable. Never a delete, whatever the deposits.
pub(super) async fn disable_project(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    set_project_disabled(state, headers, project_id, true).await
}

pub(super) async fn enable_project(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    set_project_disabled(state, headers, project_id, false).await
}

/// Core project routes (list/create plus disable, enable and API-key
/// rotation), mounted by `build_router` in `api.rs`.
pub(super) fn mount_project_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    use axum::routing::{get, post};
    router
        .route("/api/projects/{id}", get(get_project))
        .route("/api/projects/{id}/disable", post(disable_project))
        .route("/api/projects/{id}/enable", post(enable_project))
        .route(
            "/api/projects/{id}/api-key/rotate",
            post(super::merchant_keys::rotate_project_api_key),
        )
        .route("/api/projects", get(list_projects).post(create_project))
}

#[cfg(test)]
mod removal_tests {
    use super::removal_notice;

    #[test]
    fn removal_never_deletes_and_paid_deposits_still_sweep() {
        let notice = removal_notice(2, 3);
        assert!(notice.contains("Nothing was deleted"));
        assert!(notice.contains("3 paid deposit(s) still sweep"));
        assert!(notice.contains("New invoices are stopped"));
    }
}
