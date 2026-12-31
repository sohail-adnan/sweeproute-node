//! Merchant off-ramp HTTP wiring (feature `offramp`,
//! default-off): balances, the exchange connection, and the
//! one-click conversion jobs.
//!
//! Scope rules (design: sweeproute-offramp-20261230/DESIGN.md):
//! - Merchant routes are project-gated through Casbin on the
//!   `fiat` resource (`gate_project`, merchant-only): a
//!   merchant converts only his own balance.
//! - The operator's route is tenant-gated READ-ONLY
//!   oversight. There is no operator route that creates,
//!   advances or cancels a job.
//! - The node never holds keys: the click builds the
//!   PartyWallet `transferToken` calldata and the merchant's
//!   browser wallet signs it. Jobs advance on read (the
//!   merchant's own job views and his transfer submission),
//!   one stage per pass, on proof only — the driver enforces
//!   the rules; this file is wiring.
//! - A changed bank account or exchange key never applies
//!   at once: it is stored as a pending change with a
//!   cooling period (the approval half of maker-checker and
//!   the config-driven cooling value land in packet 3).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use secrecy::ExposeSecret;
use serde::Deserialize;
use serde_json::{json, Value};
use sweeproute_core::evm::parse_address;
use uuid::Uuid;

use super::fiat::{gate, gate_project};
use super::offramp_connection::load_connection;
use super::session::{err, require_auth, resolve_chain_token};
use super::NodeState;
use crate::db::OfframpConnectionRecord;
use crate::exchange_conversion::{ExchangeEnvironment, ReqwestExchangeClient, SecretResolver};
use crate::offramp::chain::{
    encode_transfer_token_calldata, fetch_available_balance_minor, fetch_token_balance_minor,
    ChainTransferVerifier,
};
use crate::offramp::{
    ConnectionSnapshot, CreateJob, OfframpDriver, OfframpError, OfframpJob, OfframpStore,
};
use crate::rbac::Action;
use crate::secrets::SecretRef;
use crate::wallet_registry::{ChainKind, WalletKind, WalletScope, WalletStatus};

pub(super) type ApiError = (StatusCode, Json<Value>);
type Driver =
    OfframpDriver<ReqwestExchangeClient, crate::db::PgOfframpStore, ChainTransferVerifier>;

pub(super) fn mount_offramp_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route(
            "/api/projects/{projectId}/offramp/balances",
            axum::routing::get(balances),
        )
        .route(
            "/api/projects/{projectId}/offramp/connection",
            axum::routing::get(super::offramp_connection::get_connection)
                .put(super::offramp_connection::put_connection),
        )
        .route(
            "/api/projects/{projectId}/offramp/connection/approve-change",
            axum::routing::post(super::offramp_connection::approve_change),
        )
        .route(
            "/api/projects/{projectId}/offramp/connection/cancel-change",
            axum::routing::post(super::offramp_connection::cancel_change),
        )
        .route(
            "/api/offramp/connections/{connectionId}/approve-change",
            axum::routing::post(super::offramp_connection::operator_approve_change),
        )
        .route(
            "/api/projects/{projectId}/offramp/jobs",
            axum::routing::post(create_job).get(list_jobs),
        )
        .route(
            "/api/projects/{projectId}/offramp/jobs/{jobId}",
            axum::routing::get(get_job),
        )
        .route(
            "/api/projects/{projectId}/offramp/jobs/{jobId}/transfer",
            axum::routing::post(submit_transfer),
        )
        .route("/api/offramp/jobs", axum::routing::get(operator_jobs))
}

pub(super) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn http_client() -> Result<reqwest::Client, ApiError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

/// The exchange trait's key resolver over the node's secret
/// manager: references only, values stay inside the manager
/// and the adapter.
struct NodeSecretResolver(Arc<dyn crate::secrets::SecretProvider>);

impl SecretResolver for NodeSecretResolver {
    fn resolve(&self, reference: &str) -> Option<String> {
        let parsed = SecretRef::parse(reference).ok()?;
        let value = self.0.get(&parsed).ok()?;
        Some(value.expose_secret().to_string())
    }
}

