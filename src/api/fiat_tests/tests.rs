//! Native UPI rail handler tests (feature `fiat`).
//!
//! Scratch Postgres: the full register -> attest -> invoice ->
//! public checkout -> UTR report -> operator confirmation path
//! runs for real over HTTP, and the assertions pin the honest
//! confirmation vocabulary: a payer UTR is a claim, and only the
//! operator's recorded manual confirmation confirms.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use uuid::Uuid;

use super::{start_test_server, test_state};
use crate::api::{RateLimiter, SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS};
use crate::auth::{issue_session_token, SessionClaims};
use crate::db::NodeDb;

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         fiat handler tests must not silently skip",
    )
}

struct Fixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    token: String,
    tenant_id: Uuid,
}

impl Fixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn fixture(role: &str) -> Fixture {
    let url = test_db_url();
    let suffix = format!("fiat_{}_{}", role, Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, _root) = db
        .create_initial_setup(
            &format!("tenant-{role}"),
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            &format!("root-{role}@test.local"),
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let user_id = db
        .create_user(
            tenant.id,
            &format!("{role}@test.local"),
            "test-password-hash",
            role,
        )
        .await
        .expect("create test user");
    let family_id = db
        .create_refresh_family(
            tenant.id,
            user_id,
            &crate::auth::sha256_hex(&format!("refresh-{role}-{user_id}")),
            1,
        )
        .await
        .expect("create session family");
    let session_secret: Vec<u8> = (0u8..32).map(|i| i.wrapping_add(11)).collect();
    let token = issue_session_token(
        &session_secret,
        &SessionClaims {
            user_id,
            tenant_id: tenant.id,
            email: format!("{role}@test.local"),
            role: role.to_string(),
            family_id: Some(family_id),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time")
                .as_secs()
                + 600,
        },
    )
    .expect("session token");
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
        token,
        tenant_id: tenant.id,
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("test client")
}

#[tokio::test]
async fn upi_rail_full_flow_with_honest_confirmation_states() {
    let fx = fixture("root").await;
    let http = client();

    // Register the operator's own VPA: starts unverified.
    let created = http
        .post(format!("{}/api/fiat/rail-accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "pilot@okhdfcbank",
            "payeeName": "Pilot Shop",
        }))
        .send()
        .await
        .expect("create rail account");
    assert_eq!(created.status(), StatusCode::CREATED);
    let account: serde_json::Value = created.json().await.expect("account json");
    assert_eq!(account["verificationStatus"], "unverified");
    let account_id = account["id"].as_str().expect("account id").to_string();

