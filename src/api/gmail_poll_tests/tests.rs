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
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "messages": [{ "id": "m1" }, { "id": "m2" }],
            "resultSizeEstimate": 2,
        })))
        .mount(&google)
        .await;
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/messages/m1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(raw_body(VERIFIED_EML)))
        .mount(&google)
        .await;
    Mock::given(method("GET"))
        .and(path("/gmail/v1/users/me/messages/m2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(raw_body(FORGED_EML)))
        .mount(&google)
        .await;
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

/// Seed one operator-scope connection whose tokens live in
/// the secret provider, with the HDFC allowlist configured.
async fn seed_connection(fx: &Fixture, expired: bool) -> crate::db::GmailConnectionRecord {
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
            None,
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
            None,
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
    let connection = seed_connection(&fx, false).await;

    let summary = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
        .await
        .expect("poll succeeds");
    assert_eq!(summary.verified, 1);
    assert_eq!(summary.rejected, 1);
    assert_eq!(summary.already_recorded, 0);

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
    let again = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &after)
        .await
        .expect("second poll succeeds");
    assert_eq!(again, crate::fiat_gmail::poller::PollSummary::default());
    let replay = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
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

#[tokio::test]
async fn poll_with_expired_token_refreshes_and_rotates() {
    let fx = fixture(9001).await;
    let connection = seed_connection(&fx, true).await;
    let old_access_ref = connection
        .access_token_ref
        .clone()
        .expect("seeded access ref");

    let summary = poll_connection(&fx.db, &fx.secrets, &fx.app, &fx.client, &connection)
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
