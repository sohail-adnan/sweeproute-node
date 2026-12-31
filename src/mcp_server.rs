//! Model Context Protocol server (feature `mcp`, off by default).
//!
//! Library: rmcp `=3.17.1` (Apache-2.0), the official Rust MCP SDK.
//! rmcp owns the whole protocol: the `#[tool]` / `#[tool_router]` /
//! `#[tool_handler]` macros build the tool router and the
//! `ServerHandler` wiring, and `StreamableHttpService` (mounted in
//! `api::mcp_route`) is the Streamable HTTP transport. This file is
//! only tool definitions plus Casbin glue; no MCP protocol code is
//! hand-rolled here.
//!
//! Scope, stated plainly:
//! - Every tool is read-only. A write tool may only enter the
//!   catalogue with an explicit scope string and a non-read action;
//!   [`validate_catalogue`] refuses anything else, and the shipped
//!   catalogue contains no write tool at all.
//! - Every tool call is Casbin-checked through `crate::rbac`
//!   (`authorize_tenant` for tenant-domain tools, `authorize_project`
//!   for project-domain tools, which additionally requires a
//!   membership row). Unknown tools, missing session claims and
//!   unknown roles all deny by default.
//! - No tool returns a secret value, a secret reference, an API-key
//!   hash or a private key, and no tool moves money: the four tools
//!   read node status, projects and payment records only.

use std::collections::HashMap;
use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::Extension;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler};
use serde::Deserialize;
use serde_json::{json, Value};
use sweeproute_core::evm::{format_eip55, Address};
use uuid::Uuid;

use crate::auth::SessionClaims;
use crate::db::NodeDb;
use crate::integrity::{read_chain_integrity, ChainIntegrityMap};
use crate::rbac::{self, Action, Resource};

/// Which Casbin domain a tool is checked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolDomain {
    /// The caller's tenant domain (`tenant:{tenant_id}`).
    Tenant,
    /// A project domain (`tenant:{tenant_id}:project:{project_id}`);
    /// the tool call must carry that project id.
    Project,
}

/// One catalogue entry: the single source for a tool's Casbin check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub resource: Resource,
    pub action: Action,
    pub domain: ToolDomain,
    /// Write tools are never the default: `write` is true only for a
    /// tool that changes state, and then `scope` must name the
    /// explicit scope that allows it.
    pub write: bool,
    pub scope: Option<&'static str>,
}

const fn read_tool(name: &'static str, resource: Resource, domain: ToolDomain) -> ToolSpec {
    ToolSpec {
        name,
        resource,
        action: Action::Read,
        domain,
        write: false,
        scope: None,
    }
}

/// The shipped tool catalogue. All four tools are read-only.
pub const TOOL_SPECS: &[ToolSpec] = &[
    read_tool("node_status", Resource::Project, ToolDomain::Tenant),
    read_tool("list_projects", Resource::Project, ToolDomain::Tenant),
    read_tool("get_project", Resource::Project, ToolDomain::Project),
    read_tool(
        "list_project_payments",
        Resource::Invoice,
        ToolDomain::Project,
    ),
];

/// Looks up one tool in the catalogue; unknown names deny.
#[must_use]
pub fn spec_for(name: &str) -> Option<&'static ToolSpec> {
    TOOL_SPECS.iter().find(|spec| spec.name == name)
}

/// Catalogue rules, enforced at startup of the tests and usable by
/// any future packet: names are unique, a read tool is never marked
/// write, and a write tool needs an explicit non-empty scope and a
/// non-read action (read-only by default).
pub fn validate_catalogue(specs: &[ToolSpec]) -> Result<(), String> {
    for (index, spec) in specs.iter().enumerate() {
        if spec.name.is_empty() {
            return Err("tool with an empty name".to_string());
        }
        if specs[index + 1..]
            .iter()
            .any(|other| other.name == spec.name)
        {
            return Err(format!("duplicate tool name: {}", spec.name));
        }
        if spec.write {
            match spec.scope {
                Some(scope) if !scope.is_empty() => {}
                _ => {
                    return Err(format!("write tool {} has no explicit scope", spec.name));
                }
            }
            if spec.action == Action::Read {
                return Err(format!(
                    "write tool {} must not use the read action",
                    spec.name
                ));
            }
        } else if spec.action != Action::Read {
            return Err(format!(
                "tool {} is not marked write but uses a non-read action",
                spec.name
            ));
        }
    }
    Ok(())
}

