//! HTTP API + embedded SPA (`rust-embed`) for unified Merchant & Operator `sweeproute-node`.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::{
    auth::{
        can_manage_projects, encode_base32_nopad, hash_password, issue_session_token, random_hex,
        sha256_hex, verify_password, verify_session_token, verify_totp_hex, SessionClaims,
    },
    cloud::CloudFailoverClient,
    create2::{
        compute_stablecoin_split, derive_deposit_address, format_eip55, parse_address,
        parse_bytes32, ZERO_ADDRESS,
    },
    db::NodeDb,
};

#[derive(Embed)]
#[folder = "web/"]
struct WebAssets;

pub struct NodeState {
    pub db: Option<NodeDb>,
    pub valkey_url: Option<String>,
    pub session_secret: Vec<u8>,
    pub init_code_hash: [u8; 32],
    pub factories: HashMap<u64, [u8; 20]>,
    pub chain_rpcs: HashMap<u64, crate::watcher::ChainRpcConfig>,
    pub cloud: CloudFailoverClient,
}

pub fn build_router(state: Arc<NodeState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/cloud/status", get(cloud_status))
        .route("/api/watcher/status", get(watcher_status))
        .route("/api/auth/setup-status", get(setup_status))
        .route("/api/auth/setup", post(setup_root))
        .route("/api/auth/login", post(login))
        .route("/api/auth/totp/setup", post(totp_setup))
        .route("/api/auth/totp/verify", post(totp_verify))
        .route("/api/overview", get(overview))
        .route("/api/projects", get(list_projects).post(create_project))
        .route(
            "/api/projects/{id}/sweep-settings",
            get(list_sweep_settings).put(upsert_sweep_setting),
        )
        .route("/api/payments", get(list_payments).post(create_payment))
        .route("/api/sweeps", get(list_sweeps))
        .route("/api/sweeps/trigger", post(trigger_sweep))
        .route("/api/webhooks/deliveries", get(list_webhook_deliveries))
        .route("/api/webhooks/deliveries/{id}/retry", post(retry_webhook_delivery))
        .route("/api/checkout/{id}", get(public_checkout))
        .fallback(serve_spa)
        .layer(CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

fn err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

fn require_db(state: &NodeState) -> Result<&NodeDb, (StatusCode, Json<Value>)> {
    state
        .db
        .as_ref()
        .ok_or_else(|| err(StatusCode::SERVICE_UNAVAILABLE, "PostgreSQL not connected"))
}

fn require_auth(state: &NodeState, headers: &HeaderMap) -> Result<SessionClaims, (StatusCode, Json<Value>)> {
    let raw = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "missing bearer token"))?;
    verify_session_token(&state.session_secret, raw)
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid or expired session token"))
}

async fn check_valkey(url: Option<&str>) -> bool {
    let Some(u) = url else { return false };
    let Ok(client) = redis::Client::open(u) else { return false };
    let Ok(mut conn) = client.get_connection_manager().await else { return false };
    redis::cmd("PING")
        .query_async::<String>(&mut conn)
        .await
        .map(|s| s == "PONG")
        .unwrap_or(false)
}

async fn health(State(state): State<Arc<NodeState>>) -> Json<Value> {
    let pg = match &state.db {
        Some(db) => db.health().await,
        None => false,
    };
    let vk = check_valkey(state.valkey_url.as_deref()).await;
    Json(json!({
        "status": "ok",
        "service": "sweeproute-node",
        "postgres": pg,
        "valkey": vk,
        "custody": "none",
        "chains": state.factories.keys().collect::<Vec<_>>()
    }))
}

async fn cloud_status(State(state): State<Arc<NodeState>>) -> Json<Value> {
    Json(json!(state.cloud.probe().await))
}

async fn setup_status(State(state): State<Arc<NodeState>>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let db = require_db(&state)?;
    let initialized = db
        .has_root_user()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "initialized": initialized })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetupReq {
    tenant_name: String,
    mode: String, // "merchant" | "operator" | "hybrid"
    #[serde(default)]
    operator_collector: Option<String>,
    email: String,
    password: String,
}

