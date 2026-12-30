//! Gmail poller integration tests (feature `fiat-gmail`).
//!
//! Scratch Postgres plus a stubbed Google: the poll cycle
//! runs for real against the Gmail adapter (profile, list,
//! raw fetch), the trust gate judges recorded message
//! shapes, and the assertions pin the design rules: only
//! allowlisted senders are fetched, a verified alert records
//! its extracted fields, a forged alert records its
//! rejection reason, a re-poll records nothing twice, and an
//! expired token refreshes through the secret provider.

use std::sync::Arc;

use base64::Engine;
use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::db::NodeDb;
use crate::fiat_gmail::client::GmailClient;
use crate::fiat_gmail::poller::poll_connection;
use crate::fiat_gmail::GmailAppConfig;
use crate::secrets::{FileSecretProvider, SecretProvider};

fn test_db_url() -> String {
    std::env::var("SWEEPROUTE_TEST_DATABASE_URL").expect(
        "SWEEPROUTE_TEST_DATABASE_URL must point at a scratch Postgres (CI service); \
         gmail poller tests must not silently skip",
    )
}

const VERIFIED_EML: &str = "Authentication-Results: mx.google.com; \
    spf=pass smtp.mailfrom=hdfcbank.com; dkim=pass header.d=hdfcbank.com\r\n\
    From: HDFC Bank <alerts@hdfcbank.com>\r\n\
    Subject: Payment received\r\n\
    Content-Type: text/plain; charset=utf-8\r\n\r\n\
    You received INR 1,000.00 from TEST PAYER. UTR: HDFC123456789012\r\n";

const FORGED_EML: &str = "Authentication-Results: mx.google.com; \
    spf=fail smtp.mailfrom=hdfcbank.com; dkim=pass header.d=hdfcbank.com\r\n\
    From: HDFC Bank <alerts@hdfcbank.com>\r\n\
    Subject: Payment received\r\n\
    Content-Type: text/plain; charset=utf-8\r\n\r\n\
    You received INR 9,999.00 from ATTACKER. UTR: FAKE123456789012\r\n";

fn raw_body(eml: &str) -> serde_json::Value {
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(eml.as_bytes());
    serde_json::json!({ "raw": encoded })
}

struct Fixture {
    db: NodeDb,
    secrets: Arc<dyn SecretProvider>,
    secrets_dir: std::path::PathBuf,
    app: GmailAppConfig,
    client: GmailClient,
    tenant_id: Uuid,
    _google: MockServer,
}

impl Fixture {
    fn cleanup(self) {
        let _ = std::fs::remove_dir_all(self.secrets_dir);
    }
}

async fn fixture(history_id: u64) -> Fixture {
    fixture_with_messages(&[("m1", VERIFIED_EML), ("m2", FORGED_EML)], history_id).await
}

