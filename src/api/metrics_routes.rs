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

/// CORS layer for the API router (moved from `api.rs` for the
/// file-size ratchet; behaviour unchanged). Only the single
/// configured origin is allowed; no origin configured means no
/// CORS allowance, and a wildcard is never emitted.
pub fn cors_layer(allowed_origin: Option<&str>) -> tower_http::cors::CorsLayer {
    use axum::http::HeaderValue;
    use tower_http::cors::CorsLayer;
    match allowed_origin.filter(|s| !s.trim().is_empty()) {
        Some(o) => o
            .parse::<HeaderValue>()
            .map_or_else(|_| CorsLayer::new(), |hv| CorsLayer::new().allow_origin(hv)),
        None => CorsLayer::new(), // No wildcard CORS `*`
    }
}

/// Security response headers for every API response
/// (moved from `api.rs` for the file-size ratchet; the
/// header set is unchanged).
pub async fn add_security_headers(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    h.insert(
        axum::http::header::X_FRAME_OPTIONS,
        axum::http::HeaderValue::from_static("DENY"),
    );
    h.insert(
        axum::http::header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        axum::http::HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'"),
    );
    resp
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