async fn setup_root(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<SetupReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let db = require_db(&state)?;
    if db
        .has_root_user()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        return Err(err(StatusCode::CONFLICT, "root account already initialized"));
    }
    if !matches!(body.mode.as_str(), "merchant" | "operator" | "hybrid") {
        return Err(err(StatusCode::BAD_REQUEST, "mode must be merchant, operator, or hybrid"));
    }
    if body.password.len() < 10 {
        return Err(err(StatusCode::BAD_REQUEST, "password must be at least 10 characters"));
    }
    let op_addr = match body.operator_collector.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(s) => format_eip55(&parse_address(s).map_err(|e| err(StatusCode::BAD_REQUEST, e))?),
        None => format_eip55(&ZERO_ADDRESS),
    };
    let hash = hash_password(&body.password).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let (tenant, user) = db
        .create_initial_setup(body.tenant_name.trim(), &body.mode, &op_addr, body.email.trim(), &hash)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let exp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 86_400;
    let token = issue_session_token(
        &state.session_secret,
        &SessionClaims {
            user_id: user.id,
            tenant_id: tenant.id,
            email: user.email,
            role: user.role,
            exp,
        },
    )
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok((StatusCode::CREATED, Json(json!({ "token": token, "tenant": tenant }))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginReq {
    email: String,
    password: String,
    #[serde(default)]
    totp_code: Option<String>,
}

async fn login(
    State(state): State<Arc<NodeState>>,
    Json(body): Json<LoginReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let db = require_db(&state)?;
    let user = db
        .find_user_by_email(body.email.trim())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::UNAUTHORIZED, "invalid credentials"))?;

    if !verify_password(&body.password, &user.password_hash) {
        return Err(err(StatusCode::UNAUTHORIZED, "invalid credentials"));
    }
    if user.totp_enabled {
        let code = body.totp_code.as_deref().unwrap_or("");
        let secret = user.totp_secret_hex.as_deref().unwrap_or("");
        if !verify_totp_hex(secret, code) {
            return Err(err(StatusCode::UNAUTHORIZED, "valid 6-digit TOTP code required"));
        }
    }

    let exp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 86_400;
    let token = issue_session_token(
        &state.session_secret,
        &SessionClaims {
            user_id: user.id,
            tenant_id: user.tenant_id,
            email: user.email.clone(),
            role: user.role.clone(),
            exp,
        },
    )
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(json!({
        "token": token,
        "user": { "id": user.id, "email": user.email, "role": user.role, "totpEnabled": user.totp_enabled }
    })))
}

async fn totp_setup(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let secret_hex = random_hex(20);
    let secret_bytes = hex::decode(&secret_hex).unwrap();
    let base32 = encode_base32_nopad(&secret_bytes);
    db.save_totp_secret(claims.user_id, &secret_hex, false)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let otpauth = format!(
        "otpauth://totp/SweepRoute:{}?secret={}&issuer=SweepRoute",
        claims.email, base32
    );
    Ok(Json(json!({ "base32Secret": base32, "otpauthUri": otpauth })))
}

#[derive(Deserialize)]
struct TotpVerifyReq {
    code: String,
}

async fn totp_verify(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TotpVerifyReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let user = db
        .find_user_by_email(&claims.email)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "user not found"))?;
    let secret_hex = user
        .totp_secret_hex
        .as_deref()
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "run /api/auth/totp/setup first"))?;
    if !verify_totp_hex(secret_hex, &body.code) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid TOTP code"));
    }
    db.save_totp_secret(claims.user_id, secret_hex, true)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "totpEnabled": true })))
}