async fn fixture_with_messages(messages: &[(&str, &str)], history_id: u64) -> Fixture {
    let url = test_db_url();
    let suffix = format!("gmailpoll_{}", Uuid::new_v4().simple());
    let db = NodeDb::connect_isolated_test_db(&url, &suffix).await;
    db.migrate().await.expect("migrate isolated test db");
    let (tenant, _root) = db
        .create_initial_setup(
            "tenant-gmailpoll",
            "hybrid",
            "0x0000000000000000000000000000000000000000",
            "setup-gmailpoll@test.local",
            "test-password-hash",
        )
        .await
        .expect("create test tenant");

    let secrets_dir =
        std::env::temp_dir().join(format!("sweeproute-gmail-poll-test-{}", Uuid::new_v4()));
    let secrets: Arc<dyn SecretProvider> = Arc::new(
        FileSecretProvider::with_master_key(
            &secrets_dir,
            &SecretString::from("gmail-poll-test-master-key-32-chars".to_string()),
        )
        .expect("test secret provider"),
    );
    let (client_secret_ref, _) = secrets
        .put(
            "gmail-poll-client-secret",
            &SecretString::from("test-client-secret".to_string()),
        )
        .expect("store client secret");

    let google = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "emailAddress": "bank-alerts@gmail.com",
            "messagesTotal": 2,
            "threadsTotal": 2,
            "historyId": history_id,
        })))
        .mount(&google)
        .await;
    let listed: Vec<serde_json::Value> = messages
        .iter()
        .map(|(id, _)| serde_json::json!({ "id": id }))
        .collect();
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "messages": listed,
            "resultSizeEstimate": messages.len(),
        })))
        .mount(&google)
        .await;
    for (id, eml) in messages {
        Mock::given(method("GET"))
            .and(path(format!("/gmail/v1/users/me/messages/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(raw_body(eml)))
            .mount(&google)
            .await;
    }
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "access-token-2",
            "refresh_token": "refresh-token-2",
            "expires_in": 3600,
            "scope": "https://www.googleapis.com/auth/gmail.readonly",
            "token_type": "Bearer",
        })))
        .mount(&google)
        .await;

    let app = GmailAppConfig {
        client_id: "test-client-id".to_string(),
        client_secret_ref: client_secret_ref.as_str().to_string(),
        redirect_uri: "http://127.0.0.1/api/fiat/gmail/callback".to_string(),
        api_base_url: Some(google.uri()),
        token_base_url: Some(google.uri()),
    };
    let client = GmailClient::new(&google.uri()).expect("gmail client");
    Fixture {
        db,
        secrets,
        secrets_dir,
        app,
        client,
        tenant_id: tenant.id,
        _google: google,
    }
}

/// Rebuild a fixture's stubbed Google with a different
/// message set (the invoice-dependent tests know their
/// message bodies only after seeding an invoice). The
/// database, secret provider and tenant carry over; the app
/// config and client are re-pointed at the new mock.
async fn rebuild_with_messages(fx: Fixture, messages: &[(&str, &str)], history_id: u64) -> Fixture {
    let google = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "emailAddress": "bank-alerts@gmail.com",
            "messagesTotal": messages.len(),
            "threadsTotal": messages.len(),
            "historyId": history_id,
        })))
        .mount(&google)
        .await;
    let listed: Vec<serde_json::Value> = messages
        .iter()
        .map(|(id, _)| serde_json::json!({ "id": id }))
        .collect();
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "messages": listed,
            "resultSizeEstimate": messages.len(),
        })))
        .mount(&google)
        .await;
    for (id, eml) in messages {
        Mock::given(method("GET"))
            .and(path(format!("/gmail/v1/users/me/messages/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(raw_body(eml)))
            .mount(&google)
            .await;
    }
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "access-token-2",
            "refresh_token": "refresh-token-2",
            "expires_in": 3600,
            "scope": "https://www.googleapis.com/auth/gmail.readonly",
            "token_type": "Bearer",
        })))
        .mount(&google)
        .await;
    let app = GmailAppConfig {
        client_id: fx.app.client_id.clone(),
        client_secret_ref: fx.app.client_secret_ref.clone(),
        redirect_uri: fx.app.redirect_uri.clone(),
        api_base_url: Some(google.uri()),
        token_base_url: Some(google.uri()),
    };
    let client = GmailClient::new(&google.uri()).expect("gmail client");
    Fixture {
        db: fx.db,
        secrets: fx.secrets,
        secrets_dir: fx.secrets_dir,
        app,
        client,
        tenant_id: fx.tenant_id,
        _google: google,
    }
}