/// Casbin check for one tool call, reusing the `crate::rbac`
/// patterns: typed `Resource` / `Action`, tenant and project
/// domains, deny by default (unknown tool, missing project id for a
/// project tool, unknown role, or no membership row all deny).
pub async fn authorize_tool(
    db: &NodeDb,
    claims: &SessionClaims,
    tool_name: &str,
    project_id: Option<Uuid>,
) -> bool {
    let Some(spec) = spec_for(tool_name) else {
        return false;
    };
    match spec.domain {
        ToolDomain::Tenant => rbac::authorize_tenant(db, claims, spec.resource, spec.action).await,
        ToolDomain::Project => match project_id {
            Some(project_id) => {
                rbac::authorize_project(db, claims, spec.resource, spec.action, project_id).await
            }
            None => false,
        },
    }
}

/// Shared node state the tools read. Built once in `api::mcp_route`
/// from the live `NodeState`; the integrity map is the live shared
/// map, so `node_status` reports current chain proof state.
pub struct McpShared {
    pub db: NodeDb,
    pub factories: HashMap<u64, Address>,
    pub chain_integrity: ChainIntegrityMap,
    pub enabled_modules: Vec<String>,
}

/// The MCP server handler. One instance serves one rmcp session;
/// the verified session claims arrive per request in the HTTP
/// request parts (inserted by the `/mcp` auth middleware in
/// `api::mcp_route`), never from tool arguments.
#[derive(Clone)]
pub struct NodeMcpServer {
    tool_router: ToolRouter<Self>,
    shared: Arc<McpShared>,
}

impl NodeMcpServer {
    pub fn new(shared: Arc<McpShared>) -> Self {
        Self {
            tool_router: Self::tool_router(),
            shared,
        }
    }

    /// Extracts the verified claims and runs the tool's Casbin
    /// check. Missing claims or a denied check are protocol errors
    /// with no data payload, so nothing about the node leaks.
    async fn guard(
        &self,
        parts: &axum::http::request::Parts,
        tool_name: &str,
        project_id: Option<Uuid>,
    ) -> Result<SessionClaims, McpError> {
        let Some(claims) = parts.extensions.get::<SessionClaims>().cloned() else {
            return Err(McpError::invalid_request(
                "unauthenticated: no verified session claims on the request",
                None,
            ));
        };
        if authorize_tool(&self.shared.db, &claims, tool_name, project_id).await {
            Ok(claims)
        } else {
            Err(McpError::invalid_request(
                "forbidden: Casbin policy denies this tool for the caller's role and domain",
                None,
            ))
        }
    }

