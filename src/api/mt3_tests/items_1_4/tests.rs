//! MT-3 Full Tenant Isolation Suite — DESIGN §6 items 1–4.

use reqwest::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use super::super::fiat_tests::client;
use super::super::mcp_isolation_tests::McpClient;
use super::setup_fixture;

/// DESIGN §6 item 1: A's credential reading B's record by id answers not-found
/// across projects, fiat invoices, wallet registry, Gmail channel, and MCP tools.
#[tokio::test]
async fn mt3_item1_cross_tenant_read_by_id_returns_not_found() {
    let fx = setup_fixture().await;
    let _a = fx
        .provision_and_seed(
            "a1",
            "0x3000000000000000000000000000000000000003",
            "alpha1@okhdfcbank",
        )
        .await;
    let b = fx
        .provision_and_seed(
            "b1",
            "0x4000000000000000000000000000000000000004",
            "beta1@okhdfcbank",
        )
        .await;
    let http = client();

    // Projects
    let r = http
        .get(format!("{}/api/projects/{}", fx.base, b.project_id))
        .bearer_auth(&_a.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND, "projects read by id");

    // Fiat invoices
    let r = http
        .get(format!(
            "{}/api/fiat/invoices/{}",
            fx.base, b.fiat_invoice_id
        ))
        .bearer_auth(&_a.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND, "fiat invoice read by id");

    // Wallet registry
    let r = http
        .get(format!(
            "{}/api/wallet-registry/wallets/{}",
            fx.base, b.wallet_id
        ))
        .bearer_auth(&_a.root_token)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND, "wallet read by id");

    // Gmail channel (gate_project refuses foreign and non-existent project ids identically with 403)
    let r = http
        .get(format!(
            "{}/api/projects/{}/fiat/gmail/connection",
            fx.base, b.project_id
        ))
        .bearer_auth(&_a.merchant_admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(
        r.status(),
        StatusCode::FORBIDDEN,
        "gmail connection read by foreign project"
    );
    let r_missing = http
        .get(format!(
            "{}/api/projects/{}/fiat/gmail/connection",
            fx.base,
            Uuid::new_v4()
        ))
        .bearer_auth(&_a.merchant_admin_token)
        .send()
        .await
        .unwrap();
    assert_eq!(
        r_missing.status(),
        StatusCode::FORBIDDEN,
        "gmail connection read by unknown project"
    );

    // MCP tools (get_project)
    let mut mcp_a = McpClient::connect(&fx.base, &_a.root_token).await;
    let mcp_res = mcp_a
        .call_tool(
            "get_project",
            json!({ "project_id": b.project_id.to_string() }),
        )
        .await;
    assert_eq!(
        mcp_res["result"]["isError"],
        json!(true),
        "mcp get_project error"
    );
    assert!(
        mcp_res["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("not found"),
        "mcp get_project must report not found: {mcp_res}"
    );

    fx.cleanup();
}

/// DESIGN §6 item 2: A's lists contain zero of B's records across all 6 surfaces.
#[tokio::test]
async fn mt3_item2_list_endpoints_contain_zero_foreign_records() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a2",
            "0x3000000000000000000000000000000000000003",
            "alpha2@okhdfcbank",
        )
        .await;
    let b = fx
        .provision_and_seed(
            "b2",
            "0x4000000000000000000000000000000000000004",
            "beta2@okhdfcbank",
        )
        .await;
    let http = client();

    // Projects list
    let projs: Value = http
        .get(format!("{}/api/projects", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let proj_ids: Vec<&str> = projs["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(proj_ids.contains(&a.project_id.to_string().as_str()));
    assert!(!proj_ids.contains(&b.project_id.to_string().as_str()));

    // Payments / crypto invoices list
    let pays: Value = http
        .get(format!("{}/api/payments", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let orders: Vec<&str> = pays["payments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["orderId"].as_str())
        .collect();
    assert!(orders.contains(&a.crypto_order_id.as_str()));
    assert!(!orders.contains(&b.crypto_order_id.as_str()));

    // Fiat invoices list
    let fiats: Value = http
        .get(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let fiat_ids: Vec<&str> = fiats["invoices"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert!(fiat_ids.contains(&a.fiat_invoice_id.to_string().as_str()));
    assert!(!fiat_ids.contains(&b.fiat_invoice_id.to_string().as_str()));

    // Wallet registry list + audit
    let wallets: Value = http
        .get(format!("{}/api/wallet-registry/wallets", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let w_ids: Vec<&str> = wallets["wallets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["id"].as_str())
        .collect();
    assert!(w_ids.contains(&a.wallet_id.as_str()));
    assert!(!w_ids.contains(&b.wallet_id.as_str()));

    // Gmail connections list
    let gmails: Value = http
        .get(format!("{}/api/fiat/gmail/connections", fx.base))
        .bearer_auth(&a.root_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let g_ids: Vec<&str> = gmails["connections"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    assert!(g_ids.contains(&a.gmail_connection_id.to_string().as_str()));
    assert!(!g_ids.contains(&b.gmail_connection_id.to_string().as_str()));

    // MCP list_projects
    let mut mcp_a = McpClient::connect(&fx.base, &a.root_token).await;
    let mcp_projs = mcp_a.call_tool("list_projects", json!({})).await;
    let mcp_text = mcp_projs["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(mcp_text.contains(&a.project_id.to_string()));
    assert!(!mcp_text.contains(&b.project_id.to_string()));

    fx.cleanup();
}

/// DESIGN §6 item 3: The operator credential reads both A and B (node scope, D3).
#[tokio::test]
async fn mt3_item3_operator_reads_both_merchants() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a3",
            "0x3000000000000000000000000000000000000003",
            "alpha3@okhdfcbank",
        )
        .await;
    let b = fx
        .provision_and_seed(
            "b3",
            "0x4000000000000000000000000000000000000004",
            "beta3@okhdfcbank",
        )
        .await;
    let http = client();

    // Projects
    let projs: Value = http
        .get(format!("{}/api/projects", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let proj_ids: Vec<&str> = projs["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(proj_ids.contains(&a.project_id.to_string().as_str()));
    assert!(proj_ids.contains(&b.project_id.to_string().as_str()));

    // Payments
    let pays: Value = http
        .get(format!("{}/api/payments", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let orders: Vec<&str> = pays["payments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["orderId"].as_str())
        .collect();
    assert!(orders.contains(&a.crypto_order_id.as_str()));
    assert!(orders.contains(&b.crypto_order_id.as_str()));

    // Fiat invoices
    let fiats: Value = http
        .get(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let fiat_ids: Vec<&str> = fiats["invoices"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert!(fiat_ids.contains(&a.fiat_invoice_id.to_string().as_str()));
    assert!(fiat_ids.contains(&b.fiat_invoice_id.to_string().as_str()));

    // Wallet registry
    let wallets: Value = http
        .get(format!("{}/api/wallet-registry/wallets", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let w_ids: Vec<&str> = wallets["wallets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["id"].as_str())
        .collect();
    assert!(w_ids.contains(&a.wallet_id.as_str()));
    assert!(w_ids.contains(&b.wallet_id.as_str()));

    // Gmail connections
    let gmails: Value = http
        .get(format!("{}/api/fiat/gmail/connections", fx.base))
        .bearer_auth(&fx.op_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let g_ids: Vec<&str> = gmails["connections"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    assert!(g_ids.contains(&a.gmail_connection_id.to_string().as_str()));
    assert!(g_ids.contains(&b.gmail_connection_id.to_string().as_str()));

    // MCP list_projects
    let mut mcp_op = McpClient::connect(&fx.base, &fx.op_token).await;
    let mcp_projs = mcp_op.call_tool("list_projects", json!({})).await;
    let mcp_text = mcp_projs["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(mcp_text.contains(&a.project_id.to_string()));
    assert!(mcp_text.contains(&b.project_id.to_string()));

    fx.cleanup();
}

/// DESIGN §6 item 4: Merchant credentials are refused (403) at operator-only APIs
/// (secrets, RBAC admin for project-scoped staff, provisioning, sweep controls).
#[tokio::test]
async fn mt3_item4_merchant_refused_at_operator_only_apis() {
    let fx = setup_fixture().await;
    let a = fx
        .provision_and_seed(
            "a4",
            "0x3000000000000000000000000000000000000003",
            "alpha4@okhdfcbank",
        )
        .await;
    let http = client();

    for (method, path) in [
        ("GET", "/api/secrets"),
        ("GET", "/api/sweeps"),
        ("POST", "/api/merchants"),
    ] {
        let req = match method {
            "POST" => http.post(format!("{}{path}", fx.base)).json(&json!({
                "name": "Rogue",
                "ownerEmail": "rogue@test.local",
                "projectName": "Rogue Store",
                "recipientAddress": "0x5000000000000000000000000000000000000005",
            })),
            _ => http.get(format!("{}{path}", fx.base)),
        };
        let resp = req.bearer_auth(&a.root_token).send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "merchant root must be forbidden at {method} {path}"
        );
    }

    // Project-scoped merchant staff is also refused at tenant RBAC admin endpoints.
    for path in [
        "/api/rbac/roles",
        "/api/rbac/policies",
        "/api/rbac/assignments",
    ] {
        let resp = http
            .get(format!("{}{path}", fx.base))
            .bearer_auth(&a.merchant_admin_token)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "merchant_admin must be forbidden at {path}"
        );
    }

    fx.cleanup();
}