/// Seed one connection whose tokens live in the secret
/// provider, with the HDFC allowlist configured. `project`
/// selects the scope: None is the operator's own connection,
/// Some is a merchant's connection in that project.
async fn seed_connection(
    fx: &Fixture,
    expired: bool,
    project: Option<Uuid>,
) -> crate::db::GmailConnectionRecord {
    let (access_ref, access_fp) = fx
        .secrets
        .put(
            "gmail-seed-access-token",
            &SecretString::from("access-token-1".to_string()),
        )
        .expect("store access token");
    let (refresh_ref, refresh_fp) = fx
        .secrets
        .put(
            "gmail-seed-refresh-token",
            &SecretString::from("refresh-token-1".to_string()),
        )
        .expect("store refresh token");
    let _seeded = fx
        .db
        .upsert_gmail_connection(
            fx.tenant_id,
            project,
            "bank-alerts@gmail.com",
            access_ref.as_str(),
            &access_fp,
            Some((refresh_ref.as_str(), &refresh_fp)),
            Some(if expired { -10 } else { 3600 }),
        )
        .await
        .expect("seed connection");
    fx.db
        .update_gmail_allowlist(
            fx.tenant_id,
            project,
            &serde_json::json!([
                { "sender": "alerts@hdfcbank.com", "dkimDomain": "hdfcbank.com" }
            ]),
        )
        .await
        .expect("set allowlist")
        .expect("connection updated")
}

#[tokio::test]
async fn poll_records_verified_and_rejected_and_never_twice() {
    let fx = fixture(9001).await;
    let connection = seed_connection(&fx, false, None).await;

    let (summary, confirmed) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
            .await
            .expect("poll succeeds");
    assert_eq!(summary.verified, 1);
    assert_eq!(summary.rejected, 1);
    assert_eq!(summary.already_recorded, 0);
    assert!(confirmed.is_empty(), "no invoices exist to confirm");

    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts");
    assert_eq!(alerts.len(), 2);
    let verified = alerts
        .iter()
        .find(|a| a.verdict == "verified")
        .expect("verified alert recorded");
    assert_eq!(verified.gmail_message_id, "m1");
    assert_eq!(verified.amount_minor, Some(100_000));
    assert_eq!(verified.currency.as_deref(), Some("INR"));
    assert_eq!(verified.payment_ref.as_deref(), Some("HDFC123456789012"));
    assert_eq!(verified.payer_name.as_deref(), Some("TEST PAYER"));
    assert_eq!(verified.outcome, "unmatched");
    assert_eq!(verified.dkim_domain.as_deref(), Some("hdfcbank.com"));
    let rejected = alerts
        .iter()
        .find(|a| a.verdict == "rejected")
        .expect("rejected alert recorded");
    assert_eq!(rejected.gmail_message_id, "m2");
    assert_eq!(rejected.reject_reason.as_deref(), Some("spf_not_pass"));
    assert_eq!(rejected.outcome, "rejected");
    assert_eq!(rejected.amount_minor, None);

    // The watermark advanced to the profile's historyId.
    let after = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read connection")
        .expect("connection row");
    assert_eq!(after.history_id.as_deref(), Some("9001"));

    // A second poll against the advanced watermark is a
    // no-op, and replaying the ORIGINAL connection snapshot
    // (stale watermark) still records nothing twice: the
    // message-id unique constraint absorbs the replay.
    let (again, _) = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &after)
        .await
        .expect("second poll succeeds");
    assert_eq!(again, crate::fiat_gmail::poller::PollSummary::default());
    let (replay, _) = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
        .await
        .expect("replay poll succeeds");
    assert_eq!(replay.already_recorded, 2);
    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts after replay");
    assert_eq!(alerts.len(), 2);
    fx.cleanup();
}

fn eml_with_ref(reference: &str, amount: &str, include_ref: bool) -> String {
    let ref_line = if include_ref {
        format!(" UTR: {reference}")
    } else {
        String::new()
    };
    format!(
        "Authentication-Results: mx.google.com; \
         spf=pass smtp.mailfrom=hdfcbank.com; dkim=pass header.d=hdfcbank.com\r\n\
         From: HDFC Bank <alerts@hdfcbank.com>\r\n\
         Subject: Payment received\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         You received INR {amount} from TEST PAYER.{ref_line}\r\n"
    )
}

