//! Per-IP HTTP rate limiting (tower-governor), feature `ratelimit`, off by
//! default. Feature off: this module and the tower-governor dependency are
//! not compiled, and the router is unchanged.
//!
//! API per docs.rs tower_governor 0.8.0: `GovernorConfigBuilder::per_second(n)`
//! replenishes ONE element every `n` seconds (it is not `n` requests per
//! second); `burst_size` is the burst allowance. The `axum` crate feature is
//! required for the 429 response conversion, and the default
//! `PeerIpKeyExtractor` requires serving with
//! `into_make_service_with_connect_info::<SocketAddr>()` (wired in `main`).
//! Peer IP only: forwarded headers are not trusted, so behind a reverse
//! proxy all clients share the proxy bucket until a trusted-proxy extractor
//! is configured deliberately.
//!
//! This layer complements, and does not replace, the keyed
//! `sweeproute_core::ratelimit::RateLimiter` checks in `api::session`
//! (per-user/per-action auth limits, including the stricter sensitive-auth
//! limit). Those stay compiled in every build, including feature-off.

use std::{sync::Arc, time::Duration};

use axum::Router;
use tower_governor::{governor::GovernorConfigBuilder, GovernorLayer};

/// Burst allowance per peer IP.
pub(crate) const BURST_SIZE: u32 = 60;
/// Seconds to replenish one element: burst 60, then a sustained 60/minute,
/// matching the node's existing 60-per-60s general limit.
pub(crate) const REPLENISH_SECS: u64 = 1;

/// Attach the governor layer to `router` (called from `api::build_router`)
/// and spawn the periodic eviction of idle per-IP buckets recommended by
/// the tower-governor docs so storage cannot grow without bound.
pub(crate) fn attach<S>(router: Router<S>) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    attach_with(router, BURST_SIZE, REPLENISH_SECS)
}

fn attach_with<S>(router: Router<S>, burst_size: u32, replenish_secs: u64) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let config = Arc::new(
        GovernorConfigBuilder::default()
            .per_second(replenish_secs)
            .burst_size(burst_size)
            // No new panic path (quality-gate ratchet): on an invalid
            // static config, fall back to the crate's default preset
            // (burst 8, one element per 500ms) rather than no limiting.
            .finish()
            .unwrap_or_default(),
    );
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        let limiter = config.limiter().clone();
        handle.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tick.tick().await;
                limiter.retain_recent();
            }
        });
    }
    router.layer(GovernorLayer::new(config))
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use axum::{
        body::Body,
        extract::ConnectInfo,
        http::{Request, StatusCode},
        routing::get,
        Router,
    };
    use tower::ServiceExt;

    use super::attach_with;

    fn request(peer: SocketAddr) -> Request<Body> {
        let mut req = Request::builder()
            .uri("/")
            .body(Body::empty())
            .expect("request");
        req.extensions_mut().insert(ConnectInfo(peer));
        req
    }

    #[tokio::test]
    async fn burst_exceeded_returns_429_and_other_ip_unaffected() {
        // Burst 3, one element replenished every 60s: the 4th rapid request
        // from one peer IP must be 429, a different peer IP still succeeds.
        let app = attach_with(Router::new().route("/", get(|| async { "ok" })), 3, 60);
        let peer: SocketAddr = "127.0.0.1:12345".parse().expect("addr");
        for i in 0..3 {
            let resp = app.clone().oneshot(request(peer)).await.expect("response");
            assert_eq!(resp.status(), StatusCode::OK, "request {i} within burst");
        }
        let resp = app.clone().oneshot(request(peer)).await.expect("response");
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(
            resp.headers().contains_key("retry-after")
                || resp.headers().contains_key("x-ratelimit-after")
        );
        let other: SocketAddr = "127.0.0.2:12345".parse().expect("addr");
        let resp = app.oneshot(request(other)).await.expect("response");
        assert_eq!(resp.status(), StatusCode::OK, "limit is per peer IP");
    }
}
