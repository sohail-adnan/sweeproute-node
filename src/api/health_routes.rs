//! Health and cloud-status routes, split out of `api.rs` so that
//! file stays under its quality-gate line cap (cap only ratchets
//! down). Behaviour is unchanged: public health is minimal, detail
//! and cloud topology require a valid session (C15).

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};

use super::{err, extract_cookie, require_auth, require_tenant_perm, NodeState};
use crate::health::{detailed_health_body, health_access, public_health_body, HealthAccess};
#[cfg(feature = "search")]
#[path = "search_routes.rs"]
mod search_routes;
#[cfg(feature = "analytics")]
use axum::extract::Query;

/// C15: public health is exactly `{"status":"ok"}` (minimal 503 body when
/// the database is down). Component detail requires a valid session;
/// supplied-but-invalid credentials are rejected, never downgraded.
pub(super) async fn health(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    let has_credentials =
        headers.contains_key("authorization") || extract_cookie(&headers, "sr_session").is_some();
    let access = health_access(
        has_credentials,
        has_credentials && require_auth(&state, &headers).await.is_ok(),
    );
    if access == HealthAccess::Reject {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "invalid or expired session token",
        ));
    }
    let db_ok = state.db.health().await;
    let code = if db_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = match access {
        HealthAccess::Detailed => {
            let chains: Vec<u64> = state.factories.keys().copied().collect();
            detailed_health_body(db_ok, &chains)
        }
        _ => public_health_body(db_ok),
    };
    Ok((code, Json(body)))
}

/// C15: cloud endpoint URLs are internal topology; authenticated only.
#[cfg_attr(not(feature = "config-sync"), allow(dead_code))]
pub(super) async fn cloud_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;
    Ok(Json(json!(state.cloud.probe().await)))
}

/// Backup module status; authenticated only (paths and timing are
/// internal topology, same rule as cloud status, C15).
#[cfg(feature = "backup")]
pub(super) async fn backup_status(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;
    Ok(Json(json!(crate::backup::current_backup_status())))
}

/// Alerts module: current operator alerts; authenticated only.
#[cfg(feature = "alerts")]
pub(super) async fn alerts(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let _claims = require_auth(&state, &headers).await?;
    let mut alerts = {
        let integrity = crate::integrity::read_chain_integrity(&state.chain_integrity);
        crate::alerts::evaluate_alerts(&integrity)
    };
    #[cfg(feature = "sweeper")]
    {
        let threshold = crate::alerts::stuck_sweep_threshold_secs();
        if let Ok(Some(age)) = state.db.oldest_open_sweep_age_secs().await
            && crate::alerts::stuck_sweep_alert(age, threshold)
        {
            alerts.push(crate::alerts::Alert {
                kind: "stuck_sweep".to_string(),
                severity: "high".to_string(),
                message: format!("oldest open sweep is {age}s old (threshold {threshold}s)"),
            });
        }
    }
    #[cfg(feature = "backup")]
    {
        let backup = crate::backup::current_backup_status();
        if let Some(alert) =
            crate::alerts::backup_alert(backup.fresh, backup.verified, &backup.detail)
        {
            alerts.push(alert);
        }
    }
    Ok(Json(json!({ "alerts": alerts })))
}

/// C30: operator veto of a pending platform collector change.
/// Root/operator-admin session only; the veto actor is the session
/// user, never a claimed name in the body.
#[cfg_attr(not(feature = "config-sync"), allow(dead_code))]
pub(super) async fn veto_platform_collector(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        crate::rbac::Resource::Collector,
        crate::rbac::Action::Approve,
        "platform collector veto requires root or operator_admin",
    )
    .await?;
    let chain_id = body
        .get("chainId")
        .and_then(Value::as_u64)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "chainId is required"))?;
    let epoch = body
        .get("epoch")
        .and_then(Value::as_u64)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "epoch is required"))?;
    state
        .signed_config
        .veto_collector_change(
            chain_id,
            epoch,
            &claims.user_id.to_string(),
            crate::signed_config::unix_now(),
        )
        .map_err(|e| err(StatusCode::CONFLICT, e))?;
    Ok(Json(
        json!({ "vetoed": true, "chainId": chain_id, "epoch": epoch }),
    ))
}

/// C30: append-only platform collector audit log, operator only.
#[cfg_attr(not(feature = "config-sync"), allow(dead_code))]
pub(super) async fn platform_collector_audit(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        crate::rbac::Resource::Collector,
        crate::rbac::Action::Read,
        "platform collector audit requires root or operator_admin",
    )
    .await?;
    let text = state
        .signed_config
        .collector_audit_text()
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let entries: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    Ok(Json(json!({ "entries": entries })))
}

