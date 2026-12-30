//! Dashboard overview and escrow read handlers (split from `api.rs`
//! for the C16 line-cap ratchet and the C28 modular rework; behaviour
//! unchanged by the move). The overview route mounts only with the
//! dashboard module and the escrow route only with the escrow module.

use std::sync::Arc;

#[cfg(feature = "dashboard")]
use axum::http::Uri;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
#[cfg(feature = "dashboard")]
use rust_embed::Embed;
use serde_json::{json, Value};

use super::{err, require_auth, NodeState};
#[cfg(feature = "escrow")]
use super::{fetch_pending_escrow, format_eip55, parse_address, resolve_chain_token};

/// One dashboard authorization decision for both read handlers:
/// the rbac dashboard rule (operator grant, or a recognized
/// tenant role reading its own tenant's data), else 403.
async fn require_dashboard_read(
    state: &NodeState,
    claims: &crate::auth::SessionClaims,
) -> Result<(), (StatusCode, Json<Value>)> {
    if crate::rbac::authorize_dashboard_read(&state.db, claims).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

#[cfg_attr(not(feature = "dashboard"), allow(dead_code))]
pub(super) async fn overview(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_dashboard_read(&state, &claims).await?;
    let tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let projects = state
        .db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let payments = state
        .db
        .list_payments(claims.tenant_id, 50)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    // Current user for the dashboard shell, derived from the session
    // claims on this authenticated call so the browser stores no user
    // or signed-in flag. Two-factor state comes from the user row.
    let totp_enabled = state
        .db
        .find_user_by_email(&claims.email)
        .await
        .ok()
        .flatten()
        .is_some_and(|u| u.totp_enabled);
    Ok(Json(json!({
        "user": { "id": claims.user_id, "email": claims.email, "role": claims.role, "totpEnabled": totp_enabled },
        "tenant": tenant,
        "projectCount": projects.len(),
        "recentPaymentCount": payments.len(),
        "cloud": if state.modules.is_enabled(sweeproute_modules::Module::ConfigSync) { serde_json::to_value(state.cloud.probe().await).unwrap_or_else(|_| json!({"mode": "standalone", "healthy": false})) } else { json!({"mode": "standalone", "healthy": false, "activeEndpoint": null, "endpoints": []}) },
        "defaultFeeModel": "$1.00 USDT/USDC + 1.0% (salt-committed)"
    })))
}

#[cfg(feature = "escrow")]
/// GET /api/escrow (issue #122, C18.E1): pendingEscrow[beneficiary] per
/// configured chain/factory for tenant beneficiary wallets. Read-only
/// eth_call via node-configured RPC; pending is null (never invented)
/// when no RPC is configured or the read fails.
pub(super) async fn escrow_rows(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_dashboard_read(&state, &claims).await?;
    let tenant = state
        .db
        .get_tenant(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "tenant not found"))?;
    let projects = state
        .db
        .list_projects(claims.tenant_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut beneficiaries: Vec<(String, String)> = Vec::new();
    for proj in &projects {
        let addr = proj.recipient_address.to_lowercase();
        if !beneficiaries.iter().any(|(a, _)| *a == addr) {
            beneficiaries.push((addr, format!("Project {}", proj.name)));
        }
    }
    let op = tenant.operator_collector.to_lowercase();
    if op != "0x0000000000000000000000000000000000000000"
        && !beneficiaries.iter().any(|(a, _)| *a == op)
    {
        beneficiaries.push((op, "Operator collector".to_string()));
    }
    beneficiaries.truncate(20);
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut chains: Vec<u64> = state.factories.keys().copied().collect();
    chains.sort_unstable();
    let mut rows = Vec::new();
    for chain_id in chains {
        let factory = state.factories[&chain_id];
        let rpc_chain_error = match state.chain_rpcs.get(&chain_id) {
            Some(cfg) => crate::escrow::verify_rpc_chain_id(&http, &cfg.rpc_urls, chain_id)
                .await
                .err(),
            None => None,
        };
        let (symbol, decimals) = match resolve_chain_token(&state, chain_id) {
            Ok((_, sym, dec)) => (sym, dec),
            Err(_) => ("USDT", 18),
        };
        for (addr, label) in &beneficiaries {
            let beneficiary = parse_address(addr)
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            let (pending, rpc_configured, read_error) = match state.chain_rpcs.get(&chain_id) {
                Some(_) if rpc_chain_error.is_some() => (None, true, rpc_chain_error.clone()),
                Some(cfg) => {
                    match fetch_pending_escrow(
                        &http,
                        &cfg.rpc_urls,
                        chain_id,
                        &factory,
                        &beneficiary,
                    )
                    .await
                    {
                        Ok(v) => (Some(v), true, None),
                        Err(e) => (None, true, Some(e)),
                    }
                }
                None => (None, false, None),
            };
            rows.push(json!({
                "chainId": chain_id,
                "factory": format_eip55(&factory),
                "beneficiary": format_eip55(&beneficiary),
                "label": label,
                "tokenSymbol": symbol,
                "tokenDecimals": decimals,
                "pending": pending,
                "rpcConfigured": rpc_configured,
                "readError": read_error,
            }));
        }
    }
    Ok(Json(json!({ "rows": rows })))
}

#[cfg(feature = "dashboard")]
#[derive(Embed)]
#[folder = "web/dist/"]
struct WebAssets;

#[cfg(feature = "dashboard")]
pub(super) async fn serve_spa(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    // OWASP LOW-6 (2026-12-29): an unknown API path is not a page
    // route. Answer 404 in the shared error shape instead of
    // serving the SPA shell with 200, which hid dead API routes
    // and confused API clients.
    if path == "api" || path.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "route not found" })),
        )
            .into_response();
    }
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
                mime_guess::from_path(path)
                    .first_or_octet_stream()
                    .to_string()
            };
            ([(header::CONTENT_TYPE, mime)], content.data).into_response()
        }
        None => (StatusCode::NOT_FOUND, "UI asset not found").into_response(),
    }
}
