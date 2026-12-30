//! MCP-N0: the tenant-isolation proof pack for the node MCP
//! server (feature `mcp`). This packet gates every merchant MCP
//! packet: it proves, against a real two-tenant fixture built
//! through the normal operator path (initial setup, project
//! creation, user creation, membership grant, API-key issuance),
//! that a merchant credential can never read or affect another
//! tenant's or another project's data through the MCP surface.
//!
//! Shapes proven here (the merchant tool shapes that exist
//! today in `crate::mcp_server`):
//! - `get_project` (project-domain read of one record)
//! - `list_project_payments` (project-domain list)
//! - `list_projects` (tenant-domain list)
//! - `node_status` (tenant-domain read)
//! - the write shape: the catalogue ships no write tool at all,
//!   so a write attempt is a `tools/call` naming a write tool
//!   (`create_project`, `disable_project`, `create_invoice`);
//!   every such call must be refused and the other tenant's
//!   state proven unchanged afterwards.
//! - the API-key project binding behind the designed
//!   `create_invoice_via_api_key` shape: a per-project API key
//!   resolves to exactly its own project, a made-up key
//!   resolves to nothing, and an invoice creation steered with
//!   a foreign `projectId` in the body still binds to the
//!   key's own project (the handler takes the project from the
//!   key, never from the body).
//!
//! Credential types: the MCP surface today accepts exactly one
//! credential type, the operator session token (`require_auth`
//! in `api::mcp_route`); a project-scoped merchant session is a
//! session whose user holds a membership in exactly one
//! project. The per-project API key is NOT an MCP credential
//! today: presenting one as the MCP Bearer token is refused
//! with 401, fail-closed, and that is pinned here. The API-key
//! binding itself is proven at its own surface
//! (`find_project_by_api_key_hash` and `POST /api/v1/invoices`).
//!
//! Refusal vocabulary, stated plainly: for a project-scoped
//! merchant caller the guard (`mcp_server::guard`) refuses a
//! foreign project id and a made-up project id with the exact
//! same protocol error (same code, same message, no data), so
//! the refusal confirms nothing about existence. For a
//! tenant-scoped operator caller the same two calls pass the
//! guard and the tenant-scoped data read answers the identical
//! `project not found in this tenant` tool error for both. Both
//! behaviours are pinned byte-for-byte below.
//!
//! Shapes NOT proven here (named, not waved through): project
//! shapes whose MCP tools do not exist yet (wallets, conversion
//! jobs, Gmail/Whop connections, rail accounts, fee records)
//! repeat this proof in their own packets before they ship, as
//! the design's gate requires. Live authorised proofs wait on
//! the operator session and are not part of this packet.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::tests::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, sha256_hex, SessionClaims};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         MCP-N0 isolation tests must not silently skip",
    )
}

const PROJECT_A_NAME: &str = "Isolation Merchant A";
const PROJECT_B_NAME: &str = "Isolation Merchant B";
const ORDER_A: &str = "mcp-n0-order-a";
const ORDER_B: &str = "mcp-n0-order-b";

struct TenantSide {
    tenant_id: Uuid,
    project_id: Uuid,
    payment_id: Uuid,
    project_name: String,
    api_key: String,
    operator_token: String,
    merchant_token: String,
}

struct Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    db: NodeDb,
    a: TenantSide,
    b: TenantSide,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(&self.secrets_dir);
    }
}

