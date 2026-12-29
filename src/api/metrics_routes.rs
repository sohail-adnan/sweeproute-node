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
use axum::{
    response::{IntoResponse, Response},
    Router,
};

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

/// Substrings that mark a response body as leaking parser or
/// database internals (OWASP LOW-4, 2026-12-29 test). A body
/// carrying any of these is never sent to a client; it is
/// replaced by the one shared error shape with a generic
/// message, and the original is only logged server-side.
const INTERNAL_LEAK_MARKERS: [&str; 6] = [
    "Failed to deserialize",
    "Failed to parse",
    "at line ",
    "at column",
    "error returned from database",
    "sqlx::",
];

pub fn leaks_internals(text: &str) -> bool {
    INTERNAL_LEAK_MARKERS.iter().any(|m| text.contains(m))
}

fn shared_error_response(status: axum::http::StatusCode, message: &str) -> Response {
    (status, axum::Json(serde_json::json!({ "error": message }))).into_response()
}

/// Replace a leaking error body with the shared error shape.
/// Plain-text bodies are framework extractor rejections (their
/// text is serde/axum parser detail); JSON 500 bodies keep
/// their shape but a leaking message becomes `internal error`.
async fn sanitize_error_body(resp: Response) -> Response {
    let status = resp.status();
    if !status.is_client_error() && !status.is_server_error() {
        return resp;
    }
    let content_type = resp
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let is_plain = content_type.starts_with("text/plain");
    let is_json = content_type.contains("json");
    if !is_plain && !(is_json && status.is_server_error()) {
        return resp;
    }
    let (parts, body) = resp.into_parts();
    let bytes = match axum::body::to_bytes(body, 64 * 1024).await {
        Ok(b) => b,
        Err(_) => {
            return shared_error_response(status, "invalid request body");
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    if is_plain && leaks_internals(&text) {
        tracing::warn!(status = %status, "sanitised parser error response");
        return shared_error_response(status, "invalid request body");
    }
    if is_json && status.is_server_error() && leaks_internals(&text) {
        tracing::error!(status = %status, "sanitised internal error response");
        return shared_error_response(status, "internal error");
    }
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

/// Security response headers for every API response
/// (moved from `api.rs` for the file-size ratchet; the
/// header set is unchanged). HSTS added 2026-12-29
/// (OWASP LOW-5): the node is only ever served over HTTPS
/// through the tunnel/proxy, so pinning HTTPS is safe.
pub async fn add_security_headers(resp: Response) -> Response {
    let mut resp = sanitize_error_body(resp).await;
    let h = resp.headers_mut();
    h.insert(
        axum::http::header::STRICT_TRANSPORT_SECURITY,
        axum::http::HeaderValue::from_static("max-age=31536000; includeSubDomains"),
    );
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