/// C31: Safe Transaction Builder bundle for the pending collector
/// change. Root/operator-admin session only. The Safe address comes
/// from the central config (`PLATFORM_SAFE_COLLECTOR`); the node
/// never talks to a Safe API and holds no Safe key.
#[cfg_attr(not(feature = "config-sync"), allow(dead_code))]
pub(super) async fn platform_collector_safe_proposal(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    require_tenant_perm(
        &state,
        &claims,
        crate::rbac::Resource::Collector,
        crate::rbac::Action::Read,
        "platform collector safe proposal requires root or operator_admin",
    )
    .await?;
    let chain_id = body
        .get("chainId")
        .and_then(Value::as_u64)
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "chainId is required"))?;
    let safe = crate::config::settings()
        .platform_safe_collector
        .clone()
        .ok_or_else(|| {
            err(
                StatusCode::CONFLICT,
                "PLATFORM_SAFE_COLLECTOR is not configured",
            )
        })?;
    let created_at_ms = crate::signed_config::unix_now().saturating_mul(1000);
    let bundle = state
        .signed_config
        .safe_proposal_for_pending(chain_id, &safe, created_at_ms)
        .map_err(|e| err(StatusCode::CONFLICT, e))?
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "no pending collector change for this chain",
            )
        })?;
    Ok(Json(
        json!({ "chainId": chain_id, "safe": safe, "proposal": bundle }),
    ))
}

/// Config-sync routes (cloud status plus C30 collector veto/audit
/// and the C31 Safe proposal), mounted only with the config-sync
/// module.
pub(super) fn mount_config_sync_routes(
    router: axum::Router<std::sync::Arc<NodeState>>,
) -> axum::Router<std::sync::Arc<NodeState>> {
    use axum::routing::{get, post};
    router
        .route("/api/cloud/status", get(cloud_status))
        .route(
            "/api/platform-collector/veto",
            post(veto_platform_collector),
        )
        .route(
            "/api/platform-collector/audit",
            get(platform_collector_audit),
        )
        .route(
            "/api/platform-collector/safe-proposal",
            post(platform_collector_safe_proposal),
        )
}

/// Mount the analytics funnel route only in `analytics` builds while
/// the module is enabled (C28: a disabled module answers 404).
pub(super) fn mount_analytics_routes(
    router: axum::Router<Arc<NodeState>>,
    #[cfg_attr(not(feature = "analytics"), allow(unused_variables))]
    modules: sweeproute_modules::ModuleSet,
) -> axum::Router<Arc<NodeState>> {
    #[cfg(feature = "analytics")]
    if modules.is_enabled(sweeproute_modules::Module::Analytics) {
        return router
            .route("/api/analytics/funnel", axum::routing::get(analytics_get))
            .route("/api/analytics/totals", axum::routing::get(analytics_get));
    }
    router
}

pub(super) fn mount_optional_routes(
    router: axum::Router<Arc<NodeState>>,
    modules: sweeproute_modules::ModuleSet,
) -> axum::Router<Arc<NodeState>> {
    let router = mount_analytics_routes(router, modules);
    #[cfg(feature = "search")]
    let router = search_routes::mount_search_routes(router, modules);
    router
}

/// The analytics handlers' shared failure shape: a failed engine
/// or database read is a 500 in the shared error body.
#[cfg(feature = "analytics")]
fn analytics_server_error(e: &dyn std::fmt::Display) -> (StatusCode, Json<Value>) {
    err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

/// The one analytics GET handler, mounted on both analytics
/// routes: the funnel (created -> paid -> swept) and the N-UI1
/// ranged totals. Both computations are scoped to the caller's
/// tenant only (`claims.tenant_id`); there is no parameter in
/// either route that can widen them to another tenant, and a
/// `projectId` can only narrow the totals to one of the caller's
/// own projects — a foreign project id matches no rows and
/// returns empty groups. The totals range is a view control
/// (`7d`, `30d`, `90d`, `all`); nothing about it is stored.
#[cfg(feature = "analytics")]
async fn analytics_get(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    uri: axum::http::Uri,
    Query(query): Query<crate::analytics::FunnelQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    if uri.path() == "/api/analytics/totals" {
        let days = crate::analytics::parse_range(query.range.as_deref())
            .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
        let groups = crate::analytics::query_totals(
            &state.db,
            crate::analytics::TotalsRequest {
                tenant_id: claims.tenant_id,
                project_id: query.project_id,
                days,
                now: time::OffsetDateTime::now_utc(),
            },
        )
        .await
        .map_err(|e| analytics_server_error(&e))?;
        return Ok(Json(json!({
            "rangeDays": days,
            "groups": groups
        })));
    }
    let days = query.days.unwrap_or(30).clamp(1, 365);
    let period_end = time::OffsetDateTime::now_utc();
    let period_start = period_end - time::Duration::days(days);
    let funnel_data = crate::analytics::query_funnel_data(
        &state.db,
        claims.tenant_id,
        query.project_id,
        query.chain_id,
        query.token_address.as_deref(),
        period_start,
        period_end,
    )
    .await
    .map_err(|e| analytics_server_error(&e))?;
    Ok(Json(json!({
        "funnel": funnel_data,
        "periodStart": period_start,
        "periodEnd": period_end,
        "days": days
    })))
}
