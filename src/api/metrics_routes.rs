//! Authenticated Prometheus `/metrics` route and RED recording
//! middleware (feature `telemetry-export`, default off).
//!
//! Fail-closed at every step: no valid operator session -> 401 (from
//! `require_auth`); quota exhausted -> 429; recorder unavailable ->
//! 503. The body is the real recorded registry, never a stub. Without
//! the feature, the mount is a no-op and the middleware only forwards
//! the request, so the route does not exist in default builds.

use std::sync::Arc;

#[cfg(feature = "telemetry-export")]
use axum::http::HeaderMap;
use axum::{response::Response, Router};

use super::NodeState;
#[cfg(feature = "telemetry-export")]
use super::{err, require_auth};

/// Mount `/metrics` only in `telemetry-export` builds.
pub fn mount_metrics_routes(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    #[cfg(feature = "telemetry-export")]
    {
        router.route("/metrics", axum::routing::get(metrics_handler))
    }
    #[cfg(not(feature = "telemetry-export"))]
    {
        router
    }
}

/// Record RED metrics for every request (no-op without
/// `telemetry-export`). Labels are method + status class only: raw
/// paths/ids would leak merchant/invoice identifiers and explode
/// label cardinality.
pub async fn metrics_middleware(
    req: axum::http::Request<axum::body::Body>,
    next: axum::middleware::Next,
) -> Response {
    #[cfg(feature = "telemetry-export")]
    let start = std::time::Instant::now();
    #[cfg(feature = "telemetry-export")]
    let method = req.method().to_string();
    let response = next.run(req).await;
    #[cfg(feature = "telemetry-export")]
    crate::observability::metrics::record_http(
        &method,
        response.status().as_u16(),
        start.elapsed(),
    );
    response
}

#[cfg(feature = "telemetry-export")]
async fn metrics_handler(
    axum::extract::State(state): axum::extract::State<Arc<NodeState>>,
    headers: HeaderMap,
) -> Result<String, (axum::http::StatusCode, axum::Json<serde_json::Value>)> {
    require_auth(&state, &headers).await?;
    if !crate::observability::exporters::shared_quota().check(0) {
        return Err(err(
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            "metrics quota exceeded",
        ));
    }
    crate::observability::exporters::render_prometheus().map_err(|e| {
        err(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            &format!("metrics unavailable: {e}"),
        )
    })
}