/// Build the driver for one connection: the venue client
/// (sandbox/fixture environments only — a production host
/// is refused by the adapter, which is the parked live leg
/// enforced in code), the Postgres job store, and the chain
/// verifier over the node's configured RPC endpoints.
fn driver(state: &NodeState, connection: &OfframpConnectionRecord) -> Result<Driver, ApiError> {
    let base = connection.base_url.trim().to_ascii_lowercase();
    let environment = if base.contains("127.0.0.1") || base.contains("localhost") {
        ExchangeEnvironment::TestFixtures
    } else {
        ExchangeEnvironment::Sandbox
    };
    let client = ReqwestExchangeClient::new(
        &connection.base_url,
        &connection.api_key_ref,
        Arc::new(NodeSecretResolver(Arc::clone(&state.secrets))),
        environment,
    )
    .map_err(|e| err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let http = http_client()?;
    Ok(OfframpDriver::new(
        client,
        state.db.offramp_store(),
        ChainTransferVerifier::new(http, state.chain_rpcs.clone()),
    ))
}

pub(super) fn offramp_error(error: OfframpError) -> ApiError {
    let status = match error {
        OfframpError::Invalid(_) => StatusCode::BAD_REQUEST,
        OfframpError::NotFound => StatusCode::NOT_FOUND,
        OfframpError::Exchange(_) => StatusCode::BAD_GATEWAY,
        OfframpError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    err(status, error.to_string())
}

pub(super) fn merchant_scope(project_id: Uuid) -> WalletScope {
    WalletScope::Merchant {
        merchant_id: project_id.to_string(),
        tenant_id: None,
    }
}

/// The configured chain for a registry stablecoin entry:
/// the entry names a chain family (Base or BSC); the node
/// operates specific chain ids, and the entry's chain is
/// the operated id in that family with an RPC config.
fn chain_for_kind(state: &NodeState, kind: ChainKind) -> Option<u64> {
    let candidates: &[u64] = match kind {
        ChainKind::Base => &[8453, 84532],
        ChainKind::Bsc => &[56, 97],
        ChainKind::Bitcoin | ChainKind::Solana => return None,
    };
    candidates
        .iter()
        .copied()
        .find(|id| state.factories.contains_key(id) && state.chain_rpcs.contains_key(id))
}

fn job_json(job: &OfframpJob) -> Value {
    json!({
        "id": job.id.to_string(),
        "projectId": job.project_id.to_string(),
        "walletEntryId": job.wallet_entry_id,
        "walletAddress": job.wallet_address,
        "chainId": job.chain_id,
        "asset": job.asset,
        "network": job.network,
        "decimals": job.decimals,
        "amountMinor": job.amount_minor,
        "fiatCurrency": job.fiat_currency,
        "stage": job.stage.as_str(),
        "failedStage": job.failed_stage.map(|s| s.as_str()),
        "failureReason": job.failure_reason,
        "depositAddress": job.deposit_address,
        "depositMemo": job.deposit_memo,
        "estimateRate": job.estimate_rate.map(|r| r.to_string()),
        "estimateFiatMinor": job.estimate_fiat_minor,
        "estimateFeeMinor": job.estimate_fee_minor,
        "transferTxHash": job.transfer_tx_hash,
        "exchangeDepositId": job.exchange_deposit_id,
        "creditedAmountMinor": job.credited_amount_minor,
        "sellOrderId": job.sell_order_id,
        "grossFiatMinor": job.gross_fiat_minor,
        "tradingFeeFiatMinor": job.trading_fee_fiat_minor,
        "netFiatMinor": job.net_fiat_minor,
        "withdrawalId": job.withdrawal_id,
        "withdrawalFeeFiatMinor": job.withdrawal_fee_fiat_minor,
        "finalFiatMinor": job.final_fiat_minor,
        "createdAt": job.created_at,
        "updatedAt": job.updated_at,
    })
}

/// One advance pass for a job that can move. Best-effort on
/// read paths: a venue or chain failure leaves the stored
/// state untouched and the stored job is what is shown.
async fn advance_best_effort(
    state: &NodeState,
    connection: &OfframpConnectionRecord,
    job: &OfframpJob,
) -> OfframpJob {
    if job.is_terminal() || job.stage == crate::offramp::JobStage::AwaitingTransfer {
        return job.clone();
    }
    let Ok(drv) = driver(state, connection) else {
        return job.clone();
    };
    match drv.advance(job.id, now_unix()).await {
        Ok((advanced, _)) => advanced,
        Err(_) => job.clone(),
    }
}

async fn balances(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let scope = merchant_scope(project_id);
    let http = http_client()?;
    let mut rows = Vec::new();
    let entries: Vec<_> = {
        let registry = state.wallet_registry.lock().map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "wallet registry unavailable",
            )
        })?;
        registry
            .entries_scoped(&scope)
            .filter(|entry| {
                matches!(entry.kind, WalletKind::Stablecoin { .. })
                    && entry.status == WalletStatus::Active
            })
            .cloned()
            .collect()
    };
    for entry in entries {
        let WalletKind::Stablecoin { chain } = entry.kind else {
            continue;
        };
        let mut row = json!({
            "entryId": entry.id,
            "asset": entry.currency,
            "network": chain.as_str(),
            "walletAddress": entry.identifier,
            "chainId": Value::Null,
            "tokenAddress": Value::Null,
            "decimals": Value::Null,
            "rawBalanceMinor": Value::Null,
            "availableBalanceMinor": Value::Null,
            "note": "no configured chain for this wallet on this node",
        });
        if let Some(chain_id) = chain_for_kind(&state, chain)
            && let Ok((token_addr, symbol, decimals)) = resolve_chain_token(&state, chain_id)
            && symbol == entry.currency
            && let (Ok(wallet), Ok(token)) =
                (parse_address(&entry.identifier), parse_address(&token_addr))
            && let Some(config) = state.chain_rpcs.get(&chain_id)
        {
            let raw = fetch_token_balance_minor(&http, config, &token, &wallet).await;
            let available = fetch_available_balance_minor(&http, config, &wallet, &token).await;
            row = json!({
                "entryId": entry.id,
                "asset": entry.currency,
                "network": chain.as_str(),
                "walletAddress": entry.identifier,
                "chainId": chain_id,
                "tokenAddress": token_addr,
                "decimals": decimals,
                "rawBalanceMinor": raw,
                "availableBalanceMinor": available,
                "note": if available.is_some() {
                    "available is the contract wallet's own figure: raw balance minus fees its code has accrued"
                } else {
                    "this wallet does not report an available balance; the raw balance is shown"
                },
            });
        }
        rows.push(row);
    }
    Ok(Json(json!({ "balances": rows })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateJobBody {
    wallet_entry_id: String,
    amount_minor: Option<i64>,
    percent: Option<u32>,
}

async fn create_job(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
    Json(body): Json<CreateJobBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Create, project_id).await?;
    let connection = load_connection(&state, project_id).await?;
    if connection.status != "active" {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the exchange connection is paused",
        ));
    }
    let scope = merchant_scope(project_id);
    let entry = {
        let registry = state.wallet_registry.lock().map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "wallet registry unavailable",
            )
        })?;
        registry
            .wallet_scoped(&scope, &body.wallet_entry_id)
            .cloned()
            .ok_or_else(|| {
                err(
                    StatusCode::NOT_FOUND,
                    "wallet entry not found for this merchant",
                )
            })?
    };
    let WalletKind::Stablecoin { chain } = entry.kind else {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "the source wallet must be a stablecoin wallet entry",
        ));
    };
    if entry.status != WalletStatus::Active {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the source wallet is not active",
        ));
    }
    let Some(chain_id) = chain_for_kind(&state, chain) else {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "no configured chain for this wallet on this node",
        ));
    };
    let (token_addr, symbol, decimals) = resolve_chain_token(&state, chain_id)?;
    if symbol != entry.currency {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the wallet's asset does not match the chain's configured token",
        ));
    }
    // The wallet's available balance, when it reports one:
    // percentages resolve against it, and an exact amount
    // must sit inside it (design click check 1). A wallet
    // that does not report one can still convert an exact
    // amount — the chain itself refuses an over-balance
    // transfer when the merchant signs.
    let http = http_client()?;
    let (Ok(wallet_addr), Ok(token_addr_parsed)) =
        (parse_address(&entry.identifier), parse_address(&token_addr))
    else {
        return Err(err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "wallet or token address is not a valid chain address",
        ));
    };
    let config = state.chain_rpcs.get(&chain_id).ok_or_else(|| {
        err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "no RPC configured for this chain",
        )
    })?;
    let available =
        fetch_available_balance_minor(&http, config, &wallet_addr, &token_addr_parsed).await;
    let amount_minor = match (body.amount_minor, body.percent) {
        (Some(amount), None) => {
            if amount <= 0 {
                return Err(err(StatusCode::BAD_REQUEST, "amount must be positive"));
            }
            if let Some(available) = available
                && amount > available
            {
                return Err(err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "the amount is more than the wallet's available balance",
                ));
            }
            amount
        }
        (None, Some(percent)) => {
            if percent == 0 || percent > 100 {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "percent must be between 1 and 100",
                ));
            }
            let available = available.ok_or_else(|| {
                err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "the wallet does not report an available balance, so a percentage cannot be resolved; give an exact amount",
                )
            })?;
            let resolved = i128::from(available) * i128::from(percent) / 100;
            let amount = i64::try_from(resolved).unwrap_or(0);
            if amount <= 0 {
                return Err(err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "the percentage resolves to zero",
                ));
            }
            amount
        }
        _ => {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "give exactly one of amountMinor or percent",
            ));
        }
    };
    // Daily cap (design click check 1): the central config
    // cap and the per-connection cap both apply; the lower
    // wins. Committed means conversions whose transfer was
    // submitted today (UTC) — unsigned jobs do not consume
    // cap, and a halted job's amount stays counted, because
    // the money did move.
    let caps: Vec<i64> = [
        crate::config::settings().offramp_daily_cap_minor(),
        connection.daily_cap_minor,
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Some(cap) = caps.into_iter().min() {
        let day_start_unix = now_unix().div_euclid(86_400) * 86_400;
        let day_start = time::OffsetDateTime::from_unix_timestamp(day_start_unix)
            .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
        let committed = state
            .db
            .offramp_daily_committed_minor(project_id, day_start)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        if committed + amount_minor > cap {
            return Err(err(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!(
                    "the daily conversion cap would be exceeded: cap {cap}, already converted {committed} today, this conversion {amount_minor} (smallest units)"
                ),
            ));
        }
    }
    let drv = driver(&state, &connection)?;
    let input = CreateJob {
        id: Uuid::new_v4(),
        tenant_id: claims.tenant_id,
        project_id,
        connection: ConnectionSnapshot {
            id: connection.id,
            fiat_currency: connection.fiat_currency.clone(),
            sell_rule: connection.sell_rule_typed(),
            exchange_bank_id: connection.exchange_bank_id.clone(),
        },
        wallet_entry_id: entry.id.clone(),
        wallet_address: entry.identifier.clone(),
        chain_id,
        asset: symbol.to_string(),
        network: chain.as_str().to_string(),
        decimals: u32::from(decimals),
        amount_minor,
        actor: claims.email.clone(),
    };
    let (job, call) = drv
        .create_job(input, now_unix())
        .await
        .map_err(offramp_error)?;
    // Build the calldata server-side; the browser wallet
    // only signs what it is shown.
    let (Ok(_wallet), Ok(token), Ok(deposit)) = (
        parse_address(&call.wallet_address),
        parse_address(&token_addr),
        parse_address(&call.to),
    ) else {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "address resolution failed for the transfer call",
        ));
    };
    let calldata = encode_transfer_token_calldata(
        &token,
        &deposit,
        u128::try_from(call.amount_minor).unwrap_or(0),
    );
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "job": job_json(&job),
            "transfer": {
                "walletAddress": call.wallet_address,
                "tokenAddress": token_addr,
                "to": call.to,
                "amountMinor": call.amount_minor,
                "chainId": chain_id,
                "calldata": calldata,
            },
        })),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TransferBody {
    tx_hash: String,
}