/// Seed one open operator-scope fiat invoice for the
/// fixture's tenant; returns the created record (its
/// generated transaction reference is the match key).
async fn seed_invoice(
    fx: &Fixture,
    amount_minor: i64,
    project: Option<Uuid>,
) -> crate::db::FiatInvoiceRecord {
    let account = fx
        .db
        .create_fiat_rail_account(
            fx.tenant_id,
            project,
            "upi",
            &format!("pilot-{}@okhdfcbank", Uuid::new_v4().simple()),
            "Pilot Shop",
        )
        .await
        .expect("create rail account");
    fx.db
        .create_fiat_invoice(
            fx.tenant_id,
            account.id,
            &format!("order-gmail-{}", Uuid::new_v4().simple()),
            amount_minor,
            "INR",
            1_200_000,
        )
        .await
        .expect("create fiat invoice")
}

#[tokio::test]
async fn poll_matches_alert_to_invoice_and_confirms_with_bank_alert_evidence() {
    // The invoice must exist before the mock is built: the
    // alert body carries the invoice's own reference.
    let fx = fixture_with_messages(&[], 9001).await;
    let invoice = seed_invoice(&fx, 100_000, None).await;
    // Rebuild the Google stub with the real reference in the
    // alert body.
    let eml = eml_with_ref(&invoice.txn_ref, "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("m1", &eml)], 9002).await;
    let connection = seed_connection(&fx, false, None).await;

    let (summary, confirmed) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
            .await
            .expect("poll succeeds");
    assert_eq!(summary.verified, 1);
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].id, invoice.id);
    assert_eq!(confirmed[0].status, "operator_confirmed");
    assert_eq!(
        confirmed[0].confirmation_method.as_deref(),
        Some("bank_alert_email")
    );
    assert_eq!(confirmed[0].confirmed_by.as_deref(), Some("gmail-poller"));

    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts");
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].outcome, "matched");
    assert_eq!(alerts[0].invoice_id, Some(invoice.id));
    fx.cleanup();
}

#[tokio::test]
async fn poll_sends_partial_evidence_to_review_and_confirms_nothing() {
    let fx = fixture_with_messages(&[], 9001).await;
    // The alert will quote this invoice's reference but the
    // WRONG amount (invoice is 90_000, alert says 1,000.00),
    // and a second invoice will match an amount-only alert.
    let invoice = seed_invoice(&fx, 90_000, None).await;
    let eml_ref_wrong_amount = eml_with_ref(&invoice.txn_ref, "1,000.00", true);
    let eml_amount_only = eml_with_ref("", "900.00", false);
    let fx = rebuild_with_messages(
        fx,
        &[("m1", &eml_ref_wrong_amount), ("m2", &eml_amount_only)],
        9002,
    )
    .await;
    let connection = seed_connection(&fx, false, None).await;

    let (summary, confirmed) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
            .await
            .expect("poll succeeds");
    assert_eq!(summary.verified, 2);
    assert!(confirmed.is_empty(), "partial evidence confirms nothing");

    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts");
    assert_eq!(alerts.len(), 2);
    for alert in &alerts {
        assert_eq!(
            alert.outcome, "review",
            "alert {} must be review",
            alert.gmail_message_id
        );
    }
    let still_open = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, None)
        .await
        .expect("list open invoices");
    assert_eq!(still_open.len(), 1, "the invoice stays open");
    fx.cleanup();
}