    fn node_status_json(&self) -> Value {
        let integrity = read_chain_integrity(&self.shared.chain_integrity);
        let mut chains: Vec<Value> = self
            .shared
            .factories
            .iter()
            .map(|(chain_id, factory)| {
                let status = integrity.get(chain_id);
                json!({
                    "chain_id": chain_id,
                    "factory": format_eip55(factory),
                    "integrity_verified": status.is_some_and(|s| s.verified),
                    "integrity_error": status.and_then(|s| s.error.clone()),
                })
            })
            .collect();
        chains.sort_by_key(|chain| chain["chain_id"].as_u64().unwrap_or_default());
        json!({
            "node": "sweeproute-node",
            "enabled_modules": self.shared.enabled_modules,
            "chains": chains,
            "tools": self
                .tool_router
                .list_all()
                .iter()
                .map(|tool| tool.name.to_string())
                .collect::<Vec<_>>(),
        })
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ProjectArgs {
    /// The project (merchant) id, as a UUID.
    pub project_id: Uuid,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ProjectPaymentsArgs {
    /// The project (merchant) id, as a UUID.
    pub project_id: Uuid,
    /// Maximum payments to return (1 to 100, default 25).
    pub limit: Option<i64>,
}

fn json_result(value: &Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(value.to_string())])
}

fn db_error() -> McpError {
    McpError::internal_error("database unavailable", None)
}

#[tool_router]
impl NodeMcpServer {
    #[tool(
        description = "Read-only node status: enabled modules, configured chains with factory addresses and chain-integrity proof state, and the MCP tool catalogue. Tenant domain, Casbin resource project:read."
    )]
    async fn node_status(
        &self,
        Extension(parts): Extension<axum::http::request::Parts>,
    ) -> Result<CallToolResult, McpError> {
        self.guard(&parts, "node_status", None).await?;
        Ok(json_result(&self.node_status_json()))
    }

    #[tool(
        description = "List the caller's tenant projects (merchants): id, name, recipient address, fee payer mode, operator fee bps and disabled flag. No secret references or key hashes. Tenant domain, Casbin resource project:read."
    )]
    async fn list_projects(
        &self,
        Extension(parts): Extension<axum::http::request::Parts>,
    ) -> Result<CallToolResult, McpError> {
        let claims = self.guard(&parts, "list_projects", None).await?;
        let node_scope = self
            .shared
            .db
            .is_node_scope_tenant(claims.tenant_id)
            .await
            .map_err(|_| db_error())?;
        let projects = if node_scope {
            self.shared.db.list_projects_in_node(claims.tenant_id).await
        } else {
            self.shared.db.list_projects(claims.tenant_id).await
        }
        .map_err(|_| db_error())?;
        let rows: Vec<Value> = projects
            .iter()
            .map(|project| {
                json!({
                    "id": project.id,
                    "name": project.name,
                    "recipient_address": project.recipient_address,
                    "fee_payer_mode": project.fee_payer_mode,
                    "operator_fee_bps": project.operator_fee_bps,
                    "disabled": project.disabled_at.is_some(),
                })
            })
            .collect();
        Ok(json_result(&json!({ "projects": rows })))
    }

    #[tool(
        description = "Read one project (merchant) by id, scoped to the caller's tenant and, for merchant roles, to a project membership. Project domain, Casbin resource project:read."
    )]
    async fn get_project(
        &self,
        Extension(parts): Extension<axum::http::request::Parts>,
        Parameters(args): Parameters<ProjectArgs>,
    ) -> Result<CallToolResult, McpError> {
        let claims = self
            .guard(&parts, "get_project", Some(args.project_id))
            .await?;
        let is_tenant_role = claims
            .role
            .parse::<rbac::Role>()
            .is_ok_and(|r| r.is_tenant_scoped());
        let node_scope = if is_tenant_role {
            self.shared
                .db
                .is_node_scope_tenant(claims.tenant_id)
                .await
                .map_err(|_| db_error())?
        } else {
            false
        };
        let project = if node_scope {
            self.shared
                .db
                .get_project_in_node(claims.tenant_id, args.project_id)
                .await
        } else {
            self.shared
                .db
                .get_project(claims.tenant_id, args.project_id)
                .await
        }
        .map_err(|_| db_error())?;
        match project {
            Some(project) => Ok(json_result(&json!({
                "id": project.id,
                "name": project.name,
                "recipient_address": project.recipient_address,
                "fee_payer_mode": project.fee_payer_mode,
                "operator_fee_bps": project.operator_fee_bps,
                "disabled": project.disabled_at.is_some(),
            }))),
            None => Ok(CallToolResult::error(vec![ContentBlock::text(
                "project not found in this tenant",
            )])),
        }
    }

    #[tool(
        description = "List recent payments for one project: amounts, token, status and confirmations. Read-only; creating or moving payments is not possible over MCP. Project domain, Casbin resource invoice:read."
    )]
    async fn list_project_payments(
        &self,
        Extension(parts): Extension<axum::http::request::Parts>,
        Parameters(args): Parameters<ProjectPaymentsArgs>,
    ) -> Result<CallToolResult, McpError> {
        let claims = self
            .guard(&parts, "list_project_payments", Some(args.project_id))
            .await?;
        let limit = args.limit.unwrap_or(25).clamp(1, 100);
        let is_tenant_role = claims
            .role
            .parse::<rbac::Role>()
            .is_ok_and(|r| r.is_tenant_scoped());
        let node_scope = if is_tenant_role {
            self.shared
                .db
                .is_node_scope_tenant(claims.tenant_id)
                .await
                .map_err(|_| db_error())?
        } else {
            false
        };
        let payments = if node_scope {
            self.shared
                .db
                .list_payments_in_node(claims.tenant_id, limit)
                .await
        } else {
            self.shared.db.list_payments(claims.tenant_id, limit).await
        }
        .map_err(|_| db_error())?;
        let rows: Vec<Value> = payments
            .iter()
            .filter(|payment| payment.project_id == args.project_id)
            .map(|payment| {
                json!({
                    "id": payment.id,
                    "project_id": payment.project_id,
                    "chain_id": payment.chain_id,
                    "token_symbol": payment.token_symbol,
                    "deposit_address": payment.deposit_address,
                    "order_id": payment.order_id,
                    "expected_amount": payment.expected_amount,
                    "received_amount": payment.received_amount,
                    "status": payment.status,
                    "confirmations": payment.confirmations,
                })
            })
            .collect();
        Ok(json_result(&json!({ "payments": rows })))
    }
}

