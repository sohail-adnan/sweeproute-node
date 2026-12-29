//! Smart Bridge HTTP handlers (feature `smart-bridge`, off
//! by default).
//!
//! Wiring for the merged quote-validation boundary in
//! `crate::smart_bridge` (PR 224). Rules kept from the
//! boundary:
//! - `validate_quote` is the single gate: the handler builds
//!   a `BridgeQuote` from the request and passes it through
//!   validation with the default operator policy (spread cap
//!   50 bps, quote window 900 s). There is no other path and
//!   no execution route in this packet: a validated quote is
//!   not a bridge execution and marks nothing paid.
//! - The response returns only the validated spread — the
//!   spread recomputed from the amounts inside
//!   `validate_quote` — plus the validation time and the
//!   test-only flag. The provider-reported spread is never
//!   echoed back, so a caller cannot act on the untrusted
//!   field by mistake.
//! - Both routes are Casbin-gated (`crate::rbac`, resource
//!   `smart_bridge`) in the tenant domain, so only root /
//!   `operator_admin` policies pass.

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::session::{err, require_auth};
use super::NodeState;
use crate::auth::SessionClaims;
use crate::rbac::{authorize_tenant, Action, Resource};
use crate::smart_bridge::{validate_quote, BridgeError, BridgePolicy, BridgeQuote};

pub(super) fn mount_smart_bridge_routes(
    router: axum::Router<Arc<NodeState>>,
) -> axum::Router<Arc<NodeState>> {
    router
        .route("/api/smart-bridge/policy", axum::routing::get(get_policy))
        .route(
            "/api/smart-bridge/quotes/validate",
            axum::routing::post(validate_quote_route),
        )
}

async fn gate(
    state: &NodeState,
    claims: &SessionClaims,
    action: Action,
) -> Result<(), (StatusCode, Json<Value>)> {
    if authorize_tenant(&state.db, claims, Resource::SmartBridge, action).await {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "insufficient role"))
    }
}

fn bridge_error(error: &BridgeError) -> (StatusCode, Json<Value>) {
    let status = match error {
        BridgeError::InvalidAmount(_) => StatusCode::BAD_REQUEST,
        BridgeError::ZeroAmountIn
        | BridgeError::ZeroAmountOut
        | BridgeError::AmountsInconsistent
        | BridgeError::SpreadAboveCap(_)
        | BridgeError::ReportedSpreadAboveCap(_)
        | BridgeError::QuoteExpired
        | BridgeError::QuoteExpiryTooFar => StatusCode::UNPROCESSABLE_ENTITY,
    };
    err(status, error.to_string())
}

// The validation time comes from the shared clock adapter
// (`crate::signed_config::unix_now`), the same one the other
// API handlers use: this file declares no clock effect of
// its own for the module-effects gate.

/// The operator policy every quote is validated against.
pub(super) async fn get_policy(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Read).await?;
    let policy = BridgePolicy::default();
    Ok(Json(json!({
        "maxSpreadBps": policy.max_spread_bps,
        "maxQuoteWindowSecs": policy.max_quote_window_secs,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct QuoteBody {
    amount_in: String,
    amount_out_min: String,
    provider_fee: String,
    reported_spread_bps: u16,
    expiry_ts: u64,
    provider: String,
}

/// Validate one provider quote. On success the response is
/// the validated spread only (recomputed from the amounts),
/// the validation time and whether the quote is a test-only
/// mock. On failure the quote is refused and nothing is
/// executed or marked paid.
pub(super) async fn validate_quote_route(
    State(state): State<Arc<NodeState>>,
    headers: HeaderMap,
    Json(body): Json<QuoteBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let claims = require_auth(&state, &headers).await?;
    gate(&state, &claims, Action::Create).await?;
    let quote = BridgeQuote {
        amount_in: body.amount_in,
        amount_out_min: body.amount_out_min,
        provider_fee: body.provider_fee,
        reported_spread_bps: body.reported_spread_bps,
        expiry_ts: body.expiry_ts,
        provider: body.provider,
    };
    let validated = validate_quote(
        &quote,
        &BridgePolicy::default(),
        crate::signed_config::unix_now(),
    )
    .map_err(|e| bridge_error(&e))?;
    Ok(Json(json!({
        "effectiveSpreadBps": validated.effective_spread_bps(),
        "validatedAtTs": validated.validated_at_ts(),
        "testOnly": validated.is_test_only(),
        "provider": validated.quote().provider,
    })))
}
