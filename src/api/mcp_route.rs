//! MCP route mount (feature `mcp`, off by default).
//!
//! With the feature on, mounts rmcp's `StreamableHttpService` on
//! Axum at `/mcp` and gates it with the node's existing session
//! auth: the middleware runs `require_auth` (verified session
//! token plus live refresh family, the same check as every
//! operator route) before rmcp sees the request, and inserts the
//! verified `SessionClaims` into the request extensions. rmcp
//! surfaces those extensions to tool handlers as the HTTP request
//! parts, and every tool then runs its own Casbin check
//! (`crate::mcp_server::authorize_tool`). Unauthenticated
//! requests get the plain 401 from `require_auth`; the MCP
//! transport is never reached.
//!
//! With the feature off this module is only the identity stub
//! below, so `api::build_router` has one unconditional mount call
//! and no `/mcp` route exists at all.
//!
//! Host check: rmcp's DNS-rebinding guard defaults to localhost
//! only. When the operator configured `ALLOWED_ORIGIN`, its host
//! is added so the node answers on its real origin as well; with
//! no configured origin the SDK default stands.

use std::sync::Arc;

use axum::Router;

use super::NodeState;

#[cfg(not(feature = "mcp"))]
pub(super) fn mount_mcp_routes(
    router: Router<Arc<NodeState>>,
    _state: &Arc<NodeState>,
) -> Router<Arc<NodeState>> {
    router
}

#[cfg(feature = "mcp")]
pub(super) fn mount_mcp_routes(
    router: Router<Arc<NodeState>>,
    state: &Arc<NodeState>,
) -> Router<Arc<NodeState>> {
    use axum::middleware;
    use rmcp::transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };

    use crate::mcp_server::{validate_catalogue, McpShared, NodeMcpServer, TOOL_SPECS};

    // Fail closed: an invalid catalogue (for example a write tool
    // without an explicit scope) means no MCP route is mounted.
    if let Err(reason) = validate_catalogue(TOOL_SPECS) {
        tracing::error!(%reason, "MCP tool catalogue invalid; /mcp not mounted (fail-closed)");
        return router;
    }
    let shared = Arc::new(McpShared {
        db: state.db.clone(),
        factories: state.factories.clone(),
        chain_integrity: Arc::clone(&state.chain_integrity),
        enabled_modules: state
            .modules
            .enabled_names()
            .iter()
            .map(ToString::to_string)
            .collect(),
    });
    let mut config = StreamableHttpServerConfig::default();
    if let Some(host) = state
        .allowed_origin
        .as_deref()
        .filter(|origin| !origin.trim().is_empty())
        .and_then(origin_host)
    {
        config = config.with_allowed_hosts([
            host,
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
        ]);
    }
    let service = StreamableHttpService::new(
        move || Ok(NodeMcpServer::new(Arc::clone(&shared))),
        LocalSessionManager::default().into(),
        config,
    );
    let mcp_routes: Router<Arc<NodeState>> =
        Router::new()
            .route_service("/mcp", service)
            .layer(middleware::from_fn_with_state(
                Arc::clone(state),
                require_mcp_auth,
            ));
    router.merge(mcp_routes)
}

#[cfg(feature = "mcp")]
async fn require_mcp_auth(
    axum::extract::State(state): axum::extract::State<Arc<NodeState>>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    use super::session::require_auth;

    match require_auth(&state, req.headers()).await {
        Ok(claims) => {
            req.extensions_mut().insert(claims);
            next.run(req).await
        }
        Err(err) => err.into_response(),
    }
}

/// Extracts the host from an origin like `https://host:port` or
/// `https://host/path` without a URL library: the origin is
/// operator configuration already validated as a CORS header
/// value at router build, and anything unexpected yields `None`
/// (the SDK default then stands, fail-closed).
#[cfg(feature = "mcp")]
fn origin_host(origin: &str) -> Option<String> {
    let rest = origin.split("://").nth(1)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host.strip_prefix('[').map_or_else(
        || host.split(':').next().unwrap_or_default(),
        |rest| rest.split(']').next().unwrap_or_default(),
    );
    (!host.is_empty()).then(|| host.to_string())
}

#[cfg(all(test, feature = "mcp"))]
mod tests {
    use super::origin_host;

    #[test]
    fn origin_host_extracts_only_the_host() {
        assert_eq!(
            origin_host("https://test2.example.net"),
            Some("test2.example.net".to_string())
        );
        assert_eq!(
            origin_host("https://test2.example.net:8443/app"),
            Some("test2.example.net".to_string())
        );
        assert_eq!(
            origin_host("http://127.0.0.1:3000"),
            Some("127.0.0.1".to_string())
        );
        assert_eq!(origin_host("not-an-origin"), None);
        assert_eq!(origin_host("https://"), None);
        assert_eq!(origin_host(""), None);
    }
}