#[tool_handler]
impl ServerHandler for NodeMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::from_build_env())
            .with_instructions(
                "SweepRoute node tools are read-only and Casbin-checked. \
                 No secrets, private keys or money movement are available over MCP.",
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_catalogue_is_valid_and_read_only() {
        validate_catalogue(TOOL_SPECS).expect("shipped catalogue must validate");
        assert_eq!(TOOL_SPECS.len(), 4);
        for spec in TOOL_SPECS {
            assert!(!spec.write, "{} must be read-only", spec.name);
            assert_eq!(spec.action, Action::Read);
            assert_eq!(spec.scope, None);
        }
    }

    #[test]
    fn catalogue_covers_tenant_and_project_domains() {
        assert_eq!(
            spec_for("node_status").map(|spec| spec.domain),
            Some(ToolDomain::Tenant)
        );
        assert_eq!(
            spec_for("list_project_payments").map(|spec| spec.domain),
            Some(ToolDomain::Project)
        );
        assert_eq!(
            spec_for("list_project_payments").map(|spec| spec.resource),
            Some(Resource::Invoice)
        );
        assert_eq!(spec_for("no_such_tool"), None);
        assert_eq!(spec_for(""), None);
    }

    #[test]
    fn write_tool_without_explicit_scope_is_refused() {
        let mut specs = TOOL_SPECS.to_vec();
        specs.push(ToolSpec {
            name: "rogue_write",
            resource: Resource::Invoice,
            action: Action::Create,
            domain: ToolDomain::Project,
            write: true,
            scope: None,
        });
        assert!(validate_catalogue(&specs).is_err());
        specs[4].scope = Some("mcp:write:invoice");
        validate_catalogue(&specs).expect("scoped write tool must validate");
        specs[4].action = Action::Read;
        assert!(validate_catalogue(&specs).is_err());
    }

    #[test]
    fn router_tools_match_the_catalogue_exactly() {
        let mut routed: Vec<String> = NodeMcpServer::tool_router()
            .list_all()
            .iter()
            .map(|tool| tool.name.to_string())
            .collect();
        routed.sort();
        let mut catalogued: Vec<String> = TOOL_SPECS
            .iter()
            .map(|spec| spec.name.to_string())
            .collect();
        catalogued.sort();
        assert_eq!(routed, catalogued);
    }

    #[test]
    fn duplicate_tool_names_are_refused() {
        let mut specs = TOOL_SPECS.to_vec();
        specs.push(TOOL_SPECS[0]);
        assert!(validate_catalogue(&specs).is_err());
    }
}