#[tokio::test]
async fn replay_after_match_does_not_confirm_a_second_invoice() {
    let fx = fixture_with_messages(&[], 9001).await;
    let first = seed_invoice(&fx, 100_000, None).await;
    let eml = eml_with_ref(&first.txn_ref, "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("m1", &eml)], 9002).await;
    let connection = seed_connection(&fx, false, None).await;
    let (_summary, confirmed) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
            .await
            .expect("first poll succeeds");
    assert_eq!(confirmed.len(), 1);

    // A second invoice for the same amount appears later.
    // Replaying the same alert (the mock still lists it, the
    // watermark has advanced) must not confirm it: the alert
    // is already recorded and already matched.
    let second = seed_invoice(&fx, 100_000, None).await;
    let after = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read connection")
        .expect("connection row");
    let (_summary, confirmed) = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &after)
        .await
        .expect("replay poll succeeds");
    assert!(confirmed.is_empty(), "a replayed alert confirms nothing");
    let open = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, None)
        .await
        .expect("list open invoices");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, second.id, "the second invoice stays open");
    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts");
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].outcome, "matched");
    fx.cleanup();
}

#[tokio::test]
async fn disconnect_stops_polling_and_matching() {
    let fx = fixture_with_messages(&[], 9001).await;
    let invoice = seed_invoice(&fx, 100_000, None).await;
    let eml = eml_with_ref(&invoice.txn_ref, "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("m1", &eml)], 9002).await;
    let connection = seed_connection(&fx, false, None).await;

    // Disconnect before any poll: the connection leaves the
    // poller's work list, its token references are dropped,
    // and a poll attempt against it can neither fetch nor
    // match.
    let before = fx
        .db
        .disconnect_gmail_connection(fx.tenant_id, None, connection.id)
        .await
        .expect("disconnect")
        .expect("connection was live");
    assert!(before.access_token_ref.is_some());
    let work_list = fx
        .db
        .list_connected_gmail_connections()
        .await
        .expect("poller work list");
    assert!(
        work_list.iter().all(|c| c.id != connection.id),
        "disconnected connections are never polled"
    );
    // The disconnect handler also deletes the token values
    // from the secret provider; do that here, as it does.
    for stored in [&before.access_token_ref, &before.refresh_token_ref]
        .into_iter()
        .flatten()
    {
        let reference = crate::secrets::SecretRef::parse(stored).expect("stored ref parses");
        fx.secrets.delete(&reference).expect("delete token value");
    }
    let result = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection).await;
    assert!(result.is_err(), "a disconnected connection cannot poll");
    let open = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, None)
        .await
        .expect("list open invoices");
    assert_eq!(open.len(), 1, "nothing was confirmed");
    let alerts = fx
        .db
        .list_gmail_alerts(connection.id, 10)
        .await
        .expect("list alerts");
    assert!(alerts.is_empty(), "nothing was recorded");
    fx.cleanup();
}

#[tokio::test]
async fn merchant_scope_alert_matches_merchant_invoice() {
    let fx = fixture_with_messages(&[], 9001).await;
    let project = fx
        .db
        .create_project(
            fx.tenant_id,
            "gmail-merchant-shop",
            "0x1000000000000000000000000000000000000003",
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("test-api-key-gmailpoll-{}", fx.tenant_id)),
            0,
        )
        .await
        .expect("create project");
    let invoice = seed_invoice(&fx, 100_000, Some(project.id)).await;
    let eml = eml_with_ref(&invoice.txn_ref, "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("m1", &eml)], 9002).await;
    let connection = seed_connection(&fx, false, Some(project.id)).await;

    let (_summary, confirmed) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
            .await
            .expect("merchant poll succeeds");
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].id, invoice.id);
    assert_eq!(confirmed[0].project_id, Some(project.id));
    // The operator scope sees no open-invoice side effects:
    // the confirmed invoice is the merchant's, in his scope.
    let operator_open = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, None)
        .await
        .expect("operator open invoices");
    assert!(operator_open.is_empty());
    fx.cleanup();
}

/// Create one merchant project in the fixture's tenant.
async fn seed_project(fx: &Fixture, name: &str, wallet: &str) -> Uuid {
    fx.db
        .create_project(
            fx.tenant_id,
            name,
            wallet,
            "merchant_absorbs",
            None,
            "secret://file/test-webhook-ref",
            "test-webhook-fingerprint",
            &crate::auth::sha256_hex(&format!("test-api-key-{name}-{}", fx.tenant_id)),
            0,
        )
        .await
        .expect("create project")
        .id
}

