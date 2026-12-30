//! Write-attempt and API-key binding isolation tests for
//! MCP-N0 (split from `tests.rs`): a merchant credential aiming
//! a write at another tenant changes nothing, and a per-project
//! API key binds to exactly its own project.

use reqwest::StatusCode;
use serde_json::{json, Value};

use super::{assert_no_foreign_data, client, fixture, rpc_error, McpClient, ORDER_B};
use crate::auth::sha256_hex;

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
