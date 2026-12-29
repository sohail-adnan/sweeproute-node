use super::*;

#[tokio::test]
async fn merchant_isolation_by_direct_id_and_lists() {
    // Item K: merchant B must never read or write merchant A's
    // rail identities or fiat invoices — not by guessing the
    // direct id, and never through a list. Refusals use the
    // platform's existing fail-closed shapes: 404 through B's
    // own project path (the row is indistinguishable from
    // missing) and 403 through A's project path (no membership).
    let fx = merchant_fixture().await;
    let http = client();
    let a_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let b_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_b);

    let created = http
        .post(format!("{a_path}/rail-accounts"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "merchant-a@okaxis",
            "payeeName": "Merchant A Store",
        }))
        .send()
        .await
        .expect("A create rail account");
    assert_eq!(created.status(), StatusCode::CREATED);
    let account: serde_json::Value = created.json().await.expect("account json");
    let account_id = account["id"].as_str().expect("account id").to_string();
    let attested = http
        .post(format!("{a_path}/rail-accounts/{account_id}/attest"))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("A attest");
    assert_eq!(attested.status(), StatusCode::OK);
    let created = http
        .post(format!("{a_path}/invoices"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": "k-order-1",
            "amountFiatMinor": 25000,
            "amountUsdMicros": 300000,
        }))
        .send()
        .await
        .expect("A create invoice");
    assert_eq!(created.status(), StatusCode::CREATED);
    let invoice: serde_json::Value = created.json().await.expect("invoice json");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();

    // Direct-id reads and writes through B's own path: 404.
    let cross_get = http
        .get(format!("{b_path}/invoices/{invoice_id}"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("B get A invoice");
    assert_eq!(cross_get.status(), StatusCode::NOT_FOUND);
    let cross_cancel = http
        .post(format!("{b_path}/invoices/{invoice_id}/cancel"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("B cancel A invoice");
    assert_eq!(cross_cancel.status(), StatusCode::NOT_FOUND);

    // The same id through A's path with B's token: 403, the
    // membership gate's fail-closed shape.
    let foreign_get = http
        .get(format!("{a_path}/invoices/{invoice_id}"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("B get A invoice via A path");
    assert_eq!(foreign_get.status(), StatusCode::FORBIDDEN);

    // Lists never contain another merchant's rows.
    let b_accounts = http
        .get(format!("{b_path}/rail-accounts"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("B rail account list");
    assert_eq!(b_accounts.status(), StatusCode::OK);
    let b_accounts: serde_json::Value = b_accounts.json().await.expect("list json");
    assert_eq!(b_accounts["railAccounts"].as_array().map(Vec::len), Some(0));
    let b_invoices = http
        .get(format!("{b_path}/invoices"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("B invoice list");
    let b_invoices: serde_json::Value = b_invoices.json().await.expect("list json");
    assert_eq!(b_invoices["invoices"].as_array().map(Vec::len), Some(0));

    fx.cleanup();
}

#[tokio::test]
async fn operator_of_another_tenant_cannot_read_fiat_invoice_by_id() {
    // Item K: an operator's powers stop at his own tenant. A
    // second tenant's operator asking for the first tenant's
    // fiat invoice by direct id gets the fail-closed 404, and
    // his invoice list never contains the row.
    let fx = merchant_fixture().await;
    let http = client();
    let a_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let created = http
        .post(format!("{a_path}/rail-accounts"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "merchant-a@okaxis",
            "payeeName": "Merchant A Store",
        }))
        .send()
        .await
        .expect("A create rail account");
    let account: serde_json::Value = created.json().await.expect("account json");
    let account_id = account["id"].as_str().expect("account id").to_string();
    let attested = http
        .post(format!("{a_path}/rail-accounts/{account_id}/attest"))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("A attest");
    assert_eq!(attested.status(), StatusCode::OK);
    let created = http
        .post(format!("{a_path}/invoices"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": "k-order-2",
            "amountFiatMinor": 25000,
            "amountUsdMicros": 300000,
        }))
        .send()
        .await
        .expect("A create invoice");
    let invoice: serde_json::Value = created.json().await.expect("invoice json");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();

    let other = fixture("root").await;
    let cross_get = http
        .get(format!("{}/api/fiat/invoices/{invoice_id}", other.base))
        .bearer_auth(&other.token)
        .send()
        .await
        .expect("other tenant operator get");
    assert_eq!(cross_get.status(), StatusCode::NOT_FOUND);
    let cross_list = http
        .get(format!("{}/api/fiat/invoices", other.base))
        .bearer_auth(&other.token)
        .send()
        .await
        .expect("other tenant operator list");
    assert_eq!(cross_list.status(), StatusCode::OK);
    let cross_list: serde_json::Value = cross_list.json().await.expect("list json");
    assert_eq!(cross_list["invoices"].as_array().map(Vec::len), Some(0));

    fx.cleanup();
    other.cleanup();
}