/// TENANT ISOLATION (clause C41.E2): an alert read from
/// merchant A's mailbox whose payment reference collides
/// with merchant B's open invoice must never confirm B's
/// invoice. The matcher pool for a connection is that
/// connection's own (tenant, project) scope only, so the
/// colliding reference finds no candidate in A's scope and
/// the alert lands in A's unmatched pile. The second stage
/// pins the same rule for the operator mailbox against a
/// merchant invoice: the operator scope is its own scope,
/// never a fallback pool over merchant invoices.
#[tokio::test]
async fn merchant_a_alert_with_reference_colliding_with_merchant_b_invoice_never_confirms_b() {
    let fx = fixture_with_messages(&[], 9001).await;
    let project_a = seed_project(
        &fx,
        "gmail-merchant-a",
        "0x100000000000000000000000000000000000000a",
    )
    .await;
    let project_b = seed_project(
        &fx,
        "gmail-merchant-b",
        "0x100000000000000000000000000000000000000b",
    )
    .await;
    // Merchant B's open invoice, its transaction reference
    // forced to the exact value merchant A's bank alert will
    // carry (references are derived from the invoice id in
    // production; the collision is staged directly, which is
    // the only way two scopes can ever share one reference).
    let invoice_b = seed_invoice(&fx, 100_000, Some(project_b)).await;
    sqlx::query("UPDATE fiat_invoices SET txn_ref = 'COLLIDE12345678' WHERE id = $1")
        .bind(invoice_b.id)
        .execute(fx.db.test_pool())
        .await
        .expect("force colliding reference");
    // Merchant A's own open invoice, for the operator stage.
    let invoice_a = seed_invoice(&fx, 100_000, Some(project_a)).await;

    // Stage 1: A's mailbox receives a verified alert quoting
    // B's reference and B's exact amount.
    let eml = eml_with_ref("COLLIDE12345678", "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("mA1", &eml)], 9002).await;
    let connection_a = seed_connection(&fx, false, Some(project_a)).await;
    let (summary, confirmed) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection_a)
            .await
            .expect("merchant A poll succeeds");
    assert_eq!(summary.verified, 1);
    assert!(
        confirmed.is_empty(),
        "a colliding reference in another merchant's scope confirms nothing"
    );
    let alerts_a = fx
        .db
        .list_gmail_alerts(connection_a.id, 10)
        .await
        .expect("list merchant A alerts");
    assert_eq!(alerts_a.len(), 1);
    assert_eq!(
        alerts_a[0].outcome, "unmatched",
        "the alert lands in merchant A's own unmatched pile"
    );
    assert_eq!(alerts_a[0].invoice_id, None);
    let open_b = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, Some(project_b))
        .await
        .expect("merchant B open invoices");
    assert_eq!(open_b.len(), 1, "merchant B's invoice is untouched");
    assert_eq!(open_b[0].id, invoice_b.id);
    assert_eq!(open_b[0].status, "awaiting_payment");

    // Stage 2: the operator's mailbox receives a verified
    // alert quoting merchant A's own reference and amount.
    // The operator connection matches operator-scope
    // invoices only, so A's invoice stays open and the
    // alert lands in the operator's unmatched pile.
    let eml_operator = eml_with_ref(&invoice_a.txn_ref, "1,000.00", true);
    let fx = rebuild_with_messages(fx, &[("mO1", &eml_operator)], 9003).await;
    let connection_operator = seed_connection(&fx, false, None).await;
    let (summary, confirmed) = poll_connection(
        &fx.db,
        &fx.secrets,
        &fx.app,
        &fx.client,
        &connection_operator,
    )
    .await
    .expect("operator poll succeeds");
    assert_eq!(summary.verified, 1);
    assert!(
        confirmed.is_empty(),
        "the operator mailbox never confirms a merchant invoice"
    );
    let alerts_operator = fx
        .db
        .list_gmail_alerts(connection_operator.id, 10)
        .await
        .expect("list operator alerts");
    assert_eq!(alerts_operator.len(), 1);
    assert_eq!(alerts_operator[0].outcome, "unmatched");
    let open_a = fx
        .db
        .list_open_fiat_invoices(fx.tenant_id, Some(project_a))
        .await
        .expect("merchant A open invoices");
    assert_eq!(open_a.len(), 1, "merchant A's invoice is untouched");
    assert_eq!(open_a[0].id, invoice_a.id);
    fx.cleanup();
}

