//! Whop webhook route proofs (feature `fiat-whop`,
//! CONTRACTS C39): the webhook half of the handler suite,
//! split from `tests.rs` for the file-size gate. The
//! fixture, the seeders and the connect/session helpers
//! live in the parent module; the signing and delivery
//! helpers moved with the tests that use them.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use hmac::{Hmac, Mac};
use reqwest::StatusCode;
use serde_json::{json, Value};
use sha2::Sha256;
use uuid::Uuid;

use super::{
    client, create_session_via_http, fixture, fixture_without_fee_wallet,
    fund_operator_main_wallet, seed_checkout, seed_connection, Fixture, ACCOUNT, AMOUNT_MINOR,
    WEBHOOK_SECRET,
};

fn sign(secret: &str, webhook_id: &str, timestamp: i64, body: &str) -> String {
    let mut mac = <Hmac<Sha256>>::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(format!("{webhook_id}.{timestamp}.{body}").as_bytes());
    let signature = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    format!("v1,{signature}")
}

/// One signed delivery: the timestamp is captured once and
/// used for both the signature and the webhook-timestamp
/// header. A real Whop delivery always carries a matched
/// pair; reading the clock twice (once to sign, once to
/// send) produces an invalid delivery whenever a second
/// boundary falls between the two reads.
fn signed(secret: &str, webhook_id: &str, body: &str) -> (String, i64) {
    let ts = now_unix();
    (sign(secret, webhook_id, ts, body), ts)
}

async fn post_webhook(
    fx: &Fixture,
    connection_id: Uuid,
    webhook_id: &str,
    body: &str,
    signature: &str,
    timestamp: i64,
) -> (StatusCode, Value) {
    let resp = client()
        .post(format!("{}/api/whop/webhook/{connection_id}", fx.base))
        .header("webhook-id", webhook_id)
        .header("webhook-timestamp", timestamp.to_string())
        .header("webhook-signature", signature)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .expect("webhook request");
    let status = resp.status();
    let parsed: Value = resp.json().await.unwrap_or(Value::Null);
    (status, parsed)
}

fn payment_body(
    webhook_id: &str,
    event_type: &str,
    session_id: Uuid,
    checkout_id: Uuid,
    invoice_id: Uuid,
    total: i64,
) -> String {
    json!({
        "id": webhook_id,
        "type": event_type,
        "api_version": "v1",
        "account_id": ACCOUNT,
        "data": {
            "id": "pay_fixture",
            "status": "paid",
            "total": total,
            "metadata": {
                "sweeproute_session_id": session_id.to_string(),
                "sweeproute_checkout_id": checkout_id.to_string(),
                "sweeproute_invoice_id": invoice_id.to_string(),
            }
        }
    })
    .to_string()
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_secs() as i64
}
#[tokio::test]
async fn c39_webhook_with_a_bad_signature_applies_and_records_nothing() {
    let fx = fixture().await;
    let connection_id = seed_connection(&fx).await;
    let (checkout_id, invoice_id) = seed_checkout(&fx).await;
    let (status, created) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK);
    let session_id: Uuid = created["session"]["id"]
        .as_str()
        .expect("session id")
        .parse()
        .expect("session uuid");
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let body = payment_body(
        &webhook_id,
        "payment.succeeded",
        session_id,
        checkout_id,
        invoice_id,
        AMOUNT_MINOR,
    );
    // Signed with the wrong secret: a 401, and nothing moves.
    let (bad, bad_ts) = signed("ws_wrong_secret", &webhook_id, &body);
    let (status, _) = post_webhook(&fx, connection_id, &webhook_id, &body, &bad, bad_ts).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let invoice = fx
        .db
        .get_fiat_invoice(invoice_id)
        .await
        .expect("read invoice")
        .expect("invoice exists");
    assert_eq!(invoice.status, "awaiting_payment");
    let recorded: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM whop_webhook_events")
        .fetch_one(fx.db.test_pool())
        .await
        .expect("count webhook rows");
    assert_eq!(recorded, 0);
}