async fn overview(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let tenant = db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let projects = db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let payments = db
        .list_payments(claims.tenant_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let cloud = state.cloud.probe().await;

    Ok(Json(json!({
        "tenant": tenant,
        "projectCount": projects.len(),
        "recentPaymentCount": payments.len(),
        "cloud": cloud,
        "defaultFeeModel": "$1.00 USDT/USDC + 1.0% (dynamic-decimal)"
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateProjectReq {
    name: String,
    recipient_address: String,
    #[serde(default = "default_fee_payer")]
    fee_payer_mode: String,
    #[serde(default)]
    webhook_url: Option<String>,
    #[serde(default)]
    operator_fee_bps: i16,
}

fn default_fee_payer() -> String {
    "merchant_absorbs".to_string()
}

async fn create_project(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreateProjectReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    if !(0..=1500).contains(&body.operator_fee_bps) {
        return Err(err(StatusCode::BAD_REQUEST, "operatorFeeBps must be 0..=1500"));
    }
    let recipient = format_eip55(&parse_address(&body.recipient_address).map_err(|e| err(StatusCode::BAD_REQUEST, e))?);
    let api_key = format!("sr_live_{}", random_hex(24));
    let webhook_secret = format!("whsec_{}", random_hex(24));

    let db = require_db(&state)?;
    let proj = db
        .create_project(
            claims.tenant_id,
            body.name.trim(),
            &recipient,
            &body.fee_payer_mode,
            body.webhook_url.as_deref(),
            &webhook_secret,
            &sha256_hex(&api_key),
            body.operator_fee_bps,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "project": proj,
            "apiKey": api_key,
            "webhookSecret": webhook_secret
        })),
    ))
}

async fn list_projects(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let list = db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "projects": list })))
}

async fn list_sweep_settings(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    if db.get_project(claims.tenant_id, project_id).await.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?.is_none() {
        return Err(err(StatusCode::NOT_FOUND, "project not found"));
    }
    let settings = db
        .list_sweep_settings(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "settings": settings })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpsertSweepSettingReq {
    chain_id: i64,
    token_address: String,
    token_symbol: String,
    token_decimals: i16,
    #[serde(default = "default_zero_str")]
    address_activation_balance: String,
    #[serde(default = "default_zero_str")]
    min_sweep_amount: String,
    #[serde(default = "default_wait")]
    max_sweep_wait_secs: i32,
    #[serde(default = "default_status")]
    fee_status: String,
    #[serde(default = "default_rate_bps")]
    contract_rate_bps: i16,
}

fn default_zero_str() -> String { "0".to_string() }
fn default_wait() -> i32 { 21600 }
fn default_status() -> String { "planned".to_string() }
fn default_rate_bps() -> i16 { 100 }

async fn upsert_sweep_setting(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<UpsertSweepSettingReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let db = require_db(&state)?;
    if db.get_project(claims.tenant_id, project_id).await.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?.is_none() {
        return Err(err(StatusCode::NOT_FOUND, "project not found"));
    }
    let token = format_eip55(&parse_address(&body.token_address).map_err(|e| err(StatusCode::BAD_REQUEST, e))?);
    let rec = db
        .upsert_sweep_setting(
            project_id,
            body.chain_id,
            &token,
            body.token_symbol.trim(),
            body.token_decimals,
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatePaymentReq {
    project_id: Uuid,
    chain_id: u64,
    order_id: String,
    token_address: String,
    token_symbol: String,
    token_decimals: u8,
    base_amount: String,
    #[serde(default = "default_exp")]
    expires_minutes: i64,
}
fn default_exp() -> i64 { 30 }

async fn create_payment(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<CreatePaymentReq>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let proj = db
        .get_project(claims.tenant_id, body.project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "project not found"))?;
    let tenant = db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "tenant not found"))?;

    let factory = state
        .factories
        .get(&body.chain_id)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, format!("no SweepFactory configured for chainId {}", body.chain_id)))?;
    let recipient = parse_address(&proj.recipient_address).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let op_collector = parse_address(&tenant.operator_collector).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let token_addr = format_eip55(&parse_address(&body.token_address).map_err(|e| err(StatusCode::BAD_REQUEST, e))?);

    let (order_b32, salt, deposit) =
        derive_deposit_address(factory, &state.init_code_hash, &recipient, &op_collector, body.order_id.trim());

    let base_amt: u128 = body.base_amount.trim().parse().map_err(|_| err(StatusCode::BAD_REQUEST, "invalid baseAmount"))?;
    let customer_pays = proj.fee_payer_mode == "customer_pays";
    let split = compute_stablecoin_split(
        base_amt,
        body.token_decimals,
        1_000_000, // default $1.00 USDT/USDC
        100,       // default 1.00%
        proj.operator_fee_bps.max(0) as u16,
        customer_pays,
    )
    .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;

    let payment = db
        .create_payment_with_deposit(
            proj.id,
            body.chain_id as i64,
            body.order_id.trim(),
            &format!("0x{}", hex::encode(order_b32)),
            &format!("0x{}", hex::encode(salt)),
            &format_eip55(&recipient),
            &format_eip55(&op_collector),
            &format_eip55(&deposit),
            &token_addr,
            body.token_symbol.trim(),
            body.token_decimals as i16,
            &base_amt.to_string(),
            &split.gross_amount.to_string(),
            &split.platform_fee.to_string(),
            &split.operator_fee.to_string(),
            &split.net_amount.to_string(),
            &proj.fee_payer_mode,
            body.expires_minutes,
        )
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok((StatusCode::CREATED, Json(json!({ "payment": payment, "checkoutUrl": format!("/#checkout/{}", payment.id) }))))
}