async fn token_for(
    db: &NodeDb,
    tenant_id: Uuid,
    user_id: Uuid,
    email: &str,
    role: &str,
    secret: &[u8],
) -> String {
    let family_id = db
        .create_refresh_family(
            tenant_id,
            user_id,
            &sha256_hex(&format!("refresh-{email}")),
            1,
        )
        .await
        .expect("create session family");
    issue_session_token(
        secret,
        &SessionClaims {
            user_id,
            tenant_id,
            email: email.to_string(),
            role: role.to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token")
}

/// Builds one tenant through the normal operator path: initial
/// setup (tenant + root operator), one project with its own
/// API key, one merchant user holding a membership in that
/// project only, and one payment seeded for the project (the
/// same deposit-address + payment row shape the production
/// invoice path writes, seeded directly because the test state
/// has no factory configured for live invoice creation).
async fn build_tenant(
    db: &NodeDb,
    label: &str,
    project_name: &str,
    order_id: &str,
    session_secret: &[u8],
) -> TenantSide {
    let (tenant, root_row) = db
        .create_initial_setup(
            &format!("tenant-{label}"),
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            &format!("root-{label}@test.local"),
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let operator_token = token_for(
        db,
        tenant.id,
        root_row.id,
        &format!("root-{label}@test.local"),
        "root",
        session_secret,
    )
    .await;
    let api_key = format!("test-api-key-{label}-{}", tenant.id);
    let project = db
        .create_project(
            tenant.id,
            project_name,
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &sha256_hex(&api_key),
            0,
        )
        .await
        .expect("create test project");
    let merchant_id = db
        .create_user(
            tenant.id,
            &format!("merchant-{label}@test.local"),
            "test-password-hash",
            "merchant_admin",
        )
        .await
        .expect("create merchant user");
    db.upsert_membership(tenant.id, merchant_id, project.id, "merchant_admin")
        .await
        .expect("grant membership in own project only");
    let merchant_token = token_for(
        db,
        tenant.id,
        merchant_id,
        &format!("merchant-{label}@test.local"),
        "merchant_admin",
        session_secret,
    )
    .await;

    let pool = db.test_pool();
    let deposit_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO deposit_addresses (id, project_id, chain_id, order_id, order_id_bytes32, salt, recipient_address, operator_collector, deposit_address)
         VALUES ($1, $2, 84532, $3, '0x00', 'mcp-n0-salt', $4, $4, $4)",
    )
    .bind(deposit_id)
    .bind(project.id)
    .bind(order_id)
    .bind("0x1000000000000000000000000000000000000003")
    .execute(pool)
    .await
    .expect("seed deposit address");
    let payment_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO payments (id, project_id, deposit_address_id, chain_id, token_address, token_symbol, token_decimals, base_amount, expected_amount, fee_payer_mode, expires_at)
         VALUES ($1, $2, $3, 84532, '0x0000000000000000000000000000000000000001', 'USDC', 6, '50000000', '50000000', 'merchant_absorbs', now() + interval '1 hour')",
    )
    .bind(payment_id)
    .bind(project.id)
    .bind(deposit_id)
    .execute(pool)
    .await
    .expect("seed payment");

    TenantSide {
        tenant_id: tenant.id,
        project_id: project.id,
        payment_id,
        project_name: project_name.to_string(),
        api_key,
        operator_token,
        merchant_token,
    }
}

async fn fixture() -> Fixture {
    let url = test_db_url();
    let suffix = format!("mcp_n0_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let session_secret = vec![23u8; 32];
    let a = build_tenant(&db, "a", PROJECT_A_NAME, ORDER_A, &session_secret).await;
    let b = build_tenant(&db, "b", PROJECT_B_NAME, ORDER_B, &session_secret).await;
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    Fixture {
        base,
        server,
        secrets_dir,
        db,
        a,
        b,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

/// A minimal MCP Streamable HTTP client speaking the real
/// protocol (initialize, notifications/initialized, then
/// tools/list or tools/call) so the proof runs through the
/// transport, the auth middleware and the Casbin guard exactly
/// as a merchant's agent client would meet them.
struct McpClient {
    base: String,
    token: String,
    session_id: Option<String>,
    next_id: i64,
}

fn parse_rpc_body(content_type: &str, body: &str) -> Value {
    if content_type.contains("text/event-stream") {
        for line in body.lines() {
            if let Some(data) = line.strip_prefix("data:")
                && let Ok(value) = serde_json::from_str::<Value>(data.trim())
                && value.get("id").is_some()
            {
                return value;
            }
        }
        panic!("no JSON-RPC response in SSE body: {body}");
    }
    serde_json::from_str(body).unwrap_or_else(|_| panic!("JSON-RPC body not JSON: {body}"))
}

impl McpClient {
    async fn connect(base: &str, token: &str) -> McpClient {
        let mut client = McpClient {
            base: base.to_string(),
            token: token.to_string(),
            session_id: None,
            next_id: 0,
        };
        let (status, _body) = client
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": { "name": "mcp-n0-proof", "version": "0" }
                }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "MCP initialize must succeed");
        client.notify("notifications/initialized").await;
        client
    }

    async fn rpc(&mut self, method: &str, params: Value) -> (StatusCode, Value) {
        let (status, _headers, body) = self.rpc_raw(method, params).await;
        (status, body)
    }

    async fn rpc_raw(
        &mut self,
        method: &str,
        params: Value,
    ) -> (StatusCode, reqwest::header::HeaderMap, Value) {
        self.next_id += 1;
        let mut req = client()
            .post(format!("{}/mcp", self.base))
            .bearer_auth(&self.token)
            .header("accept", "application/json, text/event-stream")
            .json(&json!({
                "jsonrpc": "2.0",
                "id": self.next_id,
                "method": method,
                "params": params,
            }));
        if let Some(session_id) = &self.session_id {
            req = req.header("mcp-session-id", session_id.clone());
        }
        let resp = req.send().await.expect("mcp request");
        let status = resp.status();
        let headers = resp.headers().clone();
        if let Some(session_id) = headers
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
        {
            self.session_id = Some(session_id.to_string());
        }
        let content_type = headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = resp.text().await.expect("mcp response body");
        let parsed = if body.trim().is_empty() {
            Value::Null
        } else {
            parse_rpc_body(&content_type, &body)
        };
        (status, headers, parsed)
    }

    async fn notify(&self, method: &str) {
        let mut req = client()
            .post(format!("{}/mcp", self.base))
            .bearer_auth(&self.token)
            .header("accept", "application/json, text/event-stream")
            .json(&json!({ "jsonrpc": "2.0", "method": method }));
        if let Some(session_id) = &self.session_id {
            req = req.header("mcp-session-id", session_id.clone());
        }
        let resp = req.send().await.expect("mcp notification");
        assert!(
            resp.status().is_success() || resp.status() == StatusCode::ACCEPTED,
            "notification {method} refused: {}",
            resp.status()
        );
    }

    async fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        let (status, body) = self
            .rpc(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "tools/call transport: {body}");
        body
    }

    async fn list_tools(&mut self) -> Value {
        let (status, body) = self.rpc("tools/list", json!({})).await;
        assert_eq!(status, StatusCode::OK, "tools/list transport: {body}");
        body
    }
}

/// The text payload of a tool result, when the call reached the
/// tool at all. Protocol-level refusals (the guard) have no
/// result; they are read through [`rpc_error`].
fn tool_text(response: &Value) -> Option<String> {
    response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

fn tool_is_error(response: &Value) -> bool {
    response
        .pointer("/result/isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn rpc_error(response: &Value) -> Option<Value> {
    response.get("error").cloned()
}

/// A refusal must carry no other tenant's data: neither its
/// project name, its project id, its payment id nor its order
/// id may appear anywhere in the response.
fn assert_no_foreign_data(response: &Value, foreign: &TenantSide, foreign_order: &str) {
    let text = response.to_string();
    for needle in [
        foreign.project_id.to_string(),
        foreign.payment_id.to_string(),
        foreign_order.to_string(),
        foreign.project_name.clone(),
    ] {
        assert!(
            !text.contains(&needle),
            "response leaks foreign data {needle}: {text}"
        );
    }
}

#[tokio::test]
async fn mcp_n0_same_tenant_controls_pass() {
    let fx = fixture().await;

    // Merchant A reads its own project and its own payments:
    // the control calls that prove the cross-tenant refusals
    // below exercise the guard, not a broken transport.
    let mut merchant_a = McpClient::connect(&fx.base, &fx.a.merchant_token).await;
    let own = merchant_a
        .call_tool("get_project", json!({ "project_id": fx.a.project_id }))
        .await;
    assert!(!tool_is_error(&own), "own get_project refused: {own}");
    let text = tool_text(&own).expect("own project payload");
    assert!(text.contains(PROJECT_A_NAME), "own project payload: {text}");
    assert!(text.contains(&fx.a.project_id.to_string()));

    let payments = merchant_a
        .call_tool(
            "list_project_payments",
            json!({ "project_id": fx.a.project_id }),
        )
        .await;
    assert!(
        !tool_is_error(&payments),
        "own payments refused: {payments}"
    );
    let text = tool_text(&payments).expect("own payments payload");
    assert!(text.contains(ORDER_A), "own payments payload: {text}");
    assert!(
        !text.contains(ORDER_B),
        "own list shows foreign order: {text}"
    );

    // Symmetric control for tenant B's merchant.
    let mut merchant_b = McpClient::connect(&fx.base, &fx.b.merchant_token).await;
    let own_b = merchant_b
        .call_tool("get_project", json!({ "project_id": fx.b.project_id }))
        .await;
    assert!(!tool_is_error(&own_b), "B own get_project refused: {own_b}");
    assert!(tool_text(&own_b)
        .expect("B project payload")
        .contains(PROJECT_B_NAME));
}

#[tokio::test]
async fn mcp_n0_cross_tenant_reads_refused_identically_to_made_up() {
    let fx = fixture().await;
    let made_up = Uuid::new_v4();
    let mut merchant_a = McpClient::connect(&fx.base, &fx.a.merchant_token).await;

    // (a) A's credential naming B's project id: refused.
    let cross_project = merchant_a
        .call_tool("get_project", json!({ "project_id": fx.b.project_id }))
        .await;
    let cross_error = rpc_error(&cross_project)
        .unwrap_or_else(|| panic!("cross-tenant get_project was not refused: {cross_project}"));
    assert_no_foreign_data(&cross_project, &fx.b, ORDER_B);

    // (b) A's credential naming a made-up id: refused with the
    // exact same protocol error, so the refusal cannot confirm
    // that B's project exists.
    let made_up_project = merchant_a
        .call_tool("get_project", json!({ "project_id": made_up }))
        .await;
    assert_eq!(
        rpc_error(&made_up_project).as_ref(),
        Some(&cross_error),
        "made-up refusal must be identical to cross-tenant refusal"
    );

    // Same pair for the project payments list shape.
    let cross_payments = merchant_a
        .call_tool(
            "list_project_payments",
            json!({ "project_id": fx.b.project_id }),
        )
        .await;
    let cross_payments_error = rpc_error(&cross_payments)
        .unwrap_or_else(|| panic!("cross-tenant payments list was not refused: {cross_payments}"));
    assert_no_foreign_data(&cross_payments, &fx.b, ORDER_B);
    let made_up_payments = merchant_a
        .call_tool("list_project_payments", json!({ "project_id": made_up }))
        .await;
    assert_eq!(
        rpc_error(&made_up_payments).as_ref(),
        Some(&cross_payments_error),
        "made-up payments refusal must be identical to cross-tenant refusal"
    );

    // Symmetric direction: B's merchant naming A's project is
    // refused identically to B naming a made-up id.
    let mut merchant_b = McpClient::connect(&fx.base, &fx.b.merchant_token).await;
    let cross_b = merchant_b
        .call_tool("get_project", json!({ "project_id": fx.a.project_id }))
        .await;
    let cross_b_error =
        rpc_error(&cross_b).unwrap_or_else(|| panic!("B naming A was not refused: {cross_b}"));
    let made_up_b = merchant_b
        .call_tool("get_project", json!({ "project_id": made_up }))
        .await;
    assert_eq!(rpc_error(&made_up_b).as_ref(), Some(&cross_b_error));
    assert_no_foreign_data(&cross_b, &fx.a, ORDER_A);
}

#[tokio::test]
async fn mcp_n0_tenant_domain_tools_refuse_project_scoped_merchant() {
    let fx = fixture().await;
    let mut merchant_a = McpClient::connect(&fx.base, &fx.a.merchant_token).await;

    // (c) at the tenant-domain list shape: a project-scoped
    // merchant holds no tenant-domain grant at all, so
    // list_projects is refused outright and can show none of
    // B's records (nor A's: the merchant's list surface is the
    // project-scoped one).
    let list = merchant_a.call_tool("list_projects", json!({})).await;
    assert!(
        rpc_error(&list).is_some(),
        "merchant list_projects must be refused: {list}"
    );
    assert_no_foreign_data(&list, &fx.b, ORDER_B);

    let status = merchant_a.call_tool("node_status", json!({})).await;
    assert!(
        rpc_error(&status).is_some(),
        "merchant node_status must be refused: {status}"
    );
}

#[tokio::test]
async fn mcp_n0_list_calls_show_only_own_tenant_records() {
    let fx = fixture().await;

    // Operator A's tenant list contains A's project and never
    // B's (c) for the tenant-domain list shape.
    let mut operator_a = McpClient::connect(&fx.base, &fx.a.operator_token).await;
    let list = operator_a.call_tool("list_projects", json!({})).await;
    assert!(!tool_is_error(&list), "operator list refused: {list}");
    let text = tool_text(&list).expect("operator list payload");
    assert!(text.contains(&fx.a.project_id.to_string()), "{text}");
    assert!(text.contains(PROJECT_A_NAME), "{text}");
    assert!(!text.contains(&fx.b.project_id.to_string()), "{text}");
    assert!(!text.contains(PROJECT_B_NAME), "{text}");

    // Operator A naming B's project in the payments list: the
    // tenant-scoped read answers with an empty list, never
    // B's payment rows.
    let foreign_payments = operator_a
        .call_tool(
            "list_project_payments",
            json!({ "project_id": fx.b.project_id }),
        )
        .await;
    assert!(
        !tool_is_error(&foreign_payments),
        "operator foreign payments list: {foreign_payments}"
    );
    let text = tool_text(&foreign_payments).expect("foreign payments payload");
    let parsed: Value = serde_json::from_str(&text).expect("payments payload is JSON");
    assert_eq!(
        parsed["payments"].as_array().map(Vec::len),
        Some(0),
        "operator A must see zero of B's payments: {text}"
    );
    assert!(!text.contains(ORDER_B), "{text}");
}

#[tokio::test]
async fn mcp_n0_operator_domain_behaviour_unchanged() {
    let fx = fixture().await;
    let made_up = Uuid::new_v4();

    // Task 3: the existing operator-domain behaviour stays
    // intact. An operator session calling the same tools across
    // its own tenant works exactly as today.
    let mut operator_a = McpClient::connect(&fx.base, &fx.a.operator_token).await;
    let status = operator_a.call_tool("node_status", json!({})).await;
    assert!(!tool_is_error(&status), "operator node_status: {status}");
    assert!(tool_text(&status)
        .expect("status payload")
        .contains("sweeproute-node"));

    let own = operator_a
        .call_tool("get_project", json!({ "project_id": fx.a.project_id }))
        .await;
    assert!(!tool_is_error(&own), "operator own get_project: {own}");
    assert!(tool_text(&own)
        .expect("own project payload")
        .contains(PROJECT_A_NAME));

    let payments = operator_a
        .call_tool(
            "list_project_payments",
            json!({ "project_id": fx.a.project_id }),
        )
        .await;
    assert!(!tool_is_error(&payments));
    assert!(tool_text(&payments)
        .expect("payments payload")
        .contains(ORDER_A));

    // Operator A naming B's project: the tenant-scoped read
    // answers not_found, byte-identical to naming a made-up id.
    let cross = operator_a
        .call_tool("get_project", json!({ "project_id": fx.b.project_id }))
        .await;
    assert!(tool_is_error(&cross), "operator cross get_project: {cross}");
    let cross_text = tool_text(&cross).expect("cross refusal text");
    assert_eq!(cross_text, "project not found in this tenant");
    let made_up_call = operator_a
        .call_tool("get_project", json!({ "project_id": made_up }))
        .await;
    assert!(tool_is_error(&made_up_call));
    assert_eq!(
        tool_text(&made_up_call).as_deref(),
        Some(cross_text.as_str())
    );
    assert_no_foreign_data(&cross, &fx.b, ORDER_B);

    // No credential at all: the transport is never reached.
    let resp = client()
        .post(format!("{}/mcp", fx.base))
        .header("accept", "application/json, text/event-stream")
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}
        }))
        .send()
        .await
        .expect("unauthenticated mcp request");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_n0_write_attempts_against_other_tenant_change_nothing() {
    let fx = fixture().await;

    // Snapshot B's state before the attempts.
    let before = fx
        .db
        .get_project(fx.b.tenant_id, fx.b.project_id)
        .await
        .expect("read B project")
        .expect("B project exists");
    let payments_before = fx
        .db
        .list_payments(fx.b.tenant_id, 100)
        .await
        .expect("list B payments");
    assert_eq!(payments_before.len(), 1);

    let mut merchant_a = McpClient::connect(&fx.base, &fx.a.merchant_token).await;

    // The catalogue visible to A contains exactly the four
    // read-only tools: no write shape exists to aim at B.
    let tools = merchant_a.list_tools().await;
    let names: Vec<&str> = tools
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .expect("tools list")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(
        names.len(),
        4,
        "merchant must see exactly the read catalogue: {names:?}"
    );
    for write_name in ["create_project", "disable_project", "create_invoice"] {
        assert!(!names.contains(&write_name), "{write_name} must not exist");
    }

    // (d) Write attempts from A against B's record: refused,
    // because no such tool exists at all.
    for (tool, arguments) in [
        ("disable_project", json!({ "project_id": fx.b.project_id })),
        (
            "create_invoice",
            json!({ "project_id": fx.b.project_id, "order_id": "mcp-n0-foreign-write" }),
        ),
        (
            "create_project",
            json!({ "project_id": fx.b.project_id, "name": "rogue" }),
        ),
    ] {
        let attempt = merchant_a.call_tool(tool, arguments).await;
        assert!(
            rpc_error(&attempt).is_some(),
            "write attempt {tool} against B must be refused: {attempt}"
        );
        assert_no_foreign_data(&attempt, &fx.b, ORDER_B);
    }

    // B's state afterwards, proven unchanged.
    let after = fx
        .db
        .get_project(fx.b.tenant_id, fx.b.project_id)
        .await
        .expect("re-read B project")
        .expect("B project still exists");
    assert_eq!(after.name, before.name);
    assert_eq!(after.disabled_at, before.disabled_at);
    assert_eq!(after.recipient_address, before.recipient_address);
    let payments_after = fx
        .db
        .list_payments(fx.b.tenant_id, 100)
        .await
        .expect("re-list B payments");
    assert_eq!(payments_after.len(), payments_before.len());
    assert_eq!(payments_after[0].id, payments_before[0].id);
    assert_eq!(payments_after[0].status, payments_before[0].status);
}