#[tokio::test]
async fn c39_webhook_success_confirms_and_closes_exactly_once() {
    let fx = fixture().await;
    let connection_id = seed_connection(&fx).await;
    let (checkout_id, invoice_id) = seed_checkout(&fx).await;
    let (status, created) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK);
    let session_id: Uuid = created["session"]["id"]
        .as_str()
        .expect("session id")
        .parse()
        .expect("session uuid");
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let body = payment_body(
        &webhook_id,
        "payment.succeeded",
        session_id,
        checkout_id,
        invoice_id,
        AMOUNT_MINOR,
    );
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, response) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "response: {response}");
    assert_eq!(response["applied"], json!(true));
    let invoice = fx
        .db
        .get_fiat_invoice(invoice_id)
        .await
        .expect("read invoice")
        .expect("invoice exists");
    assert_eq!(invoice.status, "operator_confirmed");
    assert_eq!(invoice.confirmation_method.as_deref(), Some("whop"));
    let checkout = fx
        .db
        .get_unified_checkout(checkout_id)
        .await
        .expect("read checkout")
        .expect("checkout exists");
    assert_eq!(checkout.status, "closed");
    assert_eq!(checkout.closed_via.as_deref(), Some("whop"));
    let session = fx
        .db
        .get_whop_session(session_id)
        .await
        .expect("read session")
        .expect("session exists");
    assert_eq!(session.status, "paid");
    assert_eq!(session.whop_payment_id.as_deref(), Some("pay_fixture"));
    // The same delivery again: acknowledged as a duplicate,
    // applied zero additional times.
    let (status, response) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["duplicate"], json!(true));
    let recorded: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM whop_webhook_events")
        .fetch_one(fx.db.test_pool())
        .await
        .expect("count webhook rows");
    assert_eq!(recorded, 1);
}

#[tokio::test]
async fn c39_fee_pull_failure_blocks_confirmation_and_marks_fee_owed() {
    // No funded operator main wallet: the fee pull cannot be
    // recorded, so the success must NOT confirm (C39.E12).
    let fx = fixture_without_fee_wallet().await;
    let connection_id = seed_connection(&fx).await;
    let (checkout_id, invoice_id) = seed_checkout(&fx).await;
    let (status, created) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK);
    let session_id: Uuid = created["session"]["id"]
        .as_str()
        .expect("session id")
        .parse()
        .expect("session uuid");
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let body = payment_body(
        &webhook_id,
        "payment.succeeded",
        session_id,
        checkout_id,
        invoice_id,
        AMOUNT_MINOR,
    );
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, response) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "the delivery fails so Whop retries it: {response}"
    );
    // The session is parked in the explicit fee-owed state…
    let session = fx
        .db
        .get_whop_session(session_id)
        .await
        .expect("read session")
        .expect("session exists");
    assert_eq!(session.status, "fee_owed");
    // …the invoice is NOT confirmed…
    let invoice = fx
        .db
        .get_fiat_invoice(invoice_id)
        .await
        .expect("read invoice")
        .expect("invoice exists");
    assert_eq!(invoice.status, "awaiting_payment");
    assert_eq!(invoice.confirmation_method, None);
    // …the checkout is still open…
    let checkout = fx
        .db
        .get_unified_checkout(checkout_id)
        .await
        .expect("read checkout")
        .expect("checkout exists");
    assert_eq!(checkout.status, "open");
    // …the delivery claim was released (a retry re-applies)…
    let recorded: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM whop_webhook_events")
        .fetch_one(fx.db.test_pool())
        .await
        .expect("count webhook rows");
    assert_eq!(recorded, 0);
    // …and the reason is in the audit log.
    let audits: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM audit_logs WHERE action = 'whop.fee_pull_failed'")
            .fetch_one(fx.db.test_pool())
            .await
            .expect("count audit rows");
    assert_eq!(audits, 1);

    // Fund the fee wallet and redeliver the SAME webhook:
    // the retry pulls the fee, and only then confirms and
    // closes — exactly once.
    fund_operator_main_wallet(&fx.base, &fx.operator_token).await;
    // Whop's retry is a fresh delivery of the same webhook
    // id and body, signed over a fresh timestamp.
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, response) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "response: {response}");
    assert_eq!(response["applied"], json!(true));
    let session = fx
        .db
        .get_whop_session(session_id)
        .await
        .expect("read session")
        .expect("session exists");
    assert_eq!(session.status, "paid");
    let invoice = fx
        .db
        .get_fiat_invoice(invoice_id)
        .await
        .expect("read invoice")
        .expect("invoice exists");
    assert_eq!(invoice.status, "operator_confirmed");
    assert_eq!(invoice.confirmation_method.as_deref(), Some("whop"));
    let checkout = fx
        .db
        .get_unified_checkout(checkout_id)
        .await
        .expect("read checkout")
        .expect("checkout exists");
    assert_eq!(checkout.status, "closed");
    // Exactly one fee pull, naming this invoice, at the fee
    // locked at invoice creation: USD 1.00 flat + 1% of the
    // invoice's USD 12.00 = 1_120_000 minor units.
    let resp = client()
        .get(format!("{}/api/wallet-registry/fee-pulls", fx.base))
        .bearer_auth(&fx.operator_token)
        .send()
        .await
        .expect("fee pulls request");
    assert_eq!(resp.status(), StatusCode::OK);
    let pulls: Value = resp.json().await.expect("fee pulls body");
    let pulls = pulls["feePulls"].as_array().expect("pull list");
    assert_eq!(pulls.len(), 1, "exactly one pull: {pulls:?}");
    assert_eq!(pulls[0]["invoiceId"], invoice_id.to_string());
    assert_eq!(pulls[0]["amountMinor"], 1_120_000);
}