/// PER-CONNECTION IDEMPOTENCY (clause C41.E3, migration
/// 0029): a Gmail message id is unique only inside its own
/// mailbox. The same message id arriving in two different
/// connections' mailboxes records one alert row per
/// connection; before 0029 the second mailbox's copy was
/// silently dropped as already recorded.
#[tokio::test]
async fn same_message_id_in_two_mailboxes_records_one_alert_per_connection() {
    let fx = fixture(9001).await;
    let project = seed_project(
        &fx,
        "gmail-merchant-idem",
        "0x100000000000000000000000000000000000000c",
    )
    .await;
    let operator = seed_connection(&fx, false, None).await;
    let merchant = seed_connection(&fx, false, Some(project)).await;

    // The default fixture's mailbox holds m1 (verified) and
    // m2 (forged). Both connections poll the same stubbed
    // Google, so both mailboxes "contain" the same ids.
    let (operator_summary, _) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &operator)
            .await
            .expect("operator poll succeeds");
    assert_eq!(operator_summary.verified, 1);
    assert_eq!(operator_summary.rejected, 1);

    let (merchant_summary, _) =
        poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &merchant)
            .await
            .expect("merchant poll succeeds");
    assert_eq!(
        merchant_summary.verified, 1,
        "the merchant mailbox's own copy of m1 is judged, not suppressed"
    );
    assert_eq!(merchant_summary.rejected, 1);
    assert_eq!(merchant_summary.already_recorded, 0);

    let operator_alerts = fx
        .db
        .list_gmail_alerts(operator.id, 10)
        .await
        .expect("operator alerts");
    let merchant_alerts = fx
        .db
        .list_gmail_alerts(merchant.id, 10)
        .await
        .expect("merchant alerts");
    assert_eq!(operator_alerts.len(), 2);
    assert_eq!(merchant_alerts.len(), 2);
    assert!(
        merchant_alerts
            .iter()
            .all(|alert| alert.connection_id == merchant.id),
        "each alert row belongs to its own connection"
    );
    fx.cleanup();
}

#[tokio::test]
async fn poll_with_expired_token_refreshes_and_rotates() {
    let fx = fixture(9001).await;
    let connection = seed_connection(&fx, true, None).await;
    let old_access_ref = connection
        .access_token_ref
        .clone()
        .expect("seeded access ref");

    let (summary, _) = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
        .await
        .expect("poll with refresh succeeds");
    assert_eq!(summary.verified, 1);

    let after = fx
        .db
        .get_gmail_connection(fx.tenant_id, None)
        .await
        .expect("read connection")
        .expect("connection row");
    let new_ref = after.access_token_ref.clone().expect("rotated access ref");
    assert_ne!(new_ref, old_access_ref);
    let parsed = crate::secrets::SecretRef::parse(&new_ref).expect("new ref parses");
    let value = fx.secrets.get(&parsed).expect("rotated token resolves");
    assert_eq!(value.expose_secret(), "access-token-2");
    let old = crate::secrets::SecretRef::parse(&old_access_ref).expect("old ref parses");
    assert!(
        fx.secrets.get(&old).is_err(),
        "replaced access token value deleted"
    );
    fx.cleanup();
}
