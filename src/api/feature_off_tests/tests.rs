//! Feature-off route proofs, split out of `api::tests` for
//! the file line cap: in a build without the named feature
//! the module is not compiled in, so none of its routes may
//! exist, and no SPA fallback may mask a missing route behind
//! an index page.

use std::sync::Arc;

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};

/// Feature-off proof for the Shopify product integration: in a
/// build without the `shopify` feature the module is not
/// compiled in, so none of its routes exist. The router here
/// runs with every optional module off, so no SPA fallback can
/// mask a missing route behind an index page.
#[cfg(not(feature = "shopify"))]
#[tokio::test]
async fn shopify_routes_absent_when_feature_off() {
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(60, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        vec![0; 32],
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.modules = sweeproute_modules::ModuleSet::minimal();
    let (base, server) = start_test_server(state).await;
    let client = reqwest::Client::new();
    for (method, path) in [
        ("GET", "/api/shopify/install"),
        ("GET", "/api/shopify/oauth/callback"),
        ("POST", "/api/shopify/token-exchange"),
        ("POST", "/api/shopify/token-refresh"),
        ("POST", "/api/shopify/link"),
        ("POST", "/api/shopify/webhook"),
        ("GET", "/api/shopify/status"),
        ("GET", "/shopify/status"),
    ] {
        let response = match method {
            "GET" => client.get(format!("{base}{path}")).send().await,
            _ => client.post(format!("{base}{path}")).send().await,
        }
        .expect("feature-off probe");
        assert_eq!(
            response.status(),
            reqwest::StatusCode::NOT_FOUND,
            "{method} {path} must not exist without the shopify feature"
        );
    }
    server.abort();
    let _ = std::fs::remove_dir_all(secrets_dir);
}
