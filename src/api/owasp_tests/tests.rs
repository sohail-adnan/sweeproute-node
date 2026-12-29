//! OWASP LOW regression tests (2026-12-29 test round).

use serde_json::Value;

use super::{start_test_server, test_state};
use crate::api::RateLimiter;

/// OWASP LOW-4/5/6 (2026-12-29): unknown API paths answer 404 in
/// the shared JSON error shape (never the SPA shell), real page
/// routes still serve the SPA, every response carries HSTS, and
/// a malformed JSON body answers the shared shape with no
/// parser internals (no serde text, no line/column positions).
#[tokio::test]
async fn owasp_low_spa_fallback_security_headers_and_error_shape() {
    let (state, secrets_dir) = test_state(
        RateLimiter::new(100, 60),
        RateLimiter::new(100, 60),
        vec![0; 32],
    );
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();

    let resp = client
        .get(format!("{base}/api/no-such-route"))
        .send()
        .await
        .expect("unknown api path");
    assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);
    assert!(
        resp.headers()
            .get("strict-transport-security")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("max-age=31536000")),
        "HSTS header must be present"
    );
    let body: Value = resp.json().await.expect("404 body is JSON");
    assert_eq!(body["error"], "route not found");

    let resp = client
        .get(format!("{base}/some-page-route"))
        .send()
        .await
        .expect("spa page route");
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let text = resp.text().await.expect("spa body");
    assert!(text.contains('<'), "SPA shell must still be served: {text}");

    let resp = client
        .post(format!("{base}/api/auth/login"))
        .header("content-type", "application/json")
        .body("{not json")
        .send()
        .await
        .expect("malformed login body");
    assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
    let text = resp.text().await.expect("error body");
    assert!(
        !text.contains("at line") && !text.contains("at column") && !text.contains("Failed to"),
        "parser internals must not leak: {text}"
    );
    let body: Value = serde_json::from_str(&text).expect("error body is the shared JSON shape");
    assert_eq!(body["error"], "invalid request body");

    server.abort();
    let _ = std::fs::remove_dir_all(secrets_dir);
}

/// OWASP LOW-4 pure rule: only bodies carrying a leak marker are
/// treated as internal leaks.
#[test]
fn owasp_low_leak_markers() {
    use crate::api::metrics_routes::leaks_internals;
    assert!(leaks_internals(
        "Failed to deserialize the JSON body into the target type: x at line 1 column 2"
    ));
    assert!(leaks_internals(
        "error returned from database: duplicate key"
    ));
    assert!(!leaks_internals("invalid credentials"));
    assert!(!leaks_internals("route not found"));
}
