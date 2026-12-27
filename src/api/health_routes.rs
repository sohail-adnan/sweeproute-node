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

use super::{err, extract_cookie, require_auth, NodeState};
use crate::health::{detailed_health_body, health_access, public_health_body, HealthAccess};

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
        if let Ok(Some(age)) = state.db.oldest_open_sweep_age_secs().await {
            if crate::alerts::stuck_sweep_alert(age, threshold) {
                alerts.push(crate::alerts::Alert {
                    kind: "stuck_sweep".to_string(),
                    severity: "high".to_string(),
                    message: format!("oldest open sweep is {age}s old (threshold {threshold}s)"),
                });
            }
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