#[tokio::test]
async fn c39_webhook_for_another_account_is_ignored() {
    let fx = fixture().await;
    let connection_id = seed_connection(&fx).await;
    let (checkout_id, invoice_id) = seed_checkout(&fx).await;
    let (status, created) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK);
    let session_id: Uuid = created["session"]["id"]
        .as_str()
        .expect("session id")
        .parse()
        .expect("session uuid");
    // A correctly signed event that names a different Whop
    // account (the merchant's other business): verified, but
    // not ours to apply.
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let mut envelope: Value = serde_json::from_str(&payment_body(
        &webhook_id,
        "payment.succeeded",
        session_id,
        checkout_id,
        invoice_id,
        AMOUNT_MINOR,
    ))
    .expect("envelope");
    envelope["account_id"] = json!("biz_someone_else");
    let body = envelope.to_string();
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, response) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["applied"], json!(false));
    let session = fx
        .db
        .get_whop_session(session_id)
        .await
        .expect("read session")
        .expect("session exists");
    assert_eq!(session.status, "created");
}

#[tokio::test]
async fn c39_webhook_amount_mismatch_goes_to_review_not_confirmed() {
    let fx = fixture().await;
    let connection_id = seed_connection(&fx).await;
    let (checkout_id, invoice_id) = seed_checkout(&fx).await;
    let (status, created) = create_session_via_http(&fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK);
    let session_id: Uuid = created["session"]["id"]
        .as_str()
        .expect("session id")
        .parse()
        .expect("session uuid");
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let body = payment_body(
        &webhook_id,
        "payment.succeeded",
        session_id,
        checkout_id,
        invoice_id,
        AMOUNT_MINOR + 500,
    );
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, _) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session = fx
        .db
        .get_whop_session(session_id)
        .await
        .expect("read session")
        .expect("session exists");
    assert_eq!(session.status, "needs_review");
    let invoice = fx
        .db
        .get_fiat_invoice(invoice_id)
        .await
        .expect("read invoice")
        .expect("invoice exists");
    assert_eq!(invoice.status, "awaiting_payment");
}

/// Drive one checkout all the way to a paid Whop session and
/// return the ids the dispute/refund tests act on.
async fn paid_session(fx: &Fixture) -> (Uuid, Uuid, Uuid) {
    let connection_id = seed_connection(fx).await;
    let (checkout_id, invoice_id) = seed_checkout(fx).await;
    let (status, created) = create_session_via_http(fx, checkout_id).await;
    assert_eq!(status, StatusCode::OK);
    let session_id: Uuid = created["session"]["id"]
        .as_str()
        .expect("session id")
        .parse()
        .expect("session uuid");
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let body = payment_body(
        &webhook_id,
        "payment.succeeded",
        session_id,
        checkout_id,
        invoice_id,
        AMOUNT_MINOR,
    );
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, _) =
        post_webhook(fx, connection_id, &webhook_id, &body, &signature, signed_ts).await;
    assert_eq!(status, StatusCode::OK);
    (connection_id, session_id, invoice_id)
}

fn dispute_body(
    webhook_id: &str,
    event_type: &str,
    session_id: Uuid,
    dispute_status: &str,
) -> String {
    json!({
        "id": webhook_id,
        "type": event_type,
        "api_version": "v1",
        "account_id": ACCOUNT,
        "data": {
            "id": "dp_fixture",
            "payment_id": "pay_fixture",
            "status": dispute_status,
            "amount": AMOUNT_MINOR,
            "metadata": {
                "sweeproute_session_id": session_id.to_string(),
            }
        }
    })
    .to_string()
}