async fn list_payments(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let list = db
        .list_payments(claims.tenant_id, 100)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "payments": list })))
}

async fn public_checkout(
    State(state): State<Arc<NodeState>>,
    Path(payment_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let db = require_db(&state)?;
    let payment = db
        .get_public_checkout(payment_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "payment not found"))?;
    Ok(Json(json!({ "payment": payment })))
}

async fn serve_spa(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let asset = if path.is_empty() {
        WebAssets::get("index.html")
    } else {
        WebAssets::get(path).or_else(|| WebAssets::get("index.html"))
    };
    match asset {
        Some(content) => {
            let mime = if path.is_empty() || !path.contains('.') {
                "text/html; charset=utf-8".to_string()
            } else {
                mime_guess::from_path(path).first_or_octet_stream().to_string()
            };
            ([(header::CONTENT_TYPE, mime)], content.data).into_response()
        }
        None => (StatusCode::NOT_FOUND, "UI asset not found").into_response(),
    }
}

pub fn load_init_code_hash(raw: Option<String>) -> [u8; 32] {
    let s = raw.unwrap_or_else(|| crate::create2::DEFAULT_INIT_CODE_HASH.to_string());
    parse_bytes32(&s).expect("invalid INIT_CODE_HASH")
}

async fn watcher_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let mut chains = Vec::new();
    for &chain_id in &[8453u64, 84532u64, 56u64, 97u64] {
        let (last_block, last_error) = db
            .get_chain_sync_row(chain_id as i64)
            .await
            .unwrap_or((0, None));
        let rpc_cfg = state.chain_rpcs.get(&chain_id);
        chains.push(crate::watcher::WatcherChainStatus {
            chain_id,
            rpc_configured: rpc_cfg.is_some(),
            confirmations_required: rpc_cfg.map(|c| c.confirmations).unwrap_or(0),
            last_processed_block: last_block,
            last_error,
        });
    }
    Ok(Json(json!({ "chains": chains })))
}

async fn list_sweeps(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let batches = db
        .list_sweep_batches(50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "batches": batches })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TriggerSweepReq {
    chain_id: u64,
}

async fn trigger_sweep(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<TriggerSweepReq>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    if !can_manage_projects(&claims.role) {
        return Err(err(StatusCode::FORBIDDEN, "insufficient role"));
    }
    let db = require_db(&state)?;
    let factory = state
        .factories
        .get(&body.chain_id)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, format!("no factory configured for chainId {}", body.chain_id)))?;
    let factory_hex = format_eip55(factory);
    let batch = db
        .queue_due_sweep_batch(body.chain_id as i64, &factory_hex, Some(claims.tenant_id), true)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "queued": batch.is_some(),
        "batch": batch
    })))
}

async fn list_webhook_deliveries(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let deliveries = db
        .list_webhook_deliveries(claims.tenant_id, 100)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "deliveries": deliveries })))
}

async fn retry_webhook_delivery(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(webhook_id): Path<Uuid>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers)?;
    let db = require_db(&state)?;
    let updated = db
        .retry_webhook(claims.tenant_id, webhook_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !updated {
        return Err(err(StatusCode::NOT_FOUND, "webhook delivery not found"));
    }
    Ok(Json(json!({ "requeued": true, "id": webhook_id })))
}