#[tokio::test]
async fn mcp_n0_api_key_binds_to_exactly_one_project() {
    let fx = fixture().await;

    // The key hash resolves to exactly its own project and
    // tenant; the other tenant's key resolves to its own; a
    // made-up key resolves to nothing.
    let resolved_a = fx
        .db
        .find_project_by_api_key_hash(&sha256_hex(&fx.a.api_key))
        .await
        .expect("resolve A key")
        .expect("A key must resolve");
    assert_eq!(resolved_a.id, fx.a.project_id);
    assert_eq!(resolved_a.tenant_id, fx.a.tenant_id);
    let resolved_b = fx
        .db
        .find_project_by_api_key_hash(&sha256_hex(&fx.b.api_key))
        .await
        .expect("resolve B key")
        .expect("B key must resolve");
    assert_eq!(resolved_b.id, fx.b.project_id);
    assert_eq!(resolved_b.tenant_id, fx.b.tenant_id);
    assert!(
        fx.db
            .find_project_by_api_key_hash(&sha256_hex("made-up-key"))
            .await
            .expect("resolve made-up key")
            .is_none(),
        "a made-up API key must resolve to no project"
    );

    // A made-up key at the invoice surface is refused 401,
    // identically shaped to any other unknown key.
    let resp = client()
        .post(format!("{}/api/v1/invoices", fx.base))
        .header("x-api-key", "made-up-key")
        .json(&json!({ "chainId": 84532, "orderId": "mcp-n0-bad-key", "baseAmount": "50000000" }))
        .send()
        .await
        .expect("bad key invoice request");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Steering attempt: A's key with B's project id named in
    // the body. The handler binds the project from the key, so
    // the request reaches the same factory gate as any A
    // invoice (the test state has no factory: the refusal is
    // the no-factory 400 naming chainId, never a B-scoped
    // success), and no payment appears under B afterwards,
    // while a plain A request is refused identically.
    let steered = client()
        .post(format!("{}/api/v1/invoices", fx.base))
        .header("x-api-key", &fx.a.api_key)
        .json(&json!({
            "chainId": 84532,
            "orderId": "mcp-n0-steered",
            "baseAmount": "50000000",
            "projectId": fx.b.project_id,
            "tenantId": fx.b.tenant_id,
        }))
        .send()
        .await
        .expect("steered invoice request");
    let plain = client()
        .post(format!("{}/api/v1/invoices", fx.base))
        .header("x-api-key", &fx.a.api_key)
        .json(&json!({
            "chainId": 84532,
            "orderId": "mcp-n0-steered",
            "baseAmount": "50000000",
        }))
        .send()
        .await
        .expect("plain invoice request");
    assert_eq!(steered.status(), plain.status());
    let steered_body: Value = steered.json().await.expect("steered body");
    let plain_body: Value = plain.json().await.expect("plain body");
    assert_eq!(steered_body, plain_body, "body projectId must be ignored");
    let b_payments = fx
        .db
        .list_payments(fx.b.tenant_id, 100)
        .await
        .expect("list B payments after steering attempt");
    assert_eq!(b_payments.len(), 1, "no payment may land under B");
    assert_eq!(b_payments[0].id, fx.b.payment_id);

    // The API key is not an MCP credential today: presenting
    // A's key as the MCP Bearer token is refused 401 before
    // any tool runs (fail-closed). The merchant MCP credential
    // proven by this packet is the project-scoped session.
    let resp = client()
        .post(format!("{}/mcp", fx.base))
        .bearer_auth(&fx.a.api_key)
        .header("accept", "application/json, text/event-stream")
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}
        }))
        .send()
        .await
        .expect("api key as MCP bearer");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}