async fn submit_transfer(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, job_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<TransferBody>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Update, project_id).await?;
    let connection = load_connection(&state, project_id).await?;
    let store = state.db.offramp_store();
    let job = store
        .job(job_id)
        .await
        .map_err(offramp_error)?
        .filter(|job| job.project_id == project_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "conversion job not found"))?;
    let drv = driver(&state, &connection)?;
    let submitted = drv
        .submit_transfer(job.id, &body.tx_hash, &claims.email, now_unix())
        .await
        .map_err(offramp_error)?;
    let advanced = advance_best_effort(&state, &connection, &submitted).await;
    Ok(Json(json!({ "job": job_json(&advanced) })))
}

async fn list_jobs(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path(project_id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let stored = state
        .db
        .list_offramp_jobs(project_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let connection = state
        .db
        .offramp_connection_by_project(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut jobs = Vec::with_capacity(stored.len());
    for job in &stored {
        let shown = match &connection {
            Some(record) => advance_best_effort(&state, record, job).await,
            None => job.clone(),
        };
        jobs.push(job_json(&shown));
    }
    Ok(Json(json!({ "jobs": jobs })))
}

async fn get_job(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Path((project_id, job_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate_project(&state, &claims, Action::Read, project_id).await?;
    let store = state.db.offramp_store();
    let job = store
        .job(job_id)
        .await
        .map_err(offramp_error)?
        .filter(|job| job.project_id == project_id)
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "conversion job not found"))?;
    let shown = match state
        .db
        .offramp_connection_by_project(project_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Some(record) => advance_best_effort(&state, &record, &job).await,
        None => job,
    };
    Ok(Json(json!({ "job": job_json(&shown) })))
}

/// Operator oversight: read-only. No advance, no creation —
/// the operator can watch a merchant's conversions, never
/// run one for him.
async fn operator_jobs(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let stored = state
        .db
        .list_offramp_jobs_for_tenant(claims.tenant_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let jobs: Vec<Value> = stored.iter().map(job_json).collect();
    Ok(Json(json!({ "jobs": jobs })))
}