#[tokio::test]
async fn c39_dispute_events_become_first_class_ledger_states() {
    let fx = fixture().await;
    let (connection_id, session_id, invoice_id) = paid_session(&fx).await;
    // The dispute opens: session moves, ledger records it.
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let body = dispute_body(&webhook_id, "dispute.created", session_id, "needs_response");
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, _) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session = fx
        .db
        .get_whop_session(session_id)
        .await
        .expect("read session")
        .expect("session exists");
    assert_eq!(session.status, "disputed");
    // The dispute is lost: a final ledger state of its own.
    // No refund record will ever exist for this money at Whop.
    let webhook_id = format!("msg_{}", Uuid::new_v4().simple());
    let body = dispute_body(&webhook_id, "dispute.updated", session_id, "lost");
    let (signature, signed_ts) = signed(WEBHOOK_SECRET, &webhook_id, &body);
    let (status, _) = post_webhook(
        &fx,
        connection_id,
        &webhook_id,
        &body,
        &signature,
        signed_ts,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session = fx
        .db
        .get_whop_session(session_id)
        .await
        .expect("read session")
        .expect("session exists");
    assert_eq!(session.status, "dispute_lost");
    let mut kinds: Vec<String> =
        sqlx::query_scalar("SELECT kind FROM whop_ledger_events WHERE session_id = $1")
            .bind(session_id)
            .fetch_all(fx.db.test_pool())
            .await
            .expect("read ledger kinds");
    kinds.sort();
    assert_eq!(kinds, vec!["dispute_lost", "dispute_opened"]);
    // The invoice stays confirmed: the ledger, not a rewritten
    // invoice, is the truth about the dispute.
    let invoice_status: String =
        sqlx::query_scalar("SELECT status FROM fiat_invoices WHERE id = $1")
            .bind(invoice_id)
            .fetch_one(fx.db.test_pool())
            .await
            .expect("read invoice status");
    assert_eq!(invoice_status, "operator_confirmed");
}

#[tokio::test]
async fn c39_refund_click_is_ledgered_first_and_follows_the_provider_total() {
    let fx = fixture().await;
    let (_connection_id, session_id, _invoice_id) = paid_session(&fx).await;
    let resp = client()
        .post(format!(
            "{}/api/projects/{}/whop/sessions/{session_id}/refund",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .json(&json!({}))
        .send()
        .await
        .expect("refund request");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("refund body");
    assert_eq!(body["providerRefundedTotalMinor"], json!(AMOUNT_MINOR));
    assert_eq!(body["session"]["status"], json!("refunded"));
    // The click itself is in the ledger, merchant-origin, with
    // its idempotency key — recorded before the provider call.
    let (origin, has_key): (String, bool) = sqlx::query_as(
        "SELECT origin, idempotency_key IS NOT NULL FROM whop_ledger_events \
         WHERE session_id = $1 AND kind = 'refund'",
    )
    .bind(session_id)
    .fetch_one(fx.db.test_pool())
    .await
    .expect("read refund ledger row");
    assert_eq!(origin, "merchant");
    assert!(has_key);
    // Another project's merchant cannot refund this session.
    let resp = client()
        .post(format!(
            "{}/api/projects/{}/whop/sessions/{session_id}/refund",
            fx.base, fx.other_project_id
        ))
        .bearer_auth(&fx.other_merchant_token)
        .json(&json!({}))
        .send()
        .await
        .expect("foreign refund request");
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn whop_refund_above_session_amount_refused_locally() {
    let fx = fixture().await;
    let (_connection_id, session_id, _invoice_id) = paid_session(&fx).await;
    let requests_before = fx
        .whop
        .received_requests()
        .await
        .expect("wiremock requests")
        .len();
    let resp = client()
        .post(format!(
            "{}/api/projects/{}/whop/sessions/{session_id}/refund",
            fx.base, fx.project_id
        ))
        .bearer_auth(&fx.merchant_token)
        .json(&json!({ "amountMinor": AMOUNT_MINOR + 1 }))
        .send()
        .await
        .expect("over-refund request");
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let requests_after = fx
        .whop
        .received_requests()
        .await
        .expect("wiremock requests")
        .len();
    assert_eq!(
        requests_after, requests_before,
        "provider stub must see zero calls when requested refund exceeds paid amount"
    );
}

#[tokio::test]
async fn whop_refund_zero_and_negative_refused() {
    let fx = fixture().await;
    let (_connection_id, session_id, _invoice_id) = paid_session(&fx).await;
    for bad in [0_i64, -5_i64] {
        let resp = client()
            .post(format!(
                "{}/api/projects/{}/whop/sessions/{session_id}/refund",
                fx.base, fx.project_id
            ))
            .bearer_auth(&fx.merchant_token)
            .json(&json!({ "amountMinor": bad }))
            .send()
            .await
            .expect("non-positive refund request");
        assert_eq!(
            resp.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "expected 422 for amountMinor={bad}"
        );
    }
}