    // An invoice against an unverified account is refused.
    let early = http
        .post(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": "order-1",
            "amountFiatMinor": 10050,
            "amountUsdMicros": 120000,
        }))
        .send()
        .await
        .expect("early invoice");
    assert_eq!(early.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Attest: the stored method names it an attestation.
    let attested = http
        .post(format!(
            "{}/api/fiat/rail-accounts/{account_id}/attest",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("attest");
    assert_eq!(attested.status(), StatusCode::OK);
    let attested: serde_json::Value = attested.json().await.expect("attested json");
    assert_eq!(attested["verificationStatus"], "verified");
    assert_eq!(attested["verificationMethod"], "operator_attestation");
    assert_eq!(attested["verifiedBy"], "root@test.local");

    // Create the invoice: the payload is the UPI standard shape.
    let created = http
        .post(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": "order-1",
            "amountFiatMinor": 10050,
            "amountUsdMicros": 120000,
        }))
        .send()
        .await
        .expect("create invoice");
    assert_eq!(created.status(), StatusCode::CREATED);
    let invoice: serde_json::Value = created.json().await.expect("invoice json");
    assert_eq!(invoice["status"], "awaiting_payment");
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();
    let txn_ref = invoice["txnRef"].as_str().expect("txn ref").to_string();
    let payload = invoice["upiPayload"].as_str().expect("payload").to_string();
    assert_eq!(
        payload,
        format!(
            "upi://pay?pa=pilot%40okhdfcbank&pn=Pilot%20Shop&am=100.50&cu=INR&tr={txn_ref}&tn=SweepRoute%20{txn_ref}"
        )
    );

    // The same external reference cannot be reused.
    let duplicate = http
        .post(format!("{}/api/fiat/invoices", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": "order-1",
            "amountFiatMinor": 10050,
            "amountUsdMicros": 120000,
        }))
        .send()
        .await
        .expect("duplicate invoice");
    assert_eq!(duplicate.status(), StatusCode::CONFLICT);

    // Public checkout: no session, honest state text, QR renders.
    let checkout = http
        .get(format!("{}/api/fiat/checkout/{invoice_id}", fx.base))
        .send()
        .await
        .expect("public checkout");
    assert_eq!(checkout.status(), StatusCode::OK);
    let checkout: serde_json::Value = checkout.json().await.expect("checkout json");
    assert!(
        checkout["invoice"]["confirmationState"]
            .as_str()
            .expect("state text")
            .contains("No payment has been reported"),
        "got {checkout}"
    );
    let qr = http
        .get(format!("{}/api/fiat/checkout/{invoice_id}/qr.svg", fx.base))
        .send()
        .await
        .expect("checkout qr");
    assert_eq!(qr.status(), StatusCode::OK);
    let qr_body = qr.text().await.expect("qr body");
    assert!(qr_body.contains("<svg"), "qr must be svg: {qr_body:.40}");

    // A malformed UTR is refused; a well-formed one is recorded
    // as the payer's claim, in those words.
    let bad_utr = http
        .post(format!("{}/api/fiat/checkout/{invoice_id}/utr", fx.base))
        .json(&serde_json::json!({ "utr": "123" }))
        .send()
        .await
        .expect("bad utr");
    assert_eq!(bad_utr.status(), StatusCode::BAD_REQUEST);
    let reported = http
        .post(format!("{}/api/fiat/checkout/{invoice_id}/utr", fx.base))
        .json(&serde_json::json!({ "utr": "123456789012" }))
        .send()
        .await
        .expect("report utr");
    assert_eq!(reported.status(), StatusCode::OK);
    let reported: serde_json::Value = reported.json().await.expect("reported json");
    assert_eq!(reported["invoice"]["status"], "utr_reported");
    assert_eq!(reported["invoice"]["payerUtr"], "123456789012");
    assert!(
        reported["invoice"]["confirmationState"]
            .as_str()
            .expect("state text")
            .contains("claim only"),
        "got {reported}"
    );

    // Only the operator's manual confirmation confirms, with
    // actor and method recorded.
    let confirmed = http
        .post(format!(
            "{}/api/fiat/invoices/{invoice_id}/confirm",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("confirm");
    assert_eq!(confirmed.status(), StatusCode::OK);
    let confirmed: serde_json::Value = confirmed.json().await.expect("confirmed json");
    assert_eq!(confirmed["status"], "operator_confirmed");
    assert_eq!(confirmed["confirmationMethod"], "operator_manual_bank_app");
    assert_eq!(confirmed["confirmedBy"], "root@test.local");
    assert!(
        confirmed["confirmationState"]
            .as_str()
            .expect("state text")
            .contains("manual confirmation"),
        "got {confirmed}"
    );

    // Terminal: no second confirmation, no late UTR, no QR.
    let again = http
        .post(format!(
            "{}/api/fiat/invoices/{invoice_id}/confirm",
            fx.base
        ))
        .bearer_auth(&fx.token)
        .send()
        .await
        .expect("confirm again");
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
    let late_utr = http
        .post(format!("{}/api/fiat/checkout/{invoice_id}/utr", fx.base))
        .json(&serde_json::json!({ "utr": "123456789012" }))
        .send()
        .await
        .expect("late utr");
    assert_eq!(late_utr.status(), StatusCode::CONFLICT);
    let closed_qr = http
        .get(format!("{}/api/fiat/checkout/{invoice_id}/qr.svg", fx.base))
        .send()
        .await
        .expect("closed qr");
    assert_eq!(closed_qr.status(), StatusCode::CONFLICT);

    fx.cleanup();
}

struct MerchantFixture {
    base: String,
    server: tokio::task::JoinHandle<()>,
    secrets_dir: std::path::PathBuf,
    operator_token: String,
    merchant_token: String,
    other_merchant_token: String,
    project_a: Uuid,
    project_b: Uuid,
}

impl MerchantFixture {
    fn cleanup(self) {
        self.server.abort();
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn merchant_fixture() -> MerchantFixture {
    let url = test_db_url();
    let suffix = format!("fiat_merchant_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, root_row) = db
        .create_initial_setup(
            "tenant-merchant-rails",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "root-merchant@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");
    let session_secret: Vec<u8> = (0u8..32).map(|i| i.wrapping_add(23)).collect();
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
                &crate::auth::sha256_hex(&format!("refresh-{email}")),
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
    async fn project_for(db: &NodeDb, tenant_id: Uuid, name: &str) -> Uuid {
        db.create_project(
            tenant_id,
            name,
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("test-api-key-{name}-{tenant_id}")),
            0,
        )
        .await
        .expect("create test project")
        .id
    }
    // create_initial_setup already created the root user with
    // this email; a second create_user would violate the
    // unique email constraint.
    let root_id = root_row.id;
    let operator_token = token_for(
        &db,
        tenant.id,
        root_id,
        "root-merchant@test.local",
        "root",
        &session_secret,
    )
    .await;
    let project_a = project_for(&db, tenant.id, "Merchant A").await;
    let project_b = project_for(&db, tenant.id, "Merchant B").await;
    let merchant_id = db
        .create_user(
            tenant.id,
            "merchant-a@test.local",
            "test-password-hash",
            "merchant_admin",
        )
        .await
        .expect("create merchant user");
    db.upsert_membership(tenant.id, merchant_id, project_a, "merchant_admin")
        .await
        .expect("grant merchant A membership");
    let merchant_token = token_for(
        &db,
        tenant.id,
        merchant_id,
        "merchant-a@test.local",
        "merchant_admin",
        &session_secret,
    )
    .await;
    let other_id = db
        .create_user(
            tenant.id,
            "merchant-b@test.local",
            "test-password-hash",
            "merchant_admin",
        )
        .await
        .expect("create other merchant user");
    db.upsert_membership(tenant.id, other_id, project_b, "merchant_admin")
        .await
        .expect("grant merchant B membership");
    let other_merchant_token = token_for(
        &db,
        tenant.id,
        other_id,
        "merchant-b@test.local",
        "merchant_admin",
        &session_secret,
    )
    .await;
    let (mut state, secrets_dir) = test_state(
        RateLimiter::new(1000, 60),
        RateLimiter::new(SENSITIVE_AUTH_MAX_ATTEMPTS, SENSITIVE_AUTH_WINDOW_SECS),
        session_secret,
    );
    let state_mut = Arc::get_mut(&mut state).expect("unique test state");
    state_mut.db = db.clone();
    let (base, server) = start_test_server(Arc::clone(&state)).await;
    MerchantFixture {
        base,
        server,
        secrets_dir,
        operator_token,
        merchant_token,
        other_merchant_token,
        project_a,
        project_b,
    }
}

#[tokio::test]
async fn merchant_rail_account_and_invoice_stay_in_the_merchants_own_scope() {
    let fx = merchant_fixture().await;
    let http = client();
    let project_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_a);
    let other_path = format!("{}/api/projects/{}/fiat", fx.base, fx.project_b);

    // The merchant registers his OWN VPA inside his project.
    let created = http
        .post(format!("{project_path}/rail-accounts"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "merchant-a@okaxis",
            "payeeName": "Merchant A Store",
        }))
        .send()
        .await
        .expect("merchant create rail account");
    assert_eq!(created.status(), StatusCode::CREATED);
    let account: serde_json::Value = created.json().await.expect("account json");
    assert_eq!(account["accountScope"], "merchant");
    assert_eq!(
        account["projectId"].as_str().expect("project id"),
        fx.project_a.to_string()
    );
    let account_id = account["id"].as_str().expect("account id").to_string();

    // The operator sees the merchant account in his tenant
    // oversight list, labelled as the merchant's.
    let oversight = http
        .get(format!("{}/api/fiat/rail-accounts", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator oversight list");
    assert_eq!(oversight.status(), StatusCode::OK);
    let oversight: serde_json::Value = oversight.json().await.expect("oversight json");
    assert_eq!(oversight["railAccounts"].as_array().map(Vec::len), Some(1));
    assert_eq!(oversight["railAccounts"][0]["accountScope"], "merchant");

    // The merchant cannot use the operator's tenant routes.
    let tenant_route = http
        .post(format!("{}/api/fiat/rail-accounts", fx.base))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "sneaky@okaxis",
            "payeeName": "Sneaky",
        }))
        .send()
        .await
        .expect("merchant on tenant route");
    assert_eq!(tenant_route.status(), StatusCode::FORBIDDEN);

    // The operator cannot write through the merchant routes.
    let operator_on_merchant = http
        .post(format!("{project_path}/rail-accounts"))
        .bearer_auth(&fx.operator_token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "operator@okaxis",
            "payeeName": "Operator",
        }))
        .send()
        .await
        .expect("operator on merchant route");
    assert_eq!(operator_on_merchant.status(), StatusCode::FORBIDDEN);

    // Another merchant cannot attest this account, through
    // either project path.
    let cross_attest = http
        .post(format!("{other_path}/rail-accounts/{account_id}/attest"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("cross attest");
    assert_eq!(cross_attest.status(), StatusCode::NOT_FOUND);
    let foreign_path_attest = http
        .post(format!("{project_path}/rail-accounts/{account_id}/attest"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("foreign path attest");
    assert_eq!(foreign_path_attest.status(), StatusCode::FORBIDDEN);

    // The owner attests: the method names a merchant
    // attestation, not an operator one and not a bank proof.
    let attested = http
        .post(format!("{project_path}/rail-accounts/{account_id}/attest"))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant attest");
    assert_eq!(attested.status(), StatusCode::OK);
    let attested: serde_json::Value = attested.json().await.expect("attested json");
    assert_eq!(attested["verificationMethod"], "merchant_attestation");
    assert_eq!(attested["verifiedBy"], "merchant-a@test.local");

    // The merchant creates an invoice on his own account; the
    // payload pays HIS VPA.
    let created = http
        .post(format!("{project_path}/invoices"))
        .bearer_auth(&fx.merchant_token)
        .json(&serde_json::json!({
            "railAccountId": account_id,
            "externalRef": "m-order-1",
            "amountFiatMinor": 25000,
            "amountUsdMicros": 300000,
        }))
        .send()
        .await
        .expect("merchant create invoice");
    assert_eq!(created.status(), StatusCode::CREATED);
    let invoice: serde_json::Value = created.json().await.expect("invoice json");
    assert_eq!(invoice["accountScope"], "merchant");
    assert_eq!(
        invoice["payeeVpa"], "merchant-a@okaxis",
        "checkout must pay the merchant's own VPA: {invoice}"
    );
    let invoice_id = invoice["id"].as_str().expect("invoice id").to_string();

    // Public checkout shows the merchant as payee.
    let checkout = http
        .get(format!("{}/api/fiat/checkout/{invoice_id}", fx.base))
        .send()
        .await
        .expect("public checkout");
    let checkout: serde_json::Value = checkout.json().await.expect("checkout json");
    assert_eq!(checkout["invoice"]["payeeName"], "Merchant A Store");
    assert_eq!(checkout["invoice"]["payeeVpa"], "merchant-a@okaxis");

    // The payer reports a UTR (a claim, as always).
    let reported = http
        .post(format!("{}/api/fiat/checkout/{invoice_id}/utr", fx.base))
        .json(&serde_json::json!({ "utr": "123456789012" }))
        .send()
        .await
        .expect("report utr");
    assert_eq!(reported.status(), StatusCode::OK);

    // The operator cannot confirm the merchant's invoice:
    // he cannot see the merchant's bank account.
    let operator_confirm = http
        .post(format!(
            "{}/api/fiat/invoices/{invoice_id}/confirm",
            fx.base
        ))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("operator confirm merchant invoice");
    assert_eq!(operator_confirm.status(), StatusCode::NOT_FOUND);

    // Another merchant cannot confirm it either.
    let cross_confirm = http
        .post(format!("{other_path}/invoices/{invoice_id}/confirm"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("cross confirm");
    assert_eq!(cross_confirm.status(), StatusCode::NOT_FOUND);

    // The owner confirms from his own bank app.
    let confirmed = http
        .post(format!("{project_path}/invoices/{invoice_id}/confirm"))
        .bearer_auth(&fx.merchant_token)
        .send()
        .await
        .expect("merchant confirm");
    assert_eq!(confirmed.status(), StatusCode::OK);
    let confirmed: serde_json::Value = confirmed.json().await.expect("confirmed json");
    assert_eq!(confirmed["confirmationMethod"], "merchant_manual_bank_app");
    assert_eq!(confirmed["confirmedBy"], "merchant-a@test.local");
    assert!(
        confirmed["confirmationState"]
            .as_str()
            .expect("state text")
            .contains("The merchant confirmed receipt"),
        "got {confirmed}"
    );

    // The other merchant's invoice list stays empty.
    let other_list = http
        .get(format!("{other_path}/invoices"))
        .bearer_auth(&fx.other_merchant_token)
        .send()
        .await
        .expect("other merchant list");
    assert_eq!(other_list.status(), StatusCode::OK);
    let other_list: serde_json::Value = other_list.json().await.expect("list json");
    assert_eq!(other_list["invoices"].as_array().map(Vec::len), Some(0));

    fx.cleanup();
}

#[tokio::test]
async fn upi_rail_routes_refuse_roles_without_the_fiat_grant() {
    let fx = fixture("viewer").await;
    let denied = client()
        .post(format!("{}/api/fiat/rail-accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "pilot@okhdfcbank",
            "payeeName": "Pilot Shop",
        }))
        .send()
        .await
        .expect("denied create");
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    fx.cleanup();
}

#[tokio::test]
async fn upi_rail_accounts_are_tenant_scoped() {
    let fx = fixture("root").await;
    let http = client();
    let created = http
        .post(format!("{}/api/fiat/rail-accounts", fx.base))
        .bearer_auth(&fx.token)
        .json(&serde_json::json!({
            "rail": "upi",
            "vpa": "pilot@okhdfcbank",
            "payeeName": "Pilot Shop",
        }))
        .send()
        .await
        .expect("create rail account");
    assert_eq!(created.status(), StatusCode::CREATED);

    // A second tenant sees an empty list, never the first
    // tenant's account.
    let other = fixture("root").await;
    assert_ne!(fx.tenant_id, other.tenant_id);
    let list = http
        .get(format!("{}/api/fiat/rail-accounts", other.base))
        .bearer_auth(&other.token)
        .send()
        .await
        .expect("other tenant list");
    assert_eq!(list.status(), StatusCode::OK);
    let list: serde_json::Value = list.json().await.expect("list json");
    assert_eq!(list["railAccounts"].as_array().map(Vec::len), Some(0));

    fx.cleanup();
    other.cleanup();
}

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
